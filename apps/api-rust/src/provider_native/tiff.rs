//! `geotiff_provider` and `cog_provider` ports: bounded classic TIFF only,
//! uint8 gray/RGB, north-up pixel-area EPSG:4326/3857.
use super::{
    bbox, contains, forbidden, invalid, near_bbox, png::image_fields, png::inflate_exact,
    unavailable, BBox, CogProfile, Fail, Fetch, Media, Profile, RangeFetch, RangeResponse, MAP_MAX,
};
use crate::connectors::provider_policy::strong_etag;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
enum Tag {
    Nums(Vec<f64>, bool), // values, all integers (SHORT/LONG)
    Ascii(Vec<u8>),
}
type Tags = BTreeMap<u16, Tag>;

#[derive(Clone, Copy)]
struct Endian(bool); // true = little

impl Endian {
    fn u16(self, raw: &[u8], at: usize) -> Option<u16> {
        let b: [u8; 2] = raw.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if self.0 {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        })
    }
    fn u32(self, raw: &[u8], at: usize) -> Option<u32> {
        let b: [u8; 4] = raw.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if self.0 {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        })
    }
    fn f64(self, raw: &[u8], at: usize) -> Option<f64> {
        let b: [u8; 8] = raw.get(at..at.checked_add(8)?)?.try_into().ok()?;
        Some(if self.0 {
            f64::from_le_bytes(b)
        } else {
            f64::from_be_bytes(b)
        })
    }
    fn values(self, raw: &[u8], kind: u16, n: usize, at: usize) -> Option<Tag> {
        let width = match kind {
            3 => 2,
            4 => 4,
            12 => 8,
            _ => return None,
        };
        let values = (0..n)
            .map(|i| {
                let pos = at + i * width;
                match kind {
                    3 => self.u16(raw, pos).map(f64::from),
                    4 => self.u32(raw, pos).map(f64::from),
                    _ => self.f64(raw, pos),
                }
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Tag::Nums(values, kind != 12))
    }
}

fn header(raw: &[u8]) -> Option<(Endian, u16, u32)> {
    let endian = match raw.get(..2)? {
        b"II" => Endian(true),
        b"MM" => Endian(false),
        _ => return None,
    };
    Some((endian, endian.u16(raw, 2)?, endian.u32(raw, 4)?))
}

fn ints(tags: &Tags, tag: u16) -> Option<Vec<u64>> {
    match tags.get(&tag)? {
        Tag::Nums(values, true) => Some(values.iter().map(|v| *v as u64).collect()),
        _ => None,
    }
}

fn scalar(tags: &Tags, tag: u16, default: Option<u64>) -> Option<u64> {
    if !tags.contains_key(&tag) {
        return default;
    }
    match ints(tags, tag)?[..] {
        [one] => Some(one),
        _ => None,
    }
}

fn numbers(tags: &Tags, tag: u16) -> Option<Vec<f64>> {
    match tags.get(&tag)? {
        Tag::Nums(values, _) if values.iter().all(|v| v.is_finite()) => Some(values.clone()),
        _ => None,
    }
}

fn overlaps(intervals: &[(usize, usize)], first: usize, last: usize) -> bool {
    intervals.iter().any(|&(l, r)| first < r && l < last)
}

/// North-up pixel-area georeference; returns (scale, tie).
fn north_up(tags: &Tags) -> Option<(Vec<f64>, Vec<f64>)> {
    let (scale, tie) = (numbers(tags, 33550)?, numbers(tags, 33922)?);
    (scale.len() == 3
        && tie.len() == 6
        && scale[0] > 0.0
        && scale[1] > 0.0
        && scale[2] == 0.0
        && tie[..3] == [0.0; 3]
        && tie[5] == 0.0)
        .then_some((scale, tie))
}

fn extent(tie: &[f64], scale: &[f64], width: u64, height: u64, crs: i64) -> Option<BBox> {
    bbox(
        &[
            tie[3],
            tie[4] - height as f64 * scale[1],
            tie[3] + width as f64 * scale[0],
            tie[4],
        ],
        crs,
    )
}

// ---------------------------------------------------------------- GeoTIFF

const GT_REQUIRED: [u16; 14] = [
    256, 257, 258, 259, 262, 277, 284, 322, 323, 324, 325, 33550, 33922, 34735,
];
const GT_OPTIONAL: [u16; 3] = [254, 274, 339];

struct Raster {
    width: u64,
    height: u64,
    rgba: Vec<u8>,
}

/// One gray or RGB pixel as opaque RGBA.
fn rgba(p: &[u8]) -> [u8; 4] {
    match p {
        [l] => [*l, *l, *l, 255],
        _ => [p[0], p[1], p[2], 255],
    }
}

fn to_rgba(pixels: &[u8], channels: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(pixels.len() / channels * 4);
    for p in pixels.chunks_exact(channels) {
        out.extend_from_slice(&rgba(p));
    }
    out
}

fn decode_geotiff(raw: &[u8], profile: &Profile) -> Option<(Raster, Map<String, Value>)> {
    if !(8..=MAP_MAX).contains(&raw.len()) {
        return None;
    }
    let (endian, version, ifd) = header(raw)?;
    let ifd = ifd as usize;
    if version != 42 || !(8..=4096.min(raw.len() - 2)).contains(&ifd) {
        return None;
    }
    let count = usize::from(endian.u16(raw, ifd)?);
    if !(14..=17).contains(&count) {
        return None;
    }
    let end = ifd + 2 + count * 12 + 4;
    if end > raw.len() || endian.u32(raw, end - 4)? != 0 {
        return None;
    }
    let mut tags = Tags::new();
    let mut intervals: Vec<(usize, usize)> = Vec::new();
    for index in 0..count {
        let pos = ifd + 2 + 12 * index;
        let (tag, kind, n) = (
            endian.u16(raw, pos)?,
            endian.u16(raw, pos + 2)?,
            endian.u32(raw, pos + 4)? as usize,
        );
        if !(GT_REQUIRED.contains(&tag) || GT_OPTIONAL.contains(&tag))
            || tags.contains_key(&tag)
            || !matches!(kind, 3 | 4 | 12)
            || !(1..=64).contains(&n)
        {
            return None;
        }
        let size = n * [0, 0, 0, 2, 4, 0, 0, 0, 0, 0, 0, 0, 8][usize::from(kind)];
        let offset = if size <= 4 {
            pos + 8
        } else {
            let offset = endian.u32(raw, pos + 8)? as usize;
            if offset < end || raw.len() < size || offset > 65536.min(raw.len() - size) {
                return None;
            }
            if overlaps(&intervals, offset, offset + size) {
                return None;
            }
            intervals.push((offset, offset + size));
            offset
        };
        let values = endian.values(raw, kind, n, offset)?;
        let geo = tag == 33550 || tag == 33922;
        if (kind == 12) != geo || (tag == 34735 && kind != 3) {
            return None;
        }
        tags.insert(tag, values);
    }
    if !GT_REQUIRED.iter().all(|t| tags.contains_key(t)) {
        return None;
    }
    let (width, height) = (scalar(&tags, 256, None)?, scalar(&tags, 257, None)?);
    let (tile_w, tile_h) = (scalar(&tags, 322, None)?, scalar(&tags, 323, None)?);
    let channels = scalar(&tags, 277, None)?;
    let channels = match (channels, scalar(&tags, 262, None)) {
        (1, Some(1)) => 1usize,
        (3, Some(2)) => 3,
        _ => return None,
    };
    let ones = vec![1u64; channels];
    if !(1..=512).contains(&width)
        || !(1..=512).contains(&height)
        || !(16..=256).contains(&tile_w)
        || !(16..=256).contains(&tile_h)
        || tile_w % 16 != 0
        || tile_h % 16 != 0
        || ints(&tags, 258)? != vec![8u64; channels]
        || scalar(&tags, 259, None)? != 1
        || scalar(&tags, 284, None)? != 1
        || scalar(&tags, 274, Some(1))? != 1
        || scalar(&tags, 254, Some(0))? != 0
        || (tags.contains_key(&339) && ints(&tags, 339)? != ones)
    {
        return None;
    }
    let (cols, rows) = (width.div_ceil(tile_w), height.div_ceil(tile_h));
    let tile_count = (cols * rows) as usize;
    let (offsets, lengths) = (ints(&tags, 324)?, ints(&tags, 325)?);
    if tile_count > 16 || offsets.len() != tile_count || lengths.len() != tile_count {
        return None;
    }
    let mut previous = intervals.iter().map(|i| i.1).fold(end, usize::max);
    let per_tile = (tile_w * tile_h) as usize * channels;
    for (&offset, &length) in offsets.iter().zip(&lengths) {
        let (offset, length) = (offset as usize, length as usize);
        if offset < previous || length != per_tile || offset + length > raw.len() {
            return None;
        }
        previous = offset + length;
    }
    if previous != raw.len() {
        return None;
    }
    let (scale, tie) = north_up(&tags)?;
    let keys = ints(&tags, 34735)?;
    if keys.len() != 16 || keys[..4] != [1, 1, 0, 3] {
        return None;
    }
    let mut parsed = BTreeMap::new();
    for k in keys[4..].chunks_exact(4) {
        if k[1] != 0 || k[2] != 1 || parsed.insert(k[0], k[3]).is_some() {
            return None;
        }
    }
    let expected: BTreeMap<u64, u64> = if profile.crs == 4326 {
        [(1024, 2), (1025, 1), (2048, 4326)].into()
    } else {
        [(1024, 1), (1025, 1), (3072, 3857)].into()
    };
    if parsed != expected {
        return None;
    }
    let ext = extent(&tie, &scale, width, height, profile.crs)?;
    if !near_bbox(&ext, &profile.bbox) {
        return None;
    }
    let (w, h, tw, th) = (
        width as usize,
        height as usize,
        tile_w as usize,
        tile_h as usize,
    );
    let mut pixels = vec![0u8; w * h * channels];
    for (i, &offset) in offsets.iter().enumerate() {
        let (x0, y0) = ((i % cols as usize) * tw, (i / cols as usize) * th);
        let tile = &raw[offset as usize..offset as usize + per_tile];
        for y in 0..th.min(h - y0) {
            let n = tw.min(w - x0) * channels;
            let src = y * tw * channels;
            let dst = ((y0 + y) * w + x0) * channels;
            pixels[dst..dst + n].copy_from_slice(&tile[src..src + n]);
        }
    }
    let sample = json!({
        "kind": "geotiff_range_sample",
        "tile_width": tile_w,
        "tile_height": tile_h,
        "tile_count": tile_count,
        "pixel_size": [scale[0], scale[1]],
        "band_count": channels,
        "range_bytes": raw.len(),
    });
    let Value::Object(sample) = sample else {
        return None;
    };
    Some((
        Raster {
            width,
            height,
            rgba: to_rgba(&pixels, channels),
        },
        sample,
    ))
}

pub(super) fn geotiff_preview(
    profile: &Profile,
    fetch: &mut Fetch,
) -> Result<Map<String, Value>, Fail> {
    // The transport requires an exact whole-object 206 for the "tiff" profile.
    let raw = fetch(&profile.endpoint, Media::Tiff, MAP_MAX)?;
    let (raster, sample) = decode_geotiff(&raw, profile).ok_or_else(unavailable)?;
    let mut out = image_fields(raster.width as u32, raster.height as u32, &raster.rgba);
    out.insert("sample".into(), Value::Object(sample));
    Ok(out)
}

// -------------------------------------------------------------------- COG

const PREFIX_LIMIT: u64 = 64 * 1024;
const MAX_RANGES: u32 = 17;
const MAX_BYTES: u64 = 4 * 1024 * 1024;
const MAX_TILE_COMPRESSED: u64 = 1024 * 1024;
const MAX_TILES_IN_METADATA: usize = 4096;
const MAX_LEVELS: usize = 6;
const MAX_OUTPUT: i64 = 512;
const MAX_OBJECT: u64 = 1 << 31;
const TOTAL: Duration = Duration::from_secs(15);

const COG_REQUIRED: [u16; 11] = [256, 257, 258, 259, 262, 277, 284, 322, 323, 324, 325];
const GEO: [u16; 3] = [33550, 33922, 34735];
const COG_OPTIONAL: [u16; 14] = [
    254, 270, 274, 305, 306, 317, 330, 339, 34736, 34737, 42112, 33550, 33922, 34735,
];
const ASCII_TAGS: [u16; 5] = [270, 305, 306, 34737, 42112];

struct Reader<'f, 'a> {
    url: String,
    fetch: &'f mut RangeFetch<'a>,
    deadline: Instant,
    requests: u32,
    bytes: u64,
    etag: Option<String>,
    total: Option<u64>,
    prefix: Vec<u8>,
}

impl<'f, 'a> Reader<'f, 'a> {
    fn new(url: &str, fetch: &'f mut RangeFetch<'a>) -> Result<Self, Fail> {
        let mut reader = Self {
            url: url.to_owned(),
            fetch,
            deadline: Instant::now() + TOTAL,
            requests: 0,
            bytes: 0,
            etag: None,
            total: None,
            prefix: Vec::new(),
        };
        reader.prefix = reader.range(0, PREFIX_LIMIT - 1)?;
        Ok(reader)
    }

    fn range(&mut self, first: u64, last: u64) -> Result<Vec<u8>, Fail> {
        let remaining = self.deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero()
            || self.requests >= MAX_RANGES
            || first > last
            || last >= MAX_OBJECT
            || self.bytes + last - first + 1 > MAX_BYTES
        {
            return Err(unavailable());
        }
        let timeout = remaining.as_secs_f64().min(5.0);
        let RangeResponse { data, total, etag } = (self.fetch)(
            &self.url,
            first,
            last,
            self.etag.as_deref(),
            self.total,
            timeout,
        )?;
        if !(1..=MAX_OBJECT).contains(&total)
            || !strong_etag(&etag)
            || self.etag.as_ref().is_some_and(|e| *e != etag)
            || self.total.is_some_and(|t| t != total)
            || i128::from(data.len() as u64)
                != i128::from(last.min(total - 1)) - i128::from(first) + 1
            || data.is_empty()
            || Instant::now() >= self.deadline
        {
            return Err(unavailable());
        }
        self.etag = Some(etag);
        self.total = Some(total);
        self.requests += 1;
        self.bytes += data.len() as u64;
        Ok(data)
    }

    fn tile(&mut self, offset: u64, length: u64) -> Result<Vec<u8>, Fail> {
        let total = self.total.ok_or_else(unavailable)?;
        if !(1..=MAX_TILE_COMPRESSED).contains(&length) || length > total || offset > total - length
        {
            return Err(unavailable());
        }
        if offset + length <= self.prefix.len() as u64 {
            return Ok(self.prefix[offset as usize..(offset + length) as usize].to_vec());
        }
        self.range(offset, offset + length - 1)
    }
}

#[derive(Clone, PartialEq)]
struct Level {
    width: u64,
    height: u64,
    tw: u64,
    th: u64,
    channels: u64,
    rgb: bool,
    compression: u64,
    predictor: u64,
    offsets: Vec<u64>,
    lengths: Vec<u64>,
    tags: Tags,
}

impl Level {
    fn cols(&self) -> u64 {
        self.width.div_ceil(self.tw)
    }
}

fn directory(
    raw: &[u8],
    endian: Endian,
    offset: usize,
    intervals: &mut Vec<(usize, usize)>,
) -> Option<(Tags, u32)> {
    if raw.len() < 2 || !(8..=raw.len() - 2).contains(&offset) {
        return None;
    }
    let count = usize::from(endian.u16(raw, offset)?);
    let end = offset + 2 + count * 12 + 4;
    if !(11..=25).contains(&count) || end > raw.len() || overlaps(intervals, offset, end) {
        return None;
    }
    intervals.push((offset, end));
    let mut tags = Tags::new();
    for index in 0..count {
        let pos = offset + 2 + 12 * index;
        let (tag, kind, n) = (
            endian.u16(raw, pos)?,
            endian.u16(raw, pos + 2)?,
            endian.u32(raw, pos + 4)? as usize,
        );
        if !(COG_REQUIRED.contains(&tag) || COG_OPTIONAL.contains(&tag))
            || tags.contains_key(&tag)
            || !(1..=MAX_TILES_IN_METADATA).contains(&n)
        {
            return None;
        }
        let size = if kind == 2 {
            if !ASCII_TAGS.contains(&tag) {
                return None;
            }
            n
        } else {
            if ASCII_TAGS.contains(&tag) || !matches!(kind, 3 | 4 | 12) {
                return None;
            }
            if [33550, 33922, 34736].contains(&tag) != (kind == 12)
                || (tag == 34735 && kind != 3)
                || (kind == 12 && n > 32)
            {
                return None;
            }
            n * [0, 0, 0, 2, 4, 0, 0, 0, 0, 0, 0, 0, 8][usize::from(kind)]
        };
        let value_offset = if size <= 4 {
            pos + 8
        } else {
            let at = endian.u32(raw, pos + 8)? as usize;
            if raw.len() < size
                || !(8..=raw.len() - size).contains(&at)
                || overlaps(intervals, at, at + size)
            {
                return None;
            }
            intervals.push((at, at + size));
            at
        };
        let value = if kind == 2 {
            let text = raw.get(value_offset..value_offset + size)?;
            if !text.is_ascii() || text[..text.len() - 1].contains(&0) {
                return None;
            }
            Tag::Ascii(text.to_vec())
        } else {
            endian.values(raw, kind, n, value_offset)?
        };
        tags.insert(tag, value);
    }
    if !COG_REQUIRED.iter().all(|t| tags.contains_key(t)) {
        return None;
    }
    Some((tags, endian.u32(raw, end - 4)?))
}

fn level(tags: Tags) -> Option<Level> {
    let (width, height) = (scalar(&tags, 256, None)?, scalar(&tags, 257, None)?);
    let (tw, th) = (scalar(&tags, 322, None)?, scalar(&tags, 323, None)?);
    let (channels, photo) = (scalar(&tags, 277, None)?, scalar(&tags, 262, None)?);
    let rgb = match (channels, photo) {
        (1, 1) => false,
        (3, 2) => true,
        _ => return None,
    };
    let (compression, predictor) = (scalar(&tags, 259, None)?, scalar(&tags, 317, Some(1))?);
    let ones = vec![1u64; channels as usize];
    if !(1..=32768).contains(&width)
        || !(1..=32768).contains(&height)
        || !(16..=512).contains(&tw)
        || !(16..=512).contains(&th)
        || tw % 16 != 0
        || th % 16 != 0
        || ints(&tags, 258)? != vec![8u64; channels as usize]
        || ![1, 8, 32946].contains(&compression)
        || ![1, 2].contains(&predictor)
        || (compression == 1 && predictor != 1)
        || scalar(&tags, 284, None)? != 1
        || scalar(&tags, 274, Some(1))? != 1
        || (tags.contains_key(&339) && ints(&tags, 339)? != ones)
    {
        return None;
    }
    let (offsets, lengths) = (ints(&tags, 324)?, ints(&tags, 325)?);
    let n = (width.div_ceil(tw) * height.div_ceil(th)) as usize;
    if n > MAX_TILES_IN_METADATA || offsets.len() != n || lengths.len() != n {
        return None;
    }
    Some(Level {
        width,
        height,
        tw,
        th,
        channels,
        rgb,
        compression,
        predictor,
        offsets,
        lengths,
        tags,
    })
}

fn isclose_rel(a: f64, b: f64, rel: f64) -> bool {
    super::isclose(a, b, rel, 0.0)
}

fn georeference(level: &Level, crs: i64) -> Option<BBox> {
    let tags = &level.tags;
    let (scale, tie) = north_up(tags)?;
    let keys = ints(tags, 34735)?;
    if !(4..=128).contains(&keys.len())
        || keys[..3] != [1, 1, 0]
        || keys.len() as u64 != 4 + 4 * keys[3]
    {
        return None;
    }
    let mut actual = BTreeMap::new();
    let mut seen = BTreeSet::new();
    for k in keys[4..].chunks_exact(4) {
        let (key, location, count, index) = (k[0], k[1], k[2], k[3]);
        if !seen.insert(key) || count == 0 {
            return None;
        }
        if location == 0 && count == 1 {
            actual.insert(key, index);
        } else if location == 34737 && [1026, 2049, 3073].contains(&key) {
            // Citations are bounded ignored labels; do not read external references.
            let Some(Tag::Ascii(strings)) = tags.get(&34737) else {
                return None;
            };
            if index > (strings.len() as u64).checked_sub(count)? {
                return None;
            }
        } else if location == 34736 && count == 1 && [2057, 2059].contains(&key) {
            let values = numbers(tags, 34736)?;
            let expected = if key == 2057 {
                6378137.0
            } else {
                298.257223563
            };
            if index >= values.len() as u64 || !isclose_rel(values[index as usize], expected, 1e-12)
            {
                return None;
            }
        } else {
            return None;
        }
    }
    let required: BTreeMap<u64, u64> = if crs == 4326 {
        [(1024, 2), (1025, 1), (2048, 4326)].into()
    } else {
        [(1024, 1), (1025, 1), (3072, 3857)].into()
    };
    let mut optional: BTreeMap<u64, u64> = [(2054, 9102), (2050, 6326), (2056, 7030)].into();
    if crs == 3857 {
        optional.extend([(2048, 4326), (3076, 9001)]);
    }
    if !required.iter().all(|(k, v)| actual.get(k) == Some(v))
        || actual
            .iter()
            .any(|(k, v)| !required.contains_key(k) && optional.get(k) != Some(v))
    {
        return None;
    }
    extent(&tie, &scale, level.width, level.height, crs)
}

fn pyramid(reader: &Reader, profile: &Profile, config: &CogProfile) -> Option<Vec<Level>> {
    let raw = &reader.prefix;
    let total = reader.total?;
    let (endian, version, first) = header(raw).filter(|_| raw.len() >= 8)?;
    let first = first as usize;
    if version != 42 || !(8..=4096).contains(&first) {
        return None;
    }
    let marker = b"KNOWN_INCOMPATIBLE_EDITION=YES";
    if raw[..first.min(raw.len())]
        .windows(marker.len())
        .any(|w| w == marker)
    {
        return None;
    }
    let mut intervals = vec![(0, first)];
    let mut todo = std::collections::VecDeque::from([first as u64]);
    let mut seen = BTreeSet::new();
    let mut levels = Vec::new();
    while let Some(offset) = todo.pop_front() {
        if seen.contains(&offset) || seen.len() >= MAX_LEVELS {
            return None;
        }
        seen.insert(offset);
        let (tags, subsequent) =
            directory(raw, endian, usize::try_from(offset).ok()?, &mut intervals)?;
        let sub_ifds = if tags.contains_key(&330) {
            ints(&tags, 330)?
        } else {
            Vec::new()
        };
        levels.push(level(tags)?);
        if subsequent != 0 {
            todo.push_back(u64::from(subsequent));
        }
        todo.extend(sub_ifds);
    }
    let base = levels.first()?;
    if scalar(&base.tags, 254, Some(0))? != 0
        || (base.width, base.height) != (config.source_width, config.source_height)
        || !near_bbox(&georeference(base, profile.crs)?, &config.source_bbox)
        || levels.iter().any(|l| l.width > base.width)
    {
        return None;
    }
    // Stable descending-width sort in place; the base directory stays first.
    levels.sort_by_key(|l| std::cmp::Reverse(l.width));
    let base = &levels[0];
    let mut last_factor = 0;
    let metadata_end = intervals.iter().map(|i| i.1).max()? as u64;
    let mut tiles_so_far = 0;
    for (i, level) in levels.iter().enumerate() {
        if level.rgb != base.rgb || base.width % level.width != 0 || base.height % level.height != 0
        {
            return None;
        }
        let factor = base.width / level.width;
        if factor != base.height / level.height
            || factor <= last_factor
            || !factor.is_power_of_two()
            || (factor > 1 && scalar(&level.tags, 254, Some(0))? != 1)
        {
            return None;
        }
        last_factor = factor;
        let geo_keys = [33550, 33922, 34735, 34736, 34737];
        if i > 0
            && geo_keys.iter().any(|k| level.tags.contains_key(k))
            && (!GEO.iter().all(|k| level.tags.contains_key(k))
                || !near_bbox(&georeference(level, profile.crs)?, &config.source_bbox))
        {
            return None;
        }
        tiles_so_far += level.offsets.len();
        if tiles_so_far > MAX_TILES_IN_METADATA {
            return None;
        }
    }
    // Smallest overview data first, row-major; metadata before every tile.
    let mut last = metadata_end;
    for level in levels.iter().rev() {
        for (&offset, &length) in level.offsets.iter().zip(&level.lengths) {
            if offset < last
                || !(1..=MAX_TILE_COMPRESSED).contains(&length)
                || offset + length > total
                || (level.compression == 1 && length != level.tw * level.th * level.channels)
            {
                return None;
            }
            last = offset + length;
        }
    }
    Some(levels)
}

fn decode_tile(data: Vec<u8>, level: &Level) -> Option<Vec<u8>> {
    let size = (level.tw * level.th * level.channels) as usize;
    let mut pixels = if level.compression == 1 {
        data
    } else {
        inflate_exact(&data, size)?
    };
    if pixels.len() != size {
        return None;
    }
    if level.predictor == 2 {
        let (stride, ch) = (
            (level.tw * level.channels) as usize,
            level.channels as usize,
        );
        for start in (0..size).step_by(stride) {
            for pos in start + ch..start + stride {
                pixels[pos] = pixels[pos].wrapping_add(pixels[pos - ch]);
            }
        }
    }
    Some(pixels)
}

#[allow(clippy::too_many_arguments)]
fn indices(
    min: f64,
    max: f64,
    origin: f64,
    scale: f64,
    size: u64,
    n: i64,
    north: bool,
) -> Vec<u64> {
    let step = (max - min) / n as f64;
    (0..n)
        .map(|idx| {
            let value = if north {
                max - (idx as f64 + 0.5) * step
            } else {
                min + (idx as f64 + 0.5) * step
            };
            let offset = if north {
                origin - value
            } else {
                value - origin
            };
            let raw = (offset / scale).floor();
            // Pixel-center nearest sample, clamped at the outer boundary.
            (raw.max(0.0) as u64).min(size - 1)
        })
        .collect()
}

pub(super) fn cog_preview(
    profile: &Profile,
    range_fetch: &mut RangeFetch,
    viewport: &[Value],
    width: i64,
    height: i64,
) -> Result<Map<String, Value>, Fail> {
    let Some(config) = &profile.cog else {
        return Err(forbidden("PROVIDER_DISABLED", "COG viewport not approved"));
    };
    let numbers: Option<Vec<f64>> = viewport.iter().map(Value::as_f64).collect();
    let Some(view) = numbers
        .filter(|v| v.len() == 4)
        .and_then(|v| bbox(&v, profile.crs))
    else {
        return Err(invalid("INVALID_VIEWPORT", "invalid viewport bounds"));
    };
    if !contains(&profile.bbox, &view) {
        return Err(forbidden(
            "VIEWPORT_FORBIDDEN",
            "viewport outside approved bounds",
        ));
    }
    if !(1..=MAX_OUTPUT).contains(&width) || !(1..=MAX_OUTPUT).contains(&height) {
        return Err(invalid(
            "INVALID_VIEWPORT",
            "unsupported viewport dimensions",
        ));
    }
    let mut reader = Reader::new(&profile.endpoint, range_fetch)?;
    let levels = pyramid(&reader, profile, config).ok_or_else(unavailable)?;
    let [a, b, c, d] = config.source_bbox;
    let [x0, y0, x1, y1] = view;
    let (desired_x, desired_y) = ((x1 - x0) / width as f64, (y1 - y0) / height as f64);
    let mut level_index = 0;
    for (i, candidate) in levels.iter().enumerate() {
        // Coarsest native resolution no coarser than requested.
        if (c - a) / candidate.width as f64 <= desired_x * (1.0 + 1e-10)
            && (d - b) / candidate.height as f64 <= desired_y * (1.0 + 1e-10)
        {
            level_index = i;
        }
    }
    let level = &levels[level_index];
    let (dx, dy) = ((c - a) / level.width as f64, (d - b) / level.height as f64);
    let xs = indices(x0, x1, a, dx, level.width, width, false);
    let ys = indices(y0, y1, d, dy, level.height, height, true);
    let rows: BTreeSet<u64> = ys.iter().map(|y| y / level.th).collect();
    let cols: BTreeSet<u64> = xs.iter().map(|x| x / level.tw).collect();
    let rows: Vec<u64> = rows.into_iter().collect();
    let cols: Vec<u64> = cols.into_iter().collect();
    // Ascending tile index, which is also the slot order `row * cols + col`.
    let ids: Vec<u64> = rows
        .iter()
        .flat_map(|r| cols.iter().map(move |col| r * level.cols() + col))
        .collect();
    if ids.len() > (MAX_RANGES - 1) as usize {
        return Err(unavailable());
    }
    let mut tiles = Vec::with_capacity(ids.len());
    for &i in &ids {
        let data = reader.tile(level.offsets[i as usize], level.lengths[i as usize])?;
        tiles.push(decode_tile(data, level).ok_or_else(unavailable)?);
    }
    if Instant::now() >= reader.deadline {
        return Err(unavailable());
    }
    // Resolve each output column's tile once, then sample straight into RGBA.
    let ch = level.channels as usize;
    let slot = |sorted: &[u64], v: u64| sorted.binary_search(&v).map_err(|_| unavailable());
    let columns = xs
        .iter()
        .map(|&x| slot(&cols, x / level.tw).map(|column| (column, (x % level.tw) as usize)))
        .collect::<Result<Vec<_>, _>>()?;
    let mut pixels = Vec::with_capacity((width * height) as usize * 4);
    for &y in &ys {
        let first = slot(&rows, y / level.th)? * cols.len();
        let line = ((y % level.th) * level.tw) as usize;
        for &(column, x) in &columns {
            let address = (line + x) * ch;
            pixels.extend_from_slice(&rgba(&tiles[first + column][address..address + ch]));
        }
    }
    let mut out = image_fields(width as u32, height as u32, &pixels);
    if Instant::now() >= reader.deadline {
        return Err(unavailable());
    }
    let factor = levels[0].width / level.width;
    let (min_x, max_x) = (
        xs.iter().min().copied().unwrap_or(0),
        xs.iter().max().copied().unwrap_or(0),
    );
    let (min_y, max_y) = (
        ys.iter().min().copied().unwrap_or(0),
        ys.iter().max().copied().unwrap_or(0),
    );
    let factor_y = levels[0].height / level.height;
    out.insert(
        "sample".into(),
        json!({
            "kind": "cog_window_sample",
            "tile_width": level.tw,
            "tile_height": level.th,
            "tile_count": ids.len(),
            "band_count": level.channels,
            "overview_index": level_index,
            "overview_scale": factor,
            "overview_count": levels.len() - 1,
            "source_size": [levels[0].width, levels[0].height],
            "overview_pixel_window": [min_x, min_y, max_x + 1, max_y + 1],
            "source_pixel_window": [
                min_x * factor, min_y * factor_y, (max_x + 1) * factor, (max_y + 1) * factor_y
            ],
            "pixel_size": [dx, dy],
            "compression": if level.compression == 1 { "none" } else { "deflate" },
            "predictor": level.predictor,
            "range_requests": reader.requests,
            "range_bytes": reader.bytes,
            "object_bytes": reader.total,
            "allow_viewport": config.allow_viewport,
            "approved_bbox": profile.bbox,
        }),
    );
    Ok(out)
}

#[cfg(test)]
pub(super) mod fixtures {
    //! Hand-built TIFF fixtures (independent of the decoder under test).
    pub fn entry(tag: u16, kind: u16, values: &[f64]) -> (u16, u16, Vec<u8>) {
        let mut data = Vec::new();
        for v in values {
            match kind {
                3 => data.extend((*v as u16).to_le_bytes()),
                4 => data.extend((*v as u32).to_le_bytes()),
                _ => data.extend(v.to_le_bytes()),
            }
        }
        (tag, kind, data)
    }

    /// Little-endian classic TIFF: IFDs back-to-back, then out-of-line values,
    /// then data blocks. Tags 324 are patched to block offsets.
    pub fn tiff(ifds: Vec<Vec<(u16, u16, Vec<u8>)>>, blocks: Vec<Vec<Vec<u8>>>) -> Vec<u8> {
        let mut pos = 8;
        let mut ifd_offsets = Vec::new();
        for ifd in &ifds {
            ifd_offsets.push(pos);
            pos += 2 + 12 * ifd.len() + 4;
        }
        let values_start = pos;
        let mut value_bytes = 0;
        for ifd in &ifds {
            for (_, _, data) in ifd {
                if data.len() > 4 {
                    value_bytes += data.len();
                }
            }
        }
        let mut data_pos = values_start + value_bytes;
        // Smallest level (last IFD) data first.
        let mut block_offsets = vec![Vec::new(); ifds.len()];
        for level in (0..ifds.len()).rev() {
            for block in &blocks[level] {
                block_offsets[level].push(data_pos as u32);
                data_pos += block.len();
            }
        }
        let mut out = b"II*\0".to_vec();
        out.extend((8u32).to_le_bytes());
        let mut values = Vec::new();
        for (level, ifd) in ifds.iter().enumerate() {
            out.extend((ifd.len() as u16).to_le_bytes());
            for (tag, kind, data) in ifd {
                let data = if *tag == 324 {
                    block_offsets[level]
                        .iter()
                        .flat_map(|o| o.to_le_bytes())
                        .collect()
                } else {
                    data.clone()
                };
                let n = data.len() / [0, 0, 0, 2, 4, 0, 0, 0, 0, 0, 0, 0, 8][usize::from(*kind)];
                out.extend(tag.to_le_bytes());
                out.extend(kind.to_le_bytes());
                out.extend((n as u32).to_le_bytes());
                if data.len() <= 4 {
                    let mut inline = data.clone();
                    inline.resize(4, 0);
                    out.extend(inline);
                } else {
                    out.extend(((values_start + values.len()) as u32).to_le_bytes());
                    values.extend(data);
                }
            }
            let next = ifd_offsets.get(level + 1).copied().unwrap_or(0) as u32;
            out.extend(next.to_le_bytes());
        }
        out.extend(values);
        for level in (0..ifds.len()).rev() {
            for block in &blocks[level] {
                out.extend(block);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::{entry, tiff};
    use super::*;
    use crate::provider_native::{tests::profile_for, Protocol};

    fn gray_tiff(epsg: f64, compression: f64) -> Vec<u8> {
        let ifd = vec![
            entry(256, 4, &[32.0]),
            entry(257, 4, &[32.0]),
            entry(258, 3, &[8.0]),
            entry(259, 3, &[compression]),
            entry(262, 3, &[1.0]),
            entry(277, 3, &[1.0]),
            entry(284, 3, &[1.0]),
            entry(322, 4, &[16.0]),
            entry(323, 4, &[16.0]),
            entry(324, 4, &[0.0; 4]),
            entry(325, 4, &[256.0; 4]),
            entry(33550, 12, &[1.0 / 32.0, 1.0 / 32.0, 0.0]),
            entry(33922, 12, &[0.0, 0.0, 0.0, 105.5, 21.5, 0.0]),
            entry(
                34735,
                3,
                &[
                    1., 1., 0., 3., 1024., 0., 1., 2., 1025., 0., 1., 1., 2048., 0., 1., epsg,
                ],
            ),
        ];
        let blocks = (0..4u8).map(|q| vec![q * 60; 256]).collect();
        tiff(vec![ifd], vec![blocks])
    }

    #[test]
    fn geotiff_decodes_quadrants_and_rejects_layout_violations() {
        let profile = profile_for(Protocol::CogGeotiff, 4326, [105.5, 20.5, 106.5, 21.5]);
        let raw = gray_tiff(4326.0, 1.0);
        let (raster, sample) = decode_geotiff(&raw, &profile).unwrap();
        assert_eq!((raster.width, raster.height), (32, 32));
        assert_eq!(&raster.rgba[..4], &[0, 0, 0, 255]);
        assert_eq!(&raster.rgba[16 * 4..16 * 4 + 4], &[60, 60, 60, 255]);
        assert_eq!(
            &raster.rgba[(16 * 32) * 4..(16 * 32) * 4 + 4],
            &[120, 120, 120, 255]
        );
        assert_eq!(sample["tile_count"], 4);
        assert_eq!(sample["pixel_size"], json!([1.0 / 32.0, 1.0 / 32.0]));
        assert!(decode_geotiff(&gray_tiff(3857.0, 1.0), &profile).is_none());
        assert!(decode_geotiff(&gray_tiff(4326.0, 8.0), &profile).is_none());
        let mut trailing = raw.clone();
        trailing.push(0);
        assert!(decode_geotiff(&trailing, &profile).is_none());
        assert!(decode_geotiff(&raw[..raw.len() - 1], &profile).is_none());
        let mut chained = raw.clone();
        let next = 8 + 2 + 14 * 12;
        chained[next] = 8;
        assert!(decode_geotiff(&chained, &profile).is_none());
        let moved = profile_for(Protocol::CogGeotiff, 4326, [105.0, 20.5, 106.5, 21.5]);
        assert!(decode_geotiff(&raw, &moved).is_none());
    }

    fn cog(levels: &[(u64, u8)], tile: u64, deflate: bool) -> Vec<u8> {
        let mut ifds = Vec::new();
        let mut blocks = Vec::new();
        for (i, &(w, value)) in levels.iter().enumerate() {
            let n = (w / tile) * (w / tile);
            let raw = vec![value; (tile * tile) as usize];
            let block = if deflate {
                miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6)
            } else {
                raw
            };
            let mut ifd = vec![
                entry(256, 4, &[w as f64]),
                entry(257, 4, &[w as f64]),
                entry(258, 3, &[8.0]),
                entry(259, 3, &[if deflate { 8.0 } else { 1.0 }]),
                entry(262, 3, &[1.0]),
                entry(277, 3, &[1.0]),
                entry(284, 3, &[1.0]),
                entry(322, 4, &[tile as f64]),
                entry(323, 4, &[tile as f64]),
                entry(324, 4, &vec![0.0; n as usize]),
                entry(325, 4, &vec![block.len() as f64; n as usize]),
            ];
            if i == 0 {
                ifd.push(entry(33550, 12, &[1.0 / w as f64, 1.0 / w as f64, 0.0]));
                ifd.push(entry(33922, 12, &[0.0, 0.0, 0.0, 105.0, 21.0, 0.0]));
                ifd.push(entry(
                    34735,
                    3,
                    &[
                        1., 1., 0., 3., 1024., 0., 1., 2., 1025., 0., 1., 1., 2048., 0., 1., 4326.,
                    ],
                ));
            } else {
                ifd.insert(0, entry(254, 4, &[1.0]));
            }
            ifds.push(ifd);
            blocks.push(vec![block; n as usize]);
        }
        tiff(ifds, blocks)
    }

    struct Object {
        bytes: Vec<u8>,
        etags: Vec<&'static str>,
        calls: Vec<(u64, u64)>,
    }

    impl Object {
        fn fetch(
            &mut self,
            _: &str,
            first: u64,
            last: u64,
            _: Option<&str>,
            _: Option<u64>,
            _: f64,
        ) -> Result<RangeResponse, Fail> {
            let etag = self.etags[self.calls.len().min(self.etags.len() - 1)].to_owned();
            self.calls.push((first, last));
            let total = self.bytes.len() as u64;
            let end = (last + 1).min(total) as usize;
            Ok(RangeResponse {
                data: self.bytes[first as usize..end].to_vec(),
                total,
                etag,
            })
        }
    }

    fn cog_profile() -> Profile {
        let mut profile = profile_for(Protocol::CogGeotiff, 4326, [105.0, 20.0, 106.0, 21.0]);
        profile.cog = Some(CogProfile {
            source_bbox: [105.0, 20.0, 106.0, 21.0],
            source_width: 1024,
            source_height: 1024,
            allow_viewport: true,
        });
        profile
    }

    #[test]
    fn cog_selects_overview_and_pins_object_version() {
        let profile = cog_profile();
        let bytes = cog(&[(1024, 10), (512, 20), (256, 30)], 128, true);
        let mut object = Object {
            bytes: bytes.clone(),
            etags: vec!["\"v1\""],
            calls: vec![],
        };
        let mut fetch = |u: &str, f, l, e: Option<&str>, t, s| object.fetch(u, f, l, e, t, s);
        let bbox = [105.0, 20.0, 106.0, 21.0].map(|v| json!(v));
        let out = cog_preview(&profile, &mut fetch, &bbox, 256, 256).unwrap();
        assert_eq!(out["sample"]["overview_index"], 2);
        assert_eq!(out["sample"]["overview_scale"], 4);
        let narrow = [105.0, 20.875, 105.125, 21.0].map(|v| json!(v));
        let out = cog_preview(&profile, &mut fetch, &narrow, 128, 128).unwrap();
        assert_eq!(out["sample"]["overview_index"], 0);
        assert_eq!(
            out["sample"]["source_pixel_window"],
            json!([0, 0, 128, 128])
        );
        // Uncompressed base tiles lie beyond the metadata prefix: a second pinned
        // range is needed, and a changed ETag there is rejected.
        let raw = cog(&[(1024, 10), (512, 20), (256, 30)], 128, false);
        let mut same = Object {
            bytes: raw.clone(),
            etags: vec!["\"v1\""],
            calls: vec![],
        };
        let mut fetch = |u: &str, f, l, e: Option<&str>, t, s| same.fetch(u, f, l, e, t, s);
        let out = cog_preview(&profile, &mut fetch, &narrow, 128, 128).unwrap();
        assert_eq!(
            (
                out["sample"]["range_requests"].as_u64(),
                out["sample"]["compression"].as_str()
            ),
            (Some(2), Some("none"))
        );
        let mut changed = Object {
            bytes: raw,
            etags: vec!["\"v1\"", "\"v2\""],
            calls: vec![],
        };
        let mut fetch = |u: &str, f, l, e: Option<&str>, t, s| changed.fetch(u, f, l, e, t, s);
        assert!(
            matches!(cog_preview(&profile, &mut fetch, &narrow, 128, 128), Err(Fail::Domain(s, _)) if s.as_u16() == 502)
        );
        assert_eq!(changed.calls.len(), 2);
        let mut weak = Object {
            bytes,
            etags: vec!["W/\"v1\""],
            calls: vec![],
        };
        let mut fetch = |u: &str, f, l, e: Option<&str>, t, s| weak.fetch(u, f, l, e, t, s);
        assert!(cog_preview(&profile, &mut fetch, &narrow, 128, 128).is_err());
    }

    #[test]
    fn cog_viewport_errors_and_bombs() {
        let profile = cog_profile();
        let mut never = |_: &str, _, _, _: Option<&str>, _, _| -> Result<RangeResponse, Fail> {
            panic!("no fetch")
        };
        let code = |r: Result<Map<String, Value>, Fail>| match r {
            Err(Fail::Domain(s, body)) => (s.as_u16(), body["code"].as_str().unwrap().to_owned()),
            _ => panic!(),
        };
        let outside = [104.0, 20.0, 105.5, 21.0].map(|v| json!(v));
        assert_eq!(
            code(cog_preview(&profile, &mut never, &outside, 1, 1)),
            (403, "VIEWPORT_FORBIDDEN".into())
        );
        let reversed = [106.0, 20.0, 105.0, 21.0].map(|v| json!(v));
        assert_eq!(
            code(cog_preview(&profile, &mut never, &reversed, 1, 1)),
            (422, "INVALID_VIEWPORT".into())
        );
        let full = [105.0, 20.0, 106.0, 21.0].map(|v| json!(v));
        assert_eq!(
            code(cog_preview(&profile, &mut never, &full, 513, 1)),
            (422, "INVALID_VIEWPORT".into())
        );
        // A tile that inflates beyond its declared size is rejected.
        let tile = (128 * 128) as usize;
        assert!(inflate_exact(
            &miniz_oxide::deflate::compress_to_vec_zlib(&vec![1; tile + 1], 6),
            tile
        )
        .is_none());
        let mut stream = miniz_oxide::deflate::compress_to_vec_zlib(&vec![1; tile], 6);
        assert!(inflate_exact(&stream, tile).is_some());
        stream.push(0);
        assert!(inflate_exact(&stream, tile).is_none());
        stream.pop();
        let n = stream.len();
        stream[n - 1] ^= 1; // Adler-32 mismatch
        assert!(inflate_exact(&stream, tile).is_none());
    }
}
