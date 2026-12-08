//! PMTiles v3 archives as OpenVietGIS writes them (SPEC 103 FR-006): one clustered root
//! directory in the first 16 KiB, gzip directories and metadata, uncompressed tiles. No I/O:
//! the raster worker writes the bytes, the API reads them through bounded ranges.

/// Fixed header size.
pub const HEADER: usize = 127;
/// Header and root directory must fit in the first 16 KiB, the first range a reader asks for.
pub const ROOT_LIMIT: usize = 16_384;
/// Tile types in the header.
pub const PNG: u8 = 2;
pub const WEBP: u8 = 4;
const NONE: u8 = 1;
const GZIP: u8 = 2;
const MAX_ZOOM: u8 = 24;
const MAX_ENTRIES: u64 = 65_536;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// Not an archive this crate writes, or inconsistent sections.
    Invalid,
    /// Beyond the single-root-directory layout.
    Limit,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Invalid => "Invalid PMTiles archive",
            Self::Limit => "PMTiles archive exceeds its single-directory limit",
        })
    }
}

impl std::error::Error for Error {}

/// Hilbert tile ID of `z/x/y` (XYZ scheme).
pub fn tile_id(z: u8, x: u32, y: u32) -> Result<u64, Error> {
    if z > MAX_ZOOM {
        return Err(Error::Invalid);
    }
    let n = 1u64 << z;
    let (mut x, mut y) = (u64::from(x), u64::from(y));
    if x >= n || y >= n {
        return Err(Error::Invalid);
    }
    let mut d = 0u64;
    let mut s = n / 2;
    while s > 0 {
        let rx = u64::from((x & s) > 0);
        let ry = u64::from((y & s) > 0);
        // Lower levels only see the bits below `s`.
        (x, y) = (x & (s - 1), y & (s - 1));
        d += s * s * ((3 * rx) ^ ry);
        if ry == 0 {
            if rx == 1 {
                x = s - 1 - x;
                y = s - 1 - y;
            }
            std::mem::swap(&mut x, &mut y);
        }
        s /= 2;
    }
    Ok((n * n - 1) / 3 + d)
}

/// One directory entry; `run == 0` would point to a leaf directory, which this layout never has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    pub id: u64,
    pub run: u64,
    pub offset: u64,
    pub len: u64,
}

/// The header fields this layout uses. Sections are `(offset, length)` in the archive.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Header {
    pub root: (u64, u64),
    pub metadata: (u64, u64),
    pub tiles: (u64, u64),
    pub tile_type: u8,
    pub min_zoom: u8,
    pub max_zoom: u8,
    /// West, south, east, north in degrees.
    pub bounds: [f64; 4],
}

fn u64_at(h: &[u8], i: usize) -> u64 {
    u64::from_le_bytes(h[i..i + 8].try_into().expect("header field"))
}

fn e7(degrees: f64) -> i32 {
    (degrees * 1e7).round() as i32
}

impl Header {
    /// Validate the fixed header of an archive of `total` bytes.
    pub fn decode(h: &[u8], total: u64) -> Result<Self, Error> {
        if h.len() < HEADER || &h[..7] != b"PMTiles" || h[7] != 3 {
            return Err(Error::Invalid);
        }
        // Clustered, uncompressed directories and tiles, a known tile type, sane zooms.
        if h[96] != 1 || h[97] != GZIP || h[98] != NONE || !matches!(h[99], PNG | WEBP) {
            return Err(Error::Invalid);
        }
        if h[100] > h[101] || h[101] > MAX_ZOOM {
            return Err(Error::Invalid);
        }
        let section = |i: usize| {
            let (offset, len) = (u64_at(h, i), u64_at(h, i + 8));
            let end = offset.checked_add(len).ok_or(Error::Invalid)?;
            if offset < HEADER as u64 || end > total {
                return Err(Error::Invalid);
            }
            Ok((offset, len))
        };
        let (root, metadata, leaves, tiles) =
            (section(8)?, section(24)?, section(40)?, section(56)?);
        if leaves.1 != 0 || root.0 + root.1 > ROOT_LIMIT as u64 {
            return Err(Error::Limit);
        }
        let i32_at = |i: usize| i32::from_le_bytes(h[i..i + 4].try_into().expect("header field"));
        let bounds = [102, 106, 110, 114].map(|i| f64::from(i32_at(i)) / 1e7);
        Ok(Self {
            root,
            metadata,
            tiles,
            tile_type: h[99],
            min_zoom: h[100],
            max_zoom: h[101],
            bounds,
        })
    }

    fn encode(&self, entries: u64) -> [u8; HEADER] {
        let mut h = [0u8; HEADER];
        h[..7].copy_from_slice(b"PMTiles");
        h[7] = 3;
        let leaves = (self.tiles.0, 0);
        let fields = [
            self.root.0,
            self.root.1,
            self.metadata.0,
            self.metadata.1,
            leaves.0,
            leaves.1,
            self.tiles.0,
            self.tiles.1,
            entries,
            entries,
            entries,
        ];
        for (i, value) in fields.into_iter().enumerate() {
            h[8 + i * 8..16 + i * 8].copy_from_slice(&value.to_le_bytes());
        }
        (h[96], h[97], h[98], h[99]) = (1, GZIP, NONE, self.tile_type);
        (h[100], h[101]) = (self.min_zoom, self.max_zoom);
        for (i, degrees) in self.bounds.into_iter().enumerate() {
            h[102 + i * 4..106 + i * 4].copy_from_slice(&e7(degrees).to_le_bytes());
        }
        h[118] = self.min_zoom;
        let [w, s, e, n] = self.bounds;
        h[119..123].copy_from_slice(&e7((w + e) / 2.).to_le_bytes());
        h[123..127].copy_from_slice(&e7((s + n) / 2.).to_le_bytes());
        h
    }
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
    }
    !crc
}

/// gzip made of stored deflate blocks: every gzip reader accepts it and no codec is needed.
/// shortcut: no compression; directories stay inside the 16 KiB root, compress if leaves appear.
fn gzip(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff];
    let mut chunks = data.chunks(0xffff).peekable();
    if data.is_empty() {
        out.extend([1, 0, 0, 0xff, 0xff]);
    }
    while let Some(chunk) = chunks.next() {
        out.push(u8::from(chunks.peek().is_none()));
        let len = chunk.len() as u16;
        out.extend(len.to_le_bytes());
        out.extend((!len).to_le_bytes());
        out.extend_from_slice(chunk);
    }
    out.extend(crc32(data).to_le_bytes());
    out.extend((data.len() as u32).to_le_bytes());
    out
}

/// Inverse of the writer's gzip; other deflate encodings and damaged streams are refused.
pub fn gunzip(data: &[u8]) -> Result<Vec<u8>, Error> {
    if data.len() < 18 || data[..4] != [0x1f, 0x8b, 8, 0] {
        return Err(Error::Invalid);
    }
    let (mut body, trailer) = data[10..].split_at(data.len() - 18);
    let mut out = Vec::new();
    loop {
        let [last, a, b, c, d, rest @ ..] = body else {
            return Err(Error::Invalid);
        };
        let len = u16::from_le_bytes([*a, *b]);
        if *last > 1 || !len != u16::from_le_bytes([*c, *d]) || rest.len() < usize::from(len) {
            return Err(Error::Invalid);
        }
        out.extend_from_slice(&rest[..usize::from(len)]);
        body = &rest[usize::from(len)..];
        if *last == 1 {
            break;
        }
    }
    let size = (out.len() as u32).to_le_bytes();
    if !body.is_empty() || trailer[..4] != crc32(&out).to_le_bytes() || trailer[4..] != size {
        return Err(Error::Invalid);
    }
    Ok(out)
}

fn push_varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push((value as u8) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

fn varint(data: &[u8], i: &mut usize) -> Result<u64, Error> {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let byte = *data.get(*i).ok_or(Error::Invalid)?;
        *i += 1;
        if shift == 63 && byte > 1 {
            return Err(Error::Invalid);
        }
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Ok(value);
        }
    }
    Err(Error::Invalid)
}

/// Encode a gzip directory of entries sorted by ID.
pub fn encode_directory(entries: &[Entry]) -> Vec<u8> {
    let mut out = Vec::new();
    push_varint(&mut out, entries.len() as u64);
    let mut last = 0;
    for e in entries {
        push_varint(&mut out, e.id - last);
        last = e.id;
    }
    for e in entries {
        push_varint(&mut out, e.run);
    }
    for e in entries {
        push_varint(&mut out, e.len);
    }
    for (i, e) in entries.iter().enumerate() {
        let contiguous = i > 0 && entries[i - 1].offset + entries[i - 1].len == e.offset;
        push_varint(&mut out, if contiguous { 0 } else { e.offset + 1 });
    }
    gzip(&out)
}

/// Decode a gzip directory, refusing unsorted, overlapping or leaf entries.
pub fn decode_directory(data: &[u8]) -> Result<Vec<Entry>, Error> {
    let data = &gunzip(data)?[..];
    let mut i = 0;
    let n = varint(data, &mut i)?;
    if n == 0 || n > MAX_ENTRIES || n > data.len() as u64 {
        return Err(Error::Limit);
    }
    let mut entries = Vec::with_capacity(n as usize);
    let mut id = 0u64;
    for j in 0..n {
        let delta = varint(data, &mut i)?;
        if j > 0 && delta == 0 {
            return Err(Error::Invalid);
        }
        id = id.checked_add(delta).ok_or(Error::Invalid)?;
        entries.push(Entry {
            id,
            run: 0,
            offset: 0,
            len: 0,
        });
    }
    for e in &mut entries {
        e.run = varint(data, &mut i)?;
        if e.run == 0 {
            return Err(Error::Limit);
        }
    }
    for e in &mut entries {
        e.len = varint(data, &mut i)?;
        if e.len == 0 {
            return Err(Error::Invalid);
        }
    }
    let mut end: Option<u64> = None;
    for e in &mut entries {
        let raw = varint(data, &mut i)?;
        e.offset = match (raw, end) {
            (0, Some(end)) => end,
            (0, None) => return Err(Error::Invalid),
            (raw, _) => raw - 1,
        };
        end = Some(e.offset.checked_add(e.len).ok_or(Error::Invalid)?);
    }
    let overlapping = entries
        .windows(2)
        .any(|w| w[0].id.saturating_add(w[0].run) > w[1].id);
    if i != data.len() || overlapping {
        return Err(Error::Invalid);
    }
    Ok(entries)
}

/// The entry holding tile `id`.
pub fn find(entries: &[Entry], id: u64) -> Option<Entry> {
    let index = entries.partition_point(|e| e.id <= id).checked_sub(1)?;
    let e = entries[index];
    (id - e.id < e.run).then_some(e)
}

/// What a written archive describes.
pub struct Tileset<'a> {
    pub tile_type: u8,
    pub min_zoom: u8,
    pub max_zoom: u8,
    /// West, south, east, north in degrees.
    pub bounds: [f64; 4],
    /// JSON metadata document (MBTiles keys, with a non-empty `attribution`).
    pub metadata: &'a str,
}

/// One archive of `(tile ID, encoded tile)` pairs, tiles clustered in ID order.
pub fn write(set: &Tileset<'_>, mut tiles: Vec<(u64, Vec<u8>)>) -> Result<Vec<u8>, Error> {
    if tiles.is_empty()
        || set.min_zoom > set.max_zoom
        || set.max_zoom > MAX_ZOOM
        || !matches!(set.tile_type, PNG | WEBP)
        || tiles.iter().any(|(_, data)| data.is_empty())
    {
        return Err(Error::Invalid);
    }
    tiles.sort_by_key(|(id, _)| *id);
    if tiles.windows(2).any(|w| w[0].0 == w[1].0) {
        return Err(Error::Invalid);
    }
    let mut offset = 0u64;
    let entries: Vec<_> = tiles
        .iter()
        .map(|(id, data)| {
            let e = Entry {
                id: *id,
                run: 1,
                offset,
                len: data.len() as u64,
            };
            offset += e.len;
            e
        })
        .collect();
    let root = encode_directory(&entries);
    let metadata = gzip(set.metadata.as_bytes());
    if HEADER + root.len() > ROOT_LIMIT {
        return Err(Error::Limit);
    }
    let root_at = HEADER as u64;
    let metadata_at = root_at + root.len() as u64;
    let tiles_at = metadata_at + metadata.len() as u64;
    let header = Header {
        root: (root_at, root.len() as u64),
        metadata: (metadata_at, metadata.len() as u64),
        tiles: (tiles_at, offset),
        tile_type: set.tile_type,
        min_zoom: set.min_zoom,
        max_zoom: set.max_zoom,
        bounds: set.bounds,
    };
    let mut out = Vec::with_capacity((tiles_at + offset) as usize);
    out.extend_from_slice(&header.encode(entries.len() as u64));
    out.extend_from_slice(&root);
    out.extend_from_slice(&metadata);
    for (_, data) in tiles {
        out.extend_from_slice(&data);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hilbert_ids_match_the_pmtiles_v3_spec() {
        let ids = [
            (0, 0, 0, 0),
            (1, 0, 0, 1),
            (1, 0, 1, 2),
            (1, 1, 1, 3),
            (1, 1, 0, 4),
            (2, 0, 0, 5),
            (2, 3, 0, 20),
            (3, 0, 0, 21),
            (3, 7, 0, 84),
        ];
        for (z, x, y, id) in ids {
            assert_eq!(tile_id(z, x, y), Ok(id), "{z}/{x}/{y}");
        }
        assert!(tile_id(1, 2, 0).is_err() && tile_id(25, 0, 0).is_err());
    }

    #[test]
    fn written_archives_read_back_by_range() {
        let set = Tileset {
            tile_type: WEBP,
            min_zoom: 1,
            max_zoom: 2,
            bounds: [105.5, 20.75, 106.25, 21.5],
            metadata: r#"{"attribution":"OpenVietGIS"}"#,
        };
        let tiles = vec![
            (tile_id(2, 3, 0).unwrap(), vec![7; 300]),
            (tile_id(1, 1, 0).unwrap(), b"tile-1-1-0".to_vec()),
            (tile_id(2, 0, 0).unwrap(), b"tile-2-0-0".to_vec()),
        ];
        let archive = write(&set, tiles.clone()).unwrap();
        let header = Header::decode(&archive, archive.len() as u64).unwrap();
        assert_eq!(
            (header.tile_type, header.min_zoom, header.max_zoom),
            (WEBP, 1, 2)
        );
        assert_eq!(header.bounds, set.bounds);
        let section =
            |(offset, len): (u64, u64)| &archive[offset as usize..(offset + len) as usize];
        assert_eq!(
            gunzip(section(header.metadata)).unwrap(),
            set.metadata.as_bytes()
        );
        let entries = decode_directory(section(header.root)).unwrap();
        for (id, data) in &tiles {
            let e = find(&entries, *id).unwrap();
            let start = header.tiles.0 + e.offset;
            assert_eq!(section((start, e.len)), data.as_slice());
        }
        assert_eq!(find(&entries, tile_id(2, 1, 1).unwrap()), None);

        // Truncated, re-typed or mis-sized archives are refused.
        assert!(Header::decode(&archive, archive.len() as u64 - 1).is_err());
        let mut plain = archive.clone();
        plain[97] = 1;
        assert!(Header::decode(&plain, plain.len() as u64).is_err());
        assert!(write(&set, vec![]).is_err());
        assert!(write(&set, vec![(1, vec![1]), (1, vec![2])]).is_err());
    }

    #[test]
    fn directories_round_trip_and_reject_damage() {
        let entries = [
            Entry {
                id: 3,
                run: 1,
                offset: 0,
                len: 10,
            },
            Entry {
                id: 9,
                run: 2,
                offset: 10,
                len: 5,
            },
            Entry {
                id: 40,
                run: 1,
                offset: 100,
                len: 1,
            },
        ];
        let data = encode_directory(&entries);
        assert_eq!(decode_directory(&data).unwrap(), entries);
        assert_eq!(find(&entries, 10).map(|e| e.id), Some(9));
        assert!(decode_directory(&data[..data.len() - 1]).is_err());
        let mut extra = data.clone();
        extra.push(0);
        assert!(decode_directory(&extra).is_err());
    }
}
