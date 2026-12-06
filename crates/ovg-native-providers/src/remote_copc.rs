//! Bounded COPC reader for LAS 1.4 Point14 (format 6) and Point14/RGB14
//! (format 7), LASzip layered v3 only. The caller owns source immutability
//! (private local snapshot or HTTP ETag) and authorization.
//! The legacy query API remains exact-level XYZ; ViewSession adds cumulative
//! spatial LOD, explicit limits, RGB, and a per-source decoded-node LRU.
use laz::{
    record::{LayeredPointRecordDecompressor, RecordDecompressor},
    LazVlr,
};
use serde::Serialize;
use std::{
    collections::{BTreeMap, HashSet, VecDeque},
    io::{self, Read, Seek, SeekFrom},
    mem::size_of,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

const MAX_PAGE: u64 = 1 << 20;
const MAX_CHUNK: u64 = 8 << 20;
const MAX_PAGES: usize = 64;
const MAX_NODES: usize = 32768;
const LEGACY_POINTS: usize = 2048;
const MAX_DECODE_POINTS: usize = 262144;
const MAX_QUERY_BYTES: u64 = 32 << 20;
const MAX_CACHE_BYTES: usize = 64 << 20;
const MAX_CACHE_NODES: usize = 128;
const MAX_LEVEL: i32 = 24;

fn bad() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "UNSUPPORTED_OR_INVALID_COPC")
}
fn limit() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "COPC_DENSITY_OR_RESOURCE_LIMIT")
}
fn check(cancel: &AtomicBool) -> io::Result<()> {
    if cancel.load(Ordering::Acquire) {
        Err(io::Error::new(io::ErrorKind::Interrupted, "CANCELLED"))
    } else {
        Ok(())
    }
}
fn u16v(b: &[u8]) -> u16 {
    u16::from_le_bytes(b[..2].try_into().unwrap())
}
fn u32v(b: &[u8]) -> u32 {
    u32::from_le_bytes(b[..4].try_into().unwrap())
}
fn i32v(b: &[u8]) -> i32 {
    i32::from_le_bytes(b[..4].try_into().unwrap())
}
fn u64v(b: &[u8]) -> u64 {
    u64::from_le_bytes(b[..8].try_into().unwrap())
}
fn f64v(b: &[u8]) -> f64 {
    f64::from_le_bytes(b[..8].try_into().unwrap())
}
fn at<R: Read + Seek>(r: &mut R, len: u64, off: u64, n: usize, cap: u64) -> io::Result<Vec<u8>> {
    if n as u64 > cap || off.checked_add(n as u64).is_none_or(|e| e > len) {
        return Err(bad());
    }
    let mut b = vec![0; n];
    r.seek(SeekFrom::Start(off))?;
    r.read_exact(&mut b)?;
    Ok(b)
}
fn valid_bounds(b: [f64; 6]) -> bool {
    b.iter().all(|v| v.is_finite() && v.abs() <= 1e12) && (0..3).all(|i| b[i] <= b[i + 3])
}
fn inside(p: [f64; 3], b: [f64; 6]) -> bool {
    (0..3).all(|i| p[i] >= b[i] && p[i] <= b[i + 3])
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct Key {
    level: i32,
    xyz: [i32; 3],
}
impl Key {
    fn read(b: &[u8]) -> io::Result<Self> {
        let level = i32v(b);
        let xyz = [i32v(&b[4..]), i32v(&b[8..]), i32v(&b[12..])];
        if !(0..=MAX_LEVEL).contains(&level) || xyz.iter().any(|&n| n < 0 || n >= (1i32 << level)) {
            return Err(bad());
        }
        Ok(Self { level, xyz })
    }
    fn descendant(self, parent: Self) -> bool {
        self.level >= parent.level
            && (0..3).all(|i| self.xyz[i] >> (self.level - parent.level) == parent.xyz[i])
    }
}
#[derive(Clone, Debug, Serialize)]
pub struct Info {
    pub center: [f64; 3],
    pub halfsize: f64,
    pub spacing: f64,
    pub points: u64,
    pub point_format: u8,
    pub has_rgb: bool,
    /// LAS WKT metadata, not a claim that the source CRS is correct.
    pub crs_wkt: Option<String>,
}
pub struct Copc {
    pub info: Info,
    scale: [f64; 3],
    offset: [f64; 3],
    root: u64,
    root_size: u64,
    point_start: u64,
    len: u64,
    vlr: LazVlr,
    record_size: usize,
    layers: usize,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Node {
    key: Key,
    offset: u64,
    size: usize,
    points: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Point {
    pub xyz: [f64; 3],
    pub rgb: Option<[u16; 3]>,
    /// LAS 1.4 formats 6-8: intensity, return number (bits 0-3) and ASPRS class byte.
    pub intensity: u16,
    pub return_number: u8,
    pub classification: u8,
}
#[derive(Default, Clone, Debug, Serialize)]
pub struct QueryStats {
    pub generation: u64,
    pub target_level: i32,
    pub hierarchy_pages: usize,
    pub hierarchy_bytes: u64,
    pub examined_entries: usize,
    pub candidate_nodes: usize,
    pub selected_nodes: usize,
    pub examined_points: usize,
    pub decoded_points: usize,
    pub compressed_bytes: u64,
    pub returned_points: usize,
    pub cache_hits: usize,
    pub cache_nodes: usize,
    pub cache_bytes: usize,
    /// True when the requested cumulative view is incomplete due to limits.
    pub limited: bool,
}
/// A requested point spacing in the cloud's own coordinate units; smaller
/// spacing selects finer levels, up to max_level. Bounds are inclusive.
#[derive(Clone, Copy, Debug)]
pub struct View {
    pub generation: u64,
    pub bounds: [f64; 6],
    pub target_spacing: f64,
    pub max_level: i32,
}
#[derive(Clone, Copy, Debug)]
pub struct Budget {
    pub max_points: usize,
    pub max_examined_points: usize,
    pub max_read_bytes: u64,
    pub max_selected_nodes: usize,
}
impl Default for Budget {
    fn default() -> Self {
        Self {
            max_points: 2048,
            max_examined_points: 131072,
            max_read_bytes: 16 << 20,
            max_selected_nodes: 1024,
        }
    }
}
impl Budget {
    fn valid(self) -> bool {
        (1..=65536).contains(&self.max_points)
            && (self.max_points..=MAX_DECODE_POINTS).contains(&self.max_examined_points)
            && (32..=MAX_QUERY_BYTES).contains(&self.max_read_bytes)
            && (1..=4096).contains(&self.max_selected_nodes)
    }
}
#[derive(Debug, Serialize)]
pub struct ViewResult {
    pub points: Vec<Point>,
    pub stats: QueryStats,
}
#[derive(Default)]
struct Selection {
    nodes: Vec<Node>,
    pages: usize,
    bytes: u64,
    entries: usize,
}

/// Prevent aliasing of hierarchy pages and point chunks, including partially
/// overlapping ranges. Only ranges encountered in this bounded traversal are
/// validated, never a claim about unvisited portions of the file.
fn insert_range(ranges: &mut BTreeMap<u64, u64>, off: u64, size: u64, len: u64) -> io::Result<()> {
    let end = off
        .checked_add(size)
        .filter(|e| *e <= len && size != 0)
        .ok_or_else(bad)?;
    if ranges
        .range(..=off)
        .next_back()
        .is_some_and(|(_, e)| *e > off)
        || ranges.range(off..).next().is_some_and(|(s, _)| *s < end)
    {
        return Err(bad());
    }
    ranges.insert(off, end);
    Ok(())
}
impl Copc {
    pub fn open<R: Read + Seek>(r: &mut R, len: u64) -> io::Result<Self> {
        let h = at(r, len, 0, 375, MAX_PAGE)?;
        let (point_format, record_size, layers, item_count) = match (h[104], u16v(&h[105..])) {
            (0x86, 30) => (6, 30usize, 9usize, 1u16),
            (0x87, 36) => (7, 36usize, 10usize, 2u16),
            _ => return Err(bad()),
        };
        if &h[..4] != b"LASF" || h[24] != 1 || h[25] != 4 {
            return Err(bad());
        }
        let header = u16v(&h[94..]) as u64;
        let point_start = u32v(&h[96..]) as u64;
        let vlrs = u32v(&h[100..]);
        if header < 375
            || header > point_start
            || point_start > MAX_PAGE
            || vlrs == 0
            || vlrs > 64
            || point_start.checked_add(8).is_none_or(|e| e >= len)
        {
            return Err(bad());
        }
        let points = u64v(&h[247..]);
        if points == 0 || points > 1_000_000_000 {
            return Err(limit());
        }
        let scale = std::array::from_fn(|i| f64v(&h[131 + i * 8..]));
        let offset = std::array::from_fn(|i| f64v(&h[155 + i * 8..]));
        if scale
            .iter()
            .any(|v| !v.is_finite() || *v <= 0. || *v > 1e12)
            || offset.iter().any(|v| !v.is_finite() || v.abs() > 1e12)
        {
            return Err(bad());
        }
        let mut pos = header;
        let (mut copc, mut vlr, mut crs_wkt) = (None, None, None);
        for _ in 0..vlrs {
            if pos.checked_add(54).is_none_or(|e| e > point_start) {
                return Err(bad());
            }
            let v = at(r, len, pos, 54, MAX_PAGE)?;
            let id = u16v(&v[18..]);
            let n = u16v(&v[20..]) as usize;
            pos += 54;
            if pos.checked_add(n as u64).is_none_or(|e| e > point_start) {
                return Err(bad());
            }
            let user = &v[2..18];
            let user = &user[..user.iter().position(|&x| x == 0).unwrap_or(user.len())];
            match (user, id) {
                (b"copc", 1) => {
                    if copc.is_some() || n != 160 {
                        return Err(bad());
                    }
                    copc = Some(at(r, len, pos, n, MAX_PAGE)?);
                }
                (b"laszip encoded", 22204) => {
                    if vlr.is_some() || n != 34 + 6 * item_count as usize {
                        return Err(bad());
                    }
                    vlr = Some(at(r, len, pos, n, MAX_PAGE)?);
                }
                (b"LASF_Projection", 2112) => {
                    if crs_wkt.is_some() || n == 0 {
                        return Err(bad());
                    }
                    let b = at(r, len, pos, n, MAX_PAGE)?;
                    let value = std::str::from_utf8(&b)
                        .map_err(|_| bad())?
                        .trim_end_matches('\0');
                    if value.is_empty() || value.contains('\0') {
                        return Err(bad());
                    }
                    crs_wkt = Some(value.to_owned());
                }
                _ => {}
            }
            pos += n as u64;
        }
        let c = copc.ok_or_else(bad)?;
        let raw = vlr.ok_or_else(bad)?;
        // Exact supported LASzip v3 item layout; no extra bytes or NIR.
        if u16v(&raw) != 3
            || u16v(&raw[2..]) != 0
            || u16v(&raw[32..]) != item_count
            || u16v(&raw[34..]) != 10
            || u16v(&raw[36..]) != 30
            || u16v(&raw[38..]) != 3
            || (point_format == 7
                && (u16v(&raw[40..]) != 11 || u16v(&raw[42..]) != 6 || u16v(&raw[44..]) != 3))
        {
            return Err(bad());
        }
        let vlr = LazVlr::from_buffer(&raw).map_err(|_| bad())?;
        if vlr.items_size() != record_size as u64 || !vlr.uses_variable_size_chunks() {
            return Err(bad());
        }
        let center: [f64; 3] = std::array::from_fn(|i| f64v(&c[i * 8..]));
        let halfsize = f64v(&c[24..]);
        let spacing = f64v(&c[32..]);
        let root = u64v(&c[40..]);
        let root_size = u64v(&c[48..]);
        if center.iter().any(|v| !v.is_finite() || v.abs() > 1e12)
            || !halfsize.is_finite()
            || halfsize <= 0.
            || halfsize > 1e12
            || !spacing.is_finite()
            || spacing <= 0.
            || spacing > 1e12
            || root < point_start + 8
            || root_size == 0
            || root_size > MAX_PAGE
            || root_size % 32 != 0
            || root.checked_add(root_size).is_none_or(|e| e > len)
        {
            return Err(bad());
        }
        Ok(Self {
            info: Info {
                center,
                halfsize,
                spacing,
                points,
                point_format,
                has_rgb: point_format == 7,
                crs_wkt,
            },
            scale,
            offset,
            root,
            root_size,
            point_start,
            len,
            vlr,
            record_size,
            layers,
        })
    }

    fn bounds(&self, k: Key) -> [f64; 6] {
        let size = self.info.halfsize * 2. / f64::from(1u32 << k.level);
        let lo: [f64; 3] = std::array::from_fn(|i| {
            self.info.center[i] - self.info.halfsize + f64::from(k.xyz[i]) * size
        });
        [
            lo[0],
            lo[1],
            lo[2],
            lo[0] + size,
            lo[1] + size,
            lo[2] + size,
        ]
    }
    fn intersects(&self, k: Key, b: [f64; 6]) -> bool {
        let a = self.bounds(k);
        // Quantization may move a point just across the theoretical node face.
        (0..3).all(|i| a[i] - self.scale[i] <= b[i + 3] && a[i + 3] + self.scale[i] >= b[i])
    }
    fn select<R: Read + Seek>(
        &self,
        r: &mut R,
        b: [f64; 6],
        min: i32,
        max: i32,
        max_bytes: u64,
        cancel: &AtomicBool,
    ) -> io::Result<Selection> {
        if !(0..=MAX_LEVEL).contains(&min) || !(min..=MAX_LEVEL).contains(&max) || !valid_bounds(b)
        {
            return Err(bad());
        }
        check(cancel)?;
        let root = Key {
            level: 0,
            xyz: [0; 3],
        };
        let mut result = Selection::default();
        if !self.intersects(root, b) {
            return Ok(result);
        }
        let mut queue = VecDeque::from([(root, self.root, self.root_size)]);
        let mut ranges = BTreeMap::new();
        insert_range(&mut ranges, self.root, self.root_size, self.len)?;
        let mut page_keys = HashSet::from([root]);
        let mut node_keys = HashSet::new();
        let mut total_points = 0u64;
        while let Some((parent, off, size)) = queue.pop_front() {
            check(cancel)?;
            result.pages += 1;
            result.bytes = result
                .bytes
                .checked_add(size)
                .filter(|n| *n <= max_bytes)
                .ok_or_else(limit)?;
            if result.pages > MAX_PAGES {
                return Err(limit());
            }
            let page = at(r, self.len, off, size as usize, MAX_PAGE)?;
            let mut found_parent = false;
            for e in page.chunks_exact(32) {
                result.entries += 1;
                if result.entries > MAX_NODES {
                    return Err(limit());
                }
                if result.entries % 256 == 0 {
                    check(cancel)?;
                }
                let k = Key::read(e)?;
                let o = u64v(&e[16..]);
                let n = i32v(&e[24..]);
                let count = i32v(&e[28..]);
                if !k.descendant(parent) || count < -1 || n < 0 {
                    return Err(bad());
                }
                if k == parent && count >= 0 {
                    found_parent = true;
                }
                if count == 0 {
                    if n != 0 || o != 0 || !node_keys.insert(k) {
                        return Err(bad());
                    }
                    continue;
                }
                if n == 0 || o < self.point_start + 8 {
                    return Err(bad());
                }
                insert_range(&mut ranges, o, n as u64, self.len)?;
                if count == -1 {
                    if k == parent || !page_keys.insert(k) || n as u64 > MAX_PAGE || n % 32 != 0 {
                        return Err(bad());
                    }
                    if k.level <= max && self.intersects(k, b) {
                        if queue.len() + result.pages >= MAX_PAGES {
                            return Err(limit());
                        }
                        queue.push_back((k, o, n as u64));
                    }
                } else {
                    if !node_keys.insert(k) {
                        return Err(bad());
                    }
                    total_points = total_points.checked_add(count as u64).ok_or_else(bad)?;
                    if total_points > self.info.points {
                        return Err(bad());
                    }
                    if (min..=max).contains(&k.level) && self.intersects(k, b) {
                        result.nodes.push(Node {
                            key: k,
                            offset: o,
                            size: n as usize,
                            points: count as usize,
                        });
                    }
                }
            }
            if !found_parent {
                return Err(bad());
            }
        }
        check(cancel)?;
        Ok(result)
    }
    fn decode<R: Read + Seek>(
        &self,
        r: &mut R,
        n: Node,
        cancel: &AtomicBool,
    ) -> io::Result<Vec<Point>> {
        check(cancel)?;
        if n.points == 0 || n.points > MAX_DECODE_POINTS || n.size as u64 > MAX_CHUNK {
            return Err(limit());
        }
        let data = at(r, self.len, n.offset, n.size, MAX_CHUNK)?;
        // Layer sizes are untrusted. Validate them before the laz decoder can allocate.
        let header = self.record_size + 4 + self.layers * 4;
        if data.len() < header || u32v(&data[self.record_size..]) as usize != n.points {
            return Err(bad());
        }
        let mut total = header;
        for i in 0..self.layers {
            total = total
                .checked_add(u32v(&data[self.record_size + 4 + i * 4..]) as usize)
                .ok_or_else(bad)?;
        }
        if total != data.len() {
            return Err(bad());
        }
        let bounds = self.bounds(n.key);
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(
            || -> io::Result<Vec<Point>> {
                let mut d = LayeredPointRecordDecompressor::new(io::Cursor::new(data));
                d.set_fields_from(self.vlr.items()).map_err(|_| bad())?;
                let mut raw = [0u8; 36];
                let mut pts = Vec::with_capacity(n.points);
                for i in 0..n.points {
                    if i % 256 == 0 {
                        check(cancel)?;
                    }
                    d.decompress_next(&mut raw[..self.record_size])?;
                    let xyz = std::array::from_fn(|i| {
                        f64::from(i32v(&raw[i * 4..])) * self.scale[i] + self.offset[i]
                    });
                    if (0..3).any(|i| {
                        !xyz[i].is_finite()
                            || xyz[i] < bounds[i] - self.scale[i]
                            || xyz[i] > bounds[i + 3] + self.scale[i]
                    }) {
                        return Err(bad());
                    }
                    let rgb = self
                        .info
                        .has_rgb
                        .then(|| std::array::from_fn(|i| u16v(&raw[30 + i * 2..])));
                    pts.push(Point {
                        xyz,
                        rgb,
                        intensity: u16v(&raw[12..]),
                        return_number: raw[14] & 15,
                        classification: raw[16],
                    });
                }
                check(cancel)?;
                Ok(pts)
            },
        ))
        .map_err(|_| bad())?
    }
    /// Legacy exact-level query. No sampling or silent truncation; returns
    /// little-endian XYZ f64 triples for existing IPC consumers.
    pub fn query<R: Read + Seek>(
        &self,
        r: &mut R,
        b: [f64; 6],
        level: i32,
        cancel: &AtomicBool,
    ) -> io::Result<Vec<u8>> {
        if !(0..=16).contains(&level) {
            return Err(bad());
        }
        let s = self.select(r, b, level, level, MAX_QUERY_BYTES, cancel)?;
        let mut points = 0usize;
        let mut bytes = s.bytes;
        for n in &s.nodes {
            points = points.checked_add(n.points).ok_or_else(limit)?;
            bytes = bytes.checked_add(n.size as u64).ok_or_else(limit)?;
            if points > LEGACY_POINTS || bytes > MAX_QUERY_BYTES {
                return Err(limit());
            }
        }
        let mut out = Vec::with_capacity(points * 24);
        for n in s.nodes {
            for p in self.decode(r, n, cancel)? {
                if inside(p.xyz, b) {
                    for v in p.xyz {
                        out.extend(v.to_le_bytes());
                    }
                }
            }
        }
        check(cancel)?;
        Ok(out)
    }
}

struct Cached {
    node: Node,
    points: Arc<[Point]>,
    cost: usize,
}
/// A session owns exactly one immutable reader. Never reuse it for a different
/// file/ETag. Host must discard results whose generation is no longer current.
/// Limits bound decoded payload, not total process RSS or network prefetch.
pub struct ViewSession<R> {
    source: R,
    copc: Copc,
    generation: u64,
    cache: VecDeque<Cached>,
    cache_bytes: usize,
    max_cache_bytes: usize,
}
impl<R: Read + Seek> ViewSession<R> {
    pub fn open(mut source: R, len: u64, max_cache_bytes: usize) -> io::Result<Self> {
        if max_cache_bytes > MAX_CACHE_BYTES {
            return Err(limit());
        }
        let copc = Copc::open(&mut source, len)?;
        Ok(Self {
            source,
            copc,
            generation: 0,
            cache: VecDeque::new(),
            cache_bytes: 0,
            max_cache_bytes,
        })
    }
    pub fn info(&self) -> &Info {
        &self.copc.info
    }
    pub fn clear_cache(&mut self) {
        self.cache.clear();
        self.cache_bytes = 0;
    }
    pub fn into_inner(self) -> R {
        self.source
    }
    fn cached(&mut self, n: Node) -> Option<Arc<[Point]>> {
        let i = self.cache.iter().position(|e| e.node == n)?;
        let e = self.cache.remove(i)?;
        let points = e.points.clone();
        self.cache.push_back(e);
        Some(points)
    }
    fn remember(&mut self, n: Node, p: Arc<[Point]>) {
        let cost = p.len() * size_of::<Point>() + 128;
        if cost > self.max_cache_bytes {
            return;
        }
        while self.cache.len() >= MAX_CACHE_NODES || self.cache_bytes + cost > self.max_cache_bytes
        {
            if let Some(e) = self.cache.pop_front() {
                self.cache_bytes -= e.cost;
            } else {
                return;
            }
        }
        self.cache_bytes += cost;
        self.cache.push_back(Cached {
            node: n,
            points: p,
            cost,
        });
    }
    pub fn query_view(
        &mut self,
        view: View,
        budget: Budget,
        cancel: &AtomicBool,
    ) -> io::Result<ViewResult> {
        if view.generation == 0
            || !valid_bounds(view.bounds)
            || !(0..=MAX_LEVEL).contains(&view.max_level)
            || !view.target_spacing.is_finite()
            || view.target_spacing <= 0.
            || !budget.valid()
        {
            return Err(bad());
        }
        if view.generation < self.generation {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "STALE_COPC_GENERATION",
            ));
        }
        check(cancel)?;
        self.generation = view.generation;
        let mut level = 0;
        while level < view.max_level
            && self.copc.info.spacing / f64::from(1u32 << level) > view.target_spacing
        {
            level += 1;
        }
        let mut selected = self.copc.select(
            &mut self.source,
            view.bounds,
            0,
            level,
            budget.max_read_bytes,
            cancel,
        )?;
        let center: [f64; 3] = std::array::from_fn(|i| (view.bounds[i] + view.bounds[i + 3]) * 0.5);
        // Coarse-first, then nearest node to viewport center, deterministic tie-break.
        let distance = |n: &Node| {
            let b = self.copc.bounds(n.key);
            (0..3)
                .map(|i| ((b[i] + b[i + 3]) * 0.5 - center[i]).powi(2))
                .sum::<f64>()
        };
        selected.nodes.sort_by(|a, b| {
            a.key
                .level
                .cmp(&b.key.level)
                .then_with(|| distance(a).total_cmp(&distance(b)))
                .then_with(|| a.key.cmp(&b.key))
        });
        let mut stats = QueryStats {
            generation: view.generation,
            target_level: level,
            hierarchy_pages: selected.pages,
            hierarchy_bytes: selected.bytes,
            examined_entries: selected.entries,
            candidate_nodes: selected.nodes.len(),
            ..Default::default()
        };
        let mut result = Vec::with_capacity(budget.max_points);
        for n in selected.nodes {
            check(cancel)?;
            if result.len() >= budget.max_points
                || stats.selected_nodes >= budget.max_selected_nodes
            {
                stats.limited = true;
                break;
            }
            if n.points > budget.max_examined_points - stats.examined_points
                || n.size as u64 > MAX_CHUNK
            {
                stats.limited = true;
                continue;
            }
            let points = if let Some(p) = self.cached(n) {
                stats.cache_hits += 1;
                p
            } else {
                if stats.hierarchy_bytes + stats.compressed_bytes + n.size as u64
                    > budget.max_read_bytes
                {
                    stats.limited = true;
                    continue;
                }
                let p: Arc<[Point]> = self.copc.decode(&mut self.source, n, cancel)?.into();
                stats.compressed_bytes += n.size as u64;
                stats.decoded_points += n.points;
                self.remember(n, p.clone());
                p
            };
            stats.selected_nodes += 1;
            stats.examined_points += n.points;
            let count = points.iter().filter(|p| inside(p.xyz, view.bounds)).count();
            let take = count.min(budget.max_points - result.len());
            if take < count {
                stats.limited = true;
            }
            if take == 0 {
                continue;
            }
            // Uniform deterministic sample in node order when the final node
            // exceeds the remaining output cap. Report the resulting truncation.
            let mut j = 0usize;
            let mut k = 0usize;
            for (i, p) in points.iter().enumerate() {
                if i % 256 == 0 {
                    check(cancel)?;
                }
                if inside(p.xyz, view.bounds) {
                    if k < take && j as u64 == (k as u64 * count as u64) / take as u64 {
                        result.push(*p);
                        k += 1;
                    }
                    j += 1;
                }
            }
        }
        check(cancel)?;
        stats.returned_points = result.len();
        stats.cache_bytes = self.cache_bytes;
        stats.cache_nodes = self.cache.len();
        Ok(ViewResult {
            points: result,
            stats,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_bad_key_header_and_overlapping_ranges() {
        let mut k = [0u8; 16];
        k[..4].copy_from_slice(&25i32.to_le_bytes());
        assert!(Key::read(&k).is_err());
        assert!(Copc::open(&mut io::Cursor::new(vec![0; 375]), 375).is_err());
        let mut r = BTreeMap::new();
        insert_range(&mut r, 100, 32, 256).unwrap();
        assert!(insert_range(&mut r, 120, 16, 256).is_err());
        assert!(insert_range(&mut r, 99, 2, 256).is_err());
        insert_range(&mut r, 132, 1, 256).unwrap();
        assert!(insert_range(&mut r, 256, 1, 256).is_err());
    }
    #[test]
    fn rejects_invalid_view_budget() {
        assert!(Budget::default().valid());
        assert!(!Budget {
            max_points: 65537,
            ..Budget::default()
        }
        .valid());
        assert!(!Budget {
            max_examined_points: 1,
            ..Budget::default()
        }
        .valid());
        assert!(!valid_bounds([0., 0., 0., f64::NAN, 1., 1.]));
    }
    fn fixture(rgb: bool) -> Vec<u8> {
        use laz::record::{LayeredPointRecordCompressor, RecordCompressor};
        fn put(b: &mut [u8], i: usize, v: &[u8]) {
            b[i..i + v.len()].copy_from_slice(v);
        }
        fn vlr(b: &mut Vec<u8>, user: &[u8], id: u16, data: &[u8]) {
            let mut h = [0u8; 54];
            put(&mut h, 2, user);
            put(&mut h, 18, &id.to_le_bytes());
            put(&mut h, 20, &(data.len() as u16).to_le_bytes());
            b.extend(h);
            b.extend(data);
        }
        let mut v = vec![0u8; if rgb { 46 } else { 40 }];
        put(&mut v, 0, &3u16.to_le_bytes());
        put(&mut v, 4, &[3, 4]);
        put(&mut v, 12, &u32::MAX.to_le_bytes());
        v[16..32].fill(255);
        put(&mut v, 32, &(if rgb { 2u16 } else { 1u16 }).to_le_bytes());
        put(&mut v, 34, &10u16.to_le_bytes());
        put(&mut v, 36, &30u16.to_le_bytes());
        put(&mut v, 38, &3u16.to_le_bytes());
        if rgb {
            put(&mut v, 40, &11u16.to_le_bytes());
            put(&mut v, 42, &6u16.to_le_bytes());
            put(&mut v, 44, &3u16.to_le_bytes());
        }
        let codec = LazVlr::from_buffer(&v).unwrap();
        let record = if rgb { 36usize } else { 30usize };
        let mut chunks = Vec::new();
        // Root, two child octants: cumulative LOD must include root points.
        for points in [
            [[-2, -2, -2], [2, 2, 2]],
            [[-6, -6, -6], [-4, -4, -4]],
            [[4, 4, 4], [6, 6, 6]],
        ] {
            let mut c = LayeredPointRecordCompressor::new(Vec::new());
            c.set_fields_from(codec.items()).unwrap();
            for xyz in points {
                let mut row = [0u8; 36];
                for (i, x) in xyz.into_iter().enumerate() {
                    put(&mut row, i * 4, &(x as i32).to_le_bytes());
                }
                row[14] = 17; // single return
                row[16] = 6;
                put(&mut row, 12, &300u16.to_le_bytes());
                if rgb {
                    for (i, x) in [65535u16, 32768, 0].into_iter().enumerate() {
                        put(&mut row, 30 + i * 2, &x.to_le_bytes());
                    }
                }
                c.compress_next(&row[..record]).unwrap();
            }
            c.done().unwrap();
            chunks.push(c.into_inner());
        }
        let mut h = vec![0u8; 375];
        put(&mut h, 0, b"LASF");
        h[24] = 1;
        h[25] = 4;
        put(&mut h, 94, &375u16.to_le_bytes());
        put(&mut h, 100, &2u32.to_le_bytes());
        h[104] = if rgb { 0x87 } else { 0x86 };
        put(&mut h, 105, &(record as u16).to_le_bytes());
        put(&mut h, 247, &6u64.to_le_bytes());
        for i in 0..3 {
            put(&mut h, 131 + i * 8, &1f64.to_le_bytes());
        }
        let start = (375 + 54 + 160 + 54 + v.len()) as u64;
        put(&mut h, 96, &(start as u32).to_le_bytes());
        let mut info = vec![0u8; 160];
        put(&mut info, 24, &8f64.to_le_bytes());
        put(&mut info, 32, &2f64.to_le_bytes());
        let root = start + 8 + chunks.iter().map(|b| b.len() as u64).sum::<u64>();
        put(&mut info, 40, &root.to_le_bytes());
        put(&mut info, 48, &96u64.to_le_bytes());
        vlr(&mut h, b"copc", 1, &info);
        vlr(&mut h, b"laszip encoded", 22204, &v);
        h.extend(0u64.to_le_bytes());
        let mut entries = Vec::new();
        for (i, b) in chunks.into_iter().enumerate() {
            let mut row = [0u8; 32];
            let k = match i {
                0 => [0i32, 0, 0, 0],
                1 => [1, 0, 0, 0],
                _ => [1, 1, 1, 1],
            };
            for (j, x) in k.into_iter().enumerate() {
                put(&mut row, j * 4, &x.to_le_bytes());
            }
            put(&mut row, 16, &(h.len() as u64).to_le_bytes());
            put(&mut row, 24, &(b.len() as i32).to_le_bytes());
            put(&mut row, 28, &2i32.to_le_bytes());
            h.extend(b);
            entries.extend(row);
        }
        assert_eq!(h.len() as u64, root);
        h.extend(entries);
        h
    }
    #[test]
    fn rgb_and_xyz_cumulative_lod_cache_and_stale_generation() {
        for rgb in [false, true] {
            let f = fixture(rgb);
            let len = f.len() as u64;
            let mut s = ViewSession::open(io::Cursor::new(f.clone()), len, 4096).unwrap();
            assert_eq!(s.info().has_rgb, rgb);
            let flag = AtomicBool::new(false);
            let v = View {
                generation: 1,
                bounds: [-8., -8., -8., 8., 8., 8.],
                target_spacing: 2.,
                max_level: 1,
            };
            let root = s.query_view(v, Budget::default(), &flag).unwrap();
            assert_eq!(root.points.len(), 2);
            let v = View {
                generation: 2,
                target_spacing: 1.,
                ..v
            };
            let first = s.query_view(v, Budget::default(), &flag).unwrap();
            assert_eq!(first.points.len(), 6);
            assert!(!first.stats.limited);
            assert_eq!(first.stats.cache_hits, 1);
            assert!(first
                .points
                .iter()
                .all(|p| p.rgb == rgb.then_some([65535, 32768, 0])));
            assert!(first
                .points
                .iter()
                .all(|p| p.classification == 6 && p.return_number == 1 && p.intensity == 300));
            let again = s
                .query_view(View { generation: 3, ..v }, Budget::default(), &flag)
                .unwrap();
            assert_eq!(first.points, again.points);
            assert_eq!(again.stats.cache_hits, 3);
            assert_eq!(again.stats.decoded_points, 0);
            assert_eq!(again.stats.compressed_bytes, 0);
            assert!(s.query_view(v, Budget::default(), &flag).is_err());
            let b = Budget {
                max_points: 3,
                ..Budget::default()
            };
            let limited = s.query_view(View { generation: 4, ..v }, b, &flag).unwrap();
            assert_eq!(limited.points.len(), 3);
            assert!(limited.stats.limited);
            flag.store(true, Ordering::Release);
            assert!(s.query_view(View { generation: 5, ..v }, b, &flag).is_err());
            flag.store(false, Ordering::Release);
            s.clear_cache();
            let outside = s
                .query_view(
                    View {
                        generation: 6,
                        bounds: [20., 20., 20., 30., 30., 30.],
                        ..v
                    },
                    b,
                    &flag,
                )
                .unwrap();
            assert!(outside.points.is_empty());
            assert_eq!(outside.stats.cache_nodes, 0);
            let mut r = io::Cursor::new(f);
            let c = Copc::open(&mut r, len).unwrap();
            let exact = c.query(&mut r, v.bounds, 1, &flag).unwrap();
            assert_eq!(exact.len(), 4 * 24);
        }
    }
    #[test]
    fn rejects_overlapping_node_and_malformed_layer_lengths() {
        let mut f = fixture(true);
        let len = f.len() as u64;
        let root = f.len() - 96;
        let offset = f[root + 16..root + 24].to_vec();
        f[root + 48..root + 56].copy_from_slice(&offset);
        let mut r = io::Cursor::new(f);
        let c = Copc::open(&mut r, len).unwrap();
        assert!(c
            .query(
                &mut r,
                [-8., -8., -8., 8., 8., 8.],
                1,
                &AtomicBool::new(false)
            )
            .is_err());
        let mut f = fixture(true);
        let root = f.len() - 96;
        let offset = u64v(&f[root + 16..]) as usize;
        f[offset + 40..offset + 44].copy_from_slice(&u32::MAX.to_le_bytes());
        let mut r = io::Cursor::new(f);
        let c = Copc::open(&mut r, len).unwrap();
        assert!(c
            .query(
                &mut r,
                [-8., -8., -8., 8., 8., 8.],
                0,
                &AtomicBool::new(false)
            )
            .is_err());
    }
    #[test]
    fn cache_budget_and_decode_budget_are_enforced() {
        let f = fixture(true);
        let len = f.len() as u64;
        let mut s = ViewSession::open(io::Cursor::new(f), len, 200).unwrap();
        let v = View {
            generation: 1,
            bounds: [-8., -8., -8., 8., 8., 8.],
            target_spacing: 1.,
            max_level: 1,
        };
        let flag = AtomicBool::new(false);
        let b = Budget {
            max_points: 2,
            max_examined_points: 2,
            ..Budget::default()
        };
        let a = s.query_view(v, b, &flag).unwrap();
        assert_eq!(a.points.len(), 2);
        assert!(a.stats.limited);
        assert!(a.stats.cache_bytes <= 200);
        let a = s
            .query_view(View { generation: 2, ..v }, Budget::default(), &flag)
            .unwrap();
        assert_eq!(a.points.len(), 6);
        assert!(a.stats.cache_bytes <= 200);
        assert!(a.stats.cache_nodes <= 1);
    }
    #[test]
    fn paged_hierarchy_is_lazy_and_rejects_cycles() {
        // Move two child entries to a second page; root retains one child
        // directly and one child pointer. Coarse views must not fetch the page.
        let mut f = fixture(true);
        let root = f.len() - 96;
        let child = f[root + 32..root + 64].to_vec();
        let other = f[root + 64..root + 96].to_vec();
        f.truncate(root + 32);
        f.extend(&other);
        let pointer_at = f.len();
        let mut pointer = child.clone();
        let page = (root + 96) as u64;
        pointer[16..24].copy_from_slice(&page.to_le_bytes());
        pointer[24..28].copy_from_slice(&32i32.to_le_bytes());
        pointer[28..32].copy_from_slice(&(-1i32).to_le_bytes());
        f.extend(&pointer);
        assert_eq!(f.len(), page as usize);
        f.extend(&child);
        let len = f.len() as u64;
        let mut reader = io::Cursor::new(f.clone());
        let c = Copc::open(&mut reader, len).unwrap();
        let cancel = AtomicBool::new(false);
        let b = [-8., -8., -8., 8., 8., 8.];
        let coarse = c.select(&mut reader, b, 0, 0, 1 << 20, &cancel).unwrap();
        assert_eq!(coarse.pages, 1);
        let fine = c.select(&mut reader, b, 0, 1, 1 << 20, &cancel).unwrap();
        assert_eq!(fine.pages, 2);
        assert_eq!(fine.nodes.len(), 3);
        let narrow = c
            .select(
                &mut reader,
                [4., 4., 4., 8., 8., 8.],
                0,
                1,
                1 << 20,
                &cancel,
            )
            .unwrap();
        assert_eq!(narrow.pages, 1);
        assert_eq!(narrow.nodes.len(), 2);
        let mut cyclic = f;
        cyclic[pointer_at + 16..pointer_at + 24].copy_from_slice(&(root as u64).to_le_bytes());
        let mut r = io::Cursor::new(cyclic);
        let c = Copc::open(&mut r, len).unwrap();
        assert!(c.select(&mut r, b, 0, 1, 1 << 20, &cancel).is_err());
    }
}
