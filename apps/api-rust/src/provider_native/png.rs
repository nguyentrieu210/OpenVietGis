//! `_verified_png`: strict chunk policy, decode with Pillow 13 `convert("RGBA")`
//! semantics (every legal depth/colour type, Adam7, tRNS, short palettes;
//! pixel-exact against a Pillow oracle) and metadata-free RGBA re-encode.
//! Chunks between/after the first IDAT run follow Pillow's `load_end` handlers.
//! Method bytes, partial/missing palettes, short ancillary chunks and
//! gray/RGB tRNS lengths follow Pillow 13 as probed (UNVERIFIED in Rust).
use super::{unavailable, Fail, MAP_MAX, MAP_SIZE};
use crate::cartography::renderer::{push_png_chunk, zlib};
use base64::Engine as _;
use serde_json::{json, Map, Value};

const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

/// Pillow `ZipDecode` (zlib) semantics for PNG IDAT: inflate into exactly the
/// image rows and stop. Data after the last row (extra rows, a truncated
/// trailer, bytes after the stream end) is never examined, while a corrupt
/// stream or an Adler-32 mismatch reached with the final row is rejected.
fn inflate_rows(data: &[u8], size: usize) -> Option<Vec<u8>> {
    use miniz_oxide::inflate::core::inflate_flags::{
        TINFL_FLAG_PARSE_ZLIB_HEADER, TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF,
    };
    use miniz_oxide::inflate::core::{decompress, DecompressorOxide};
    use miniz_oxide::inflate::TINFLStatus;
    let mut state = Box::<DecompressorOxide>::default();
    let mut out = vec![0; size];
    let flags = TINFL_FLAG_PARSE_ZLIB_HEADER | TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF;
    let (status, _, written) = decompress(&mut state, data, &mut out, 0, flags);
    let complete = matches!(
        status,
        TINFLStatus::Done
            | TINFLStatus::HasMoreOutput
            | TINFLStatus::NeedsMoreInput
            | TINFLStatus::FailedCannotMakeProgress
    );
    (complete && written == size).then_some(out)
}

/// Bounded zlib stream that expands to exactly `size` bytes with a valid
/// Adler-32 and no trailing input (Python `decompressobj` eof/unused checks).
pub(super) fn inflate_exact(data: &[u8], size: usize) -> Option<Vec<u8>> {
    use miniz_oxide::inflate::stream::{inflate, InflateState};
    use miniz_oxide::{DataFormat, MZFlush, MZStatus};
    let mut state = InflateState::new_boxed(DataFormat::Zlib);
    let mut out = vec![0; size + 1];
    let result = inflate(&mut state, data, &mut out, MZFlush::Finish);
    (result.status == Ok(MZStatus::StreamEnd)
        && result.bytes_consumed == data.len()
        && result.bytes_written == size)
        .then(|| {
            out.truncate(size);
            out
        })
}

struct Chunk<'a> {
    kind: &'a [u8],
    data: &'a [u8],
}

/// `_check_png_chunks` port; returns the verified chunk list.
fn check_chunks(raw: &[u8]) -> Option<Vec<Chunk<'_>>> {
    check_chunks_of_size(raw, [MAP_SIZE; 2])
}

fn check_chunks_of_size(raw: &[u8], [width, height]: [u32; 2]) -> Option<Vec<Chunk<'_>>> {
    if !raw.starts_with(SIGNATURE) {
        return None;
    }
    let mut offset = 8;
    let mut chunks = Vec::new();
    let mut seen_idat = false;
    let mut seen_end = false;
    while offset < raw.len() {
        if offset + 12 > raw.len() || chunks.len() > 1024 {
            return None;
        }
        let length = u32::from_be_bytes(raw[offset..offset + 4].try_into().ok()?) as usize;
        let kind = &raw[offset + 4..offset + 8];
        let end = offset.checked_add(12)?.checked_add(length)?;
        if end > raw.len() {
            return None;
        }
        let data = &raw[offset + 8..end - 4];
        let crc = u32::from_be_bytes(raw[end - 4..end].try_into().ok()?);
        if crc32fast::hash(&raw[offset + 4..end - 4]) != crc {
            return None;
        }
        if chunks.is_empty() {
            if kind != b"IHDR"
                || length != 13
                || data[..4] != width.to_be_bytes()
                || data[4..8] != height.to_be_bytes()
            {
                return None;
            }
        } else if kind == b"IDAT" {
            seen_idat = true;
        } else if kind == b"IEND" {
            if length != 0 || end != raw.len() || !seen_idat {
                return None;
            }
            seen_end = true;
        } else {
            let limit = match kind {
                b"PLTE" => 768,
                b"tRNS" => 256,
                b"sRGB" => 1,
                b"gAMA" => 4,
                b"cHRM" => 32,
                b"pHYs" => 9,
                _ => return None,
            };
            if length > limit {
                return None;
            }
        }
        chunks.push(Chunk { kind, data });
        offset = end;
    }
    seen_end.then_some(chunks)
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = i16::from(a) + i16::from(b) - i16::from(c);
    let (pa, pb, pc) = (
        (p - i16::from(a)).abs(),
        (p - i16::from(b)).abs(),
        (p - i16::from(c)).abs(),
    );
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

/// Adam7 passes: (x0, y0, dx, dy).
const ADAM7: [(usize, usize, usize, usize); 7] = [
    (0, 0, 8, 8),
    (4, 0, 8, 8),
    (0, 4, 4, 8),
    (2, 0, 4, 4),
    (0, 2, 2, 4),
    (1, 0, 2, 2),
    (0, 1, 1, 2),
];

/// Reconstruct one scanline into `cur` (`prev` is the row above, same length).
fn unfilter(filter: u8, line: &[u8], prev: &[u8], cur: &mut [u8], bpp: usize) -> Result<(), Fail> {
    cur.copy_from_slice(line);
    match filter {
        0 => {}
        1 => {
            for i in bpp..cur.len() {
                cur[i] = cur[i].wrapping_add(cur[i - bpp]);
            }
        }
        2 => {
            for (x, b) in cur.iter_mut().zip(prev) {
                *x = x.wrapping_add(*b);
            }
        }
        3 => {
            for i in 0..cur.len() {
                let a = if i >= bpp { cur[i - bpp] } else { 0 };
                cur[i] = cur[i].wrapping_add(((u16::from(a) + u16::from(prev[i])) / 2) as u8);
            }
        }
        4 => {
            for i in 0..cur.len() {
                let (a, c) = if i >= bpp {
                    (cur[i - bpp], prev[i - bpp])
                } else {
                    (0, 0)
                };
                cur[i] = cur[i].wrapping_add(paeth(a, prev[i], c));
            }
        }
        _ => return Err(unavailable()),
    }
    Ok(())
}

/// 8-bit non-interlaced RGBA, the usual provider tile: the unfiltered rows are
/// already the RGBA output, so there is no per-sample widening or conversion.
fn rgba8(idat: &[u8], [width, height]: [usize; 2]) -> Result<Vec<u8>, Fail> {
    let row = width * 4;
    let raw = inflate_rows(idat, height * (row + 1)).ok_or_else(unavailable)?;
    let mut out = vec![0u8; height * row];
    let top = vec![0u8; row];
    for (y, line) in raw.chunks_exact(row + 1).enumerate() {
        let (done, rest) = out.split_at_mut(y * row);
        let prev = if y == 0 {
            &top[..]
        } else {
            &done[(y - 1) * row..]
        };
        unfilter(line[0], &line[1..], prev, &mut rest[..row], 4)?;
    }
    Ok(out)
}

/// Inflate and unfilter every scanline into raw samples (`u16`, one per
/// channel, row-major over the full image), deinterlacing Adam7 if needed.
fn samples(
    idat: &[u8],
    depth: usize,
    channels: usize,
    interlaced: bool,
    [width, height]: [usize; 2],
) -> Result<Vec<u16>, Fail> {
    let passes = if interlaced {
        ADAM7.as_slice()
    } else {
        &[(0, 0, 1, 1)]
    };
    let dims = |(x0, y0, dx, dy): (usize, usize, usize, usize)| {
        (
            width.saturating_sub(x0).div_ceil(dx),
            height.saturating_sub(y0).div_ceil(dy),
        )
    };
    let row_bytes = |w: usize| (w * channels * depth).div_ceil(8);
    let total: usize = passes
        .iter()
        .map(|&p| {
            let (w, h) = dims(p);
            if w == 0 {
                0
            } else {
                h * (row_bytes(w) + 1)
            }
        })
        .sum();
    let raw = inflate_rows(idat, total).ok_or_else(unavailable)?;
    let bpp = (channels * depth).div_ceil(8);
    let mut out = vec![0u16; width * height * channels];
    let mut offset = 0;
    for &pass in passes {
        let (w, h) = dims(pass);
        if w == 0 || h == 0 {
            continue;
        }
        let row = row_bytes(w);
        let (mut prev, mut cur) = (vec![0u8; row], vec![0u8; row]);
        for y in 0..h {
            let line = &raw[offset..offset + row + 1];
            offset += row + 1;
            unfilter(line[0], &line[1..], &prev, &mut cur, bpp)?;
            let (x0, y0, dx, dy) = pass;
            for px in 0..w {
                let target = ((y0 + y * dy) * width + x0 + px * dx) * channels;
                for ch in 0..channels {
                    let n = px * channels + ch;
                    out[target + ch] = match depth {
                        16 => u16::from_be_bytes([cur[n * 2], cur[n * 2 + 1]]),
                        8 => u16::from(cur[n]),
                        _ => {
                            let bit = n * depth;
                            u16::from((cur[bit / 8] >> (8 - depth - bit % 8)) & ((1 << depth) - 1))
                        }
                    };
                }
            }
            std::mem::swap(&mut prev, &mut cur);
        }
    }
    Ok(out)
}

/// Decode a 256x256 PNG whose chunks already passed `check_chunks` to RGBA
/// with Pillow `convert("RGBA")` semantics (verified pixel-exact against a
/// Pillow 13 oracle for every legal depth/colour type, Adam7 and tRNS).
/// Shortest gray (2) or RGB (6) tRNS Pillow accepts ("Truncated tRNS chunk").
fn trns_min(color: u8) -> usize {
    if color == 0 {
        2
    } else {
        6
    }
}

fn decode(chunks: &[Chunk]) -> Result<Vec<u8>, Fail> {
    let ihdr = chunks[0].data;
    let dimensions = [
        u32::from_be_bytes(ihdr[..4].try_into().map_err(|_| unavailable())?) as usize,
        u32::from_be_bytes(ihdr[4..8].try_into().map_err(|_| unavailable())?) as usize,
    ];
    let (depth, color) = (ihdr[8], ihdr[9]);
    // Pillow 13 (probed, UNVERIFIED in Rust): IHDR[10] (compression) is never
    // read, IHDR[11] != 0 raises "unknown filter category" (an OSError, so the
    // reference answers 502) and any nonzero IHDR[12] selects Adam7.
    if ihdr[11] != 0 {
        return Err(unavailable());
    }
    let interlaced = ihdr[12] != 0;
    let channels = match (color, depth) {
        (0, 1 | 2 | 4 | 8 | 16) | (3, 1 | 2 | 4 | 8) => 1,
        (2, 8 | 16) => 3,
        (4, 8 | 16) => 2,
        (6, 8 | 16) => 4,
        _ => return Err(unavailable()), // not a legal PNG combination
    };
    // Pillow reads the first contiguous IDAT run for pixels; every other chunk
    // is parsed by a metadata handler. Before the run PLTE selects the palette;
    // after it (load_end) PLTE has no effect on the already-opened image, while
    // tRNS and the length-checked ancillary chunks keep their handlers and
    // still write the shared `info` that `convert("RGBA")` reads. IDAT chunks
    // after the run are skipped. A first run too short for the image is
    // "image file is truncated" (inflate_rows fails below).
    let mut palette: Option<&[u8]> = None;
    let mut trns: Option<&[u8]> = None;
    let mut idat = Vec::new();
    let mut phase = 0; // 0 = before IDAT, 1 = IDAT run, 2 = after the run
    for chunk in &chunks[1..] {
        match chunk.kind {
            b"IDAT" => {
                if phase < 2 {
                    phase = 1;
                    idat.extend_from_slice(chunk.data);
                }
                continue;
            }
            b"IEND" => continue,
            _ if phase == 1 => phase = 2,
            _ => {}
        }
        match chunk.kind {
            // Last PLTE wins before IDAT, independently of tRNS order.
            b"PLTE" => {
                if phase == 0 {
                    palette = Some(chunk.data);
                }
            }
            // Every gray/RGB tRNS is length-checked, even when a later one
            // replaces it.
            b"tRNS" => {
                if matches!(color, 0 | 2) && chunk.data.len() < trns_min(color) {
                    return Err(unavailable());
                }
                trns = Some(chunk.data);
            }
            // Pillow raises ValueError (502) when shorter than 1/4/32/9 bytes;
            // longer data is ignored.
            b"sRGB" if !chunk.data.is_empty() => {}
            b"gAMA" if chunk.data.len() >= 4 => {}
            b"cHRM" if chunk.data.len() >= 32 => {}
            b"pHYs" if chunk.data.len() >= 9 => {}
            // check_chunks admits no other kind.
            _ => return Err(unavailable()),
        }
    }
    // tRNS keys keep the low byte of each 16-bit sample: Pillow's rgbT2rgba
    // masks the key before comparing it with the converted 8-bit pixel.
    let mut alpha_table: Vec<u8> = Vec::new();
    let mut palette_rgb: &[u8] = &[];
    let mut key: Option<[u8; 3]> = None;
    match color {
        3 => {
            // Pillow: a missing, empty or partial PLTE leaves the remaining
            // entries black (probed); only whole three-byte entries count.
            palette_rgb = palette.unwrap_or_default();
            alpha_table = vec![255u8; 256];
            for (a, t) in alpha_table.iter_mut().zip(trns.unwrap_or_default()) {
                *a = *t;
            }
        }
        0 | 2 => {
            if let Some(t) = trns {
                // Pillow reads the first two (gray) or six (RGB) bytes and
                // rejects a shorter chunk as "Truncated tRNS chunk" (502).
                if t.len() < trns_min(color) {
                    return Err(unavailable());
                }
                key = Some(match color {
                    // Mode "1": any nonzero 16-bit value keys white (probed).
                    0 if depth == 1 => [if t[..2] != [0, 0] { 255 } else { 0 }; 3],
                    0 => [t[1]; 3],
                    _ => [t[1], t[3], t[5]],
                });
            }
        }
        // Pillow ignores tRNS for gray+alpha and RGBA (probed).
        _ => {}
    }
    if (color, depth, interlaced) == (6, 8, false) {
        return rgba8(&idat, dimensions);
    }
    let depth = usize::from(depth);
    let raw = samples(&idat, depth, channels, interlaced, dimensions)?;
    // The 8-bit value Pillow's mode and RGBA conversion produce for a sample.
    let eight = |s: u16| -> u8 {
        match (color, depth) {
            (0, 1) => {
                if s == 1 {
                    255
                } else {
                    0
                }
            }
            (0, 2) => (s * 85) as u8,
            (0, 4) => (s * 17) as u8,
            (0, 16) => s.min(255) as u8, // mode I;16: conversion clips
            (_, 16) => (s >> 8) as u8,   // 16-bit colour: high byte
            _ => s as u8,
        }
    };
    let mut out = Vec::with_capacity(raw.len() / channels * 4);
    for px in raw.chunks_exact(channels) {
        let rgba = match color {
            0 | 2 => {
                let rgb = if color == 0 {
                    [eight(px[0]); 3]
                } else {
                    [eight(px[0]), eight(px[1]), eight(px[2])]
                };
                [
                    rgb[0],
                    rgb[1],
                    rgb[2],
                    if key == Some(rgb) { 0 } else { 255 },
                ]
            }
            4 => {
                let g = eight(px[0]);
                [g, g, g, eight(px[1])]
            }
            6 => [eight(px[0]), eight(px[1]), eight(px[2]), eight(px[3])],
            _ => {
                // Pillow 13: an index beyond a short palette is black.
                let index = usize::from(px[0]);
                let entry = palette_rgb
                    .get(index * 3..index * 3 + 3)
                    .unwrap_or(&[0, 0, 0]);
                [entry[0], entry[1], entry[2], alpha_table[index]]
            }
        };
        out.extend(rgba);
    }
    Ok(out)
}

/// Metadata-free RGBA8 PNG (filter 0, zlib level 6).
pub(super) fn encode_rgba(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let row = width as usize * 4;
    let mut scanlines = Vec::with_capacity((row + 1) * height as usize);
    for line in rgba.chunks_exact(row) {
        scanlines.push(0);
        scanlines.extend_from_slice(line);
    }
    let mut ihdr = [0u8; 13];
    ihdr[..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8;
    ihdr[9] = 6;
    let idat = zlib(&scanlines);
    // Signature, IHDR, IDAT and IEND framing take 57 bytes.
    let mut out = Vec::with_capacity(57 + idat.len());
    out.extend_from_slice(SIGNATURE);
    push_png_chunk(&mut out, b"IHDR", &ihdr);
    push_png_chunk(&mut out, b"IDAT", &idat);
    push_png_chunk(&mut out, b"IEND", &[]);
    out
}

pub(super) fn image_fields(width: u32, height: u32, rgba: &[u8]) -> Map<String, Value> {
    let png = encode_rgba(width, height, rgba);
    let mut map = Map::new();
    // `Value::String` moves the text; `json!` would copy it.
    map.insert(
        "image_png_base64".into(),
        Value::String(base64::engine::general_purpose::STANDARD.encode(png)),
    );
    map.insert("width".into(), json!(width));
    map.insert("height".into(), json!(height));
    map
}

pub(super) fn verified_png(raw: &[u8]) -> Result<Map<String, Value>, Fail> {
    if raw.len() > MAP_MAX {
        return Err(unavailable());
    }
    let chunks = check_chunks(raw).ok_or_else(unavailable)?;
    let rgba = decode(&chunks)?;
    Ok(image_fields(MAP_SIZE, MAP_SIZE, &rgba))
}

/// Decode the bounded PNG emitted by the native replay for the Pillow witness.
#[cfg(test)]
pub(super) fn replay_image(raw: &[u8]) -> Option<(&'static str, u32, u32, Vec<u8>)> {
    const REPLAY_MAX_SIDE: u32 = 512;
    let width = u32::from_be_bytes(raw.get(16..20)?.try_into().ok()?);
    let height = u32::from_be_bytes(raw.get(20..24)?.try_into().ok()?);
    if raw.len() > MAP_MAX
        || !(1..=REPLAY_MAX_SIDE).contains(&width)
        || !(1..=REPLAY_MAX_SIDE).contains(&height)
    {
        return None;
    }
    let chunks = check_chunks_of_size(raw, [width, height])?;
    let ihdr = chunks[0].data;
    let mode = match (ihdr[9], ihdr[8]) {
        (0, 1) => "1",
        (0, 2 | 4 | 8) => "L",
        (0, 16) => "I;16",
        (2, 8 | 16) => "RGB",
        (3, 1 | 2 | 4 | 8) => "P",
        (4, 8) => "LA",
        (4, 16) | (6, 8 | 16) => "RGBA",
        _ => return None,
    };
    Some((mode, width, height, decode(&chunks).ok()?))
}

#[cfg(test)]
pub(super) fn png_bytes(
    depth: u8,
    color: u8,
    extra: &[(&[u8; 4], Vec<u8>)],
    rows: &[u8],
) -> Vec<u8> {
    let ihdr = [0, 0, 1, 0, 0, 0, 1, 0, depth, color, 0, 0, 0];
    let mut out = SIGNATURE.to_vec();
    push_png_chunk(&mut out, b"IHDR", &ihdr);
    for (kind, data) in extra {
        push_png_chunk(&mut out, kind, data);
    }
    push_png_chunk(&mut out, b"IDAT", &zlib(rows));
    push_png_chunk(&mut out, b"IEND", &[]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(bytes_per_row: usize, filter: u8, f: impl Fn(usize, usize) -> u8) -> Vec<u8> {
        let mut out = Vec::new();
        for y in 0..256 {
            out.push(filter);
            out.extend((0..bytes_per_row).map(|x| f(x, y)));
        }
        out
    }

    fn decoded(png: &[u8]) -> Result<Vec<u8>, Fail> {
        decode(&check_chunks(png).ok_or_else(unavailable)?)
    }

    /// Pixel-exact comparison with Pillow `convert("RGBA")` over generated
    /// variants (depths, colour types, Adam7, all filters, tRNS, short
    /// palettes). `OVG_PNG_ORACLE` points at the oracle JSON.
    #[test]
    #[ignore = "requires the Pillow oracle JSON"]
    fn pillow_png_oracle() {
        use base64::engine::general_purpose::STANDARD;
        let path = std::env::var("OVG_PNG_ORACLE").expect("OVG_PNG_ORACLE");
        let cases: Vec<Value> =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        assert!(!cases.is_empty(), "PNG oracle requires reference fixtures");
        let (mut same, mut wrong) = (0, Vec::new());
        for case in &cases {
            let name = case["name"].as_str().unwrap();
            let png = STANDARD.decode(case["png"].as_str().unwrap()).unwrap();
            let expected_rgba = case["rgba"].as_str();
            assert_ne!(
                expected_rgba.is_some(),
                case["error"].as_str().is_some(),
                "{name} must provide one reference outcome"
            );
            match (decoded(&png), expected_rgba) {
                (Ok(rgba), Some(expected)) => {
                    let expected = STANDARD.decode(expected).unwrap();
                    match rgba.iter().zip(&expected).position(|(a, b)| a != b) {
                        None if rgba.len() == expected.len() => same += 1,
                        at => wrong.push(format!(
                            "{name} byte {at:?} native {:?} pillow {:?}",
                            at.map(|i| &rgba[i / 4 * 4..i / 4 * 4 + 4]),
                            at.map(|i| &expected[i / 4 * 4..i / 4 * 4 + 4])
                        )),
                    }
                }
                (Err(_), None) => same += 1,
                (result, _) => wrong.push(format!("{name}: native ok={}", result.is_ok())),
            }
        }
        println!("same {same}");
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn decodes_supported_color_types_with_pillow_alpha_rules() {
        let rgb = decoded(&png_bytes(8, 2, &[], &rows(768, 0, |x, y| (x + y) as u8))).unwrap();
        assert_eq!(&rgb[..8], &[0, 1, 2, 255, 3, 4, 5, 255]);
        // tRNS key uses only each sample's low byte, like Pillow.
        let keyed = png_bytes(
            8,
            2,
            &[(b"tRNS", vec![1, 0, 0, 1, 0, 2])],
            &rows(768, 0, |x, _| x as u8),
        );
        assert_eq!(&decoded(&keyed).unwrap()[..8], &[0, 1, 2, 0, 3, 4, 5, 255]);
        let gray = png_bytes(
            8,
            0,
            &[(b"tRNS", vec![0, 7])],
            &rows(256, 0, |x, _| x as u8),
        );
        assert_eq!(
            &decoded(&gray).unwrap()[28..36],
            &[7, 7, 7, 0, 8, 8, 8, 255]
        );
        let la = decoded(&png_bytes(8, 4, &[], &rows(512, 0, |x, _| x as u8))).unwrap();
        assert_eq!(&la[..4], &[0, 0, 0, 1]);
        let pal = png_bytes(
            2,
            3,
            &[
                (b"PLTE", vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]),
                (b"tRNS", vec![9]),
            ],
            &rows(64, 0, |_, _| 0b0001_1011),
        );
        assert_eq!(
            &decoded(&pal).unwrap()[..16],
            &[1, 2, 3, 9, 4, 5, 6, 255, 7, 8, 9, 255, 10, 11, 12, 255]
        );
        // All five filters reconstruct identical RGBA rows.
        let base = decoded(&png_bytes(8, 6, &[], &rows(1024, 0, |_, _| 0))).unwrap();
        for filter in 1..=4 {
            assert_eq!(
                decoded(&png_bytes(8, 6, &[], &rows(1024, filter, |_, _| 0))).unwrap(),
                base
            );
        }
        let encoded = encode_rgba(256, 256, &rgb);
        assert_eq!(decoded(&encoded).unwrap(), rgb);
    }

    #[test]
    fn rejects_or_defers_unverified_png() {
        let good = png_bytes(8, 6, &[], &rows(1024, 0, |_, _| 1));
        assert!(verified_png(&good).is_ok());
        let mut crc = good.clone();
        let n = crc.len();
        crc[n - 20] ^= 1;
        let mut trailing = good.clone();
        trailing.push(0);
        let mut dims = good.clone();
        dims[19] = 1;
        let text = png_bytes(
            8,
            6,
            &[(b"tEXt", b"a\0b".to_vec())],
            &rows(1024, 0, |_, _| 1),
        );
        let big_plte = png_bytes(8, 3, &[(b"PLTE", vec![0; 771])], &rows(256, 0, |_, _| 0));
        let short = png_bytes(8, 6, &[], &rows(1024, 0, |_, _| 1)[..1000]);
        let bad_filter = png_bytes(8, 6, &[], &rows(1024, 5, |_, _| 1));
        for bad in [
            &b"GIF89a"[..],
            &crc,
            &trailing,
            &dims,
            &text,
            &big_plte,
            &short,
            &bad_filter,
        ] {
            assert!(matches!(verified_png(bad), Err(Fail::Domain(..))));
        }
        assert!(verified_png(&vec![0; MAP_MAX + 1]).is_err());
        let sixteen = png_bytes(16, 6, &[], &rows(2048, 0, |_, _| 1));
        let mut interlaced = png_bytes(8, 6, &[], &rows(1024, 0, |_, _| 1));
        interlaced[28] = 1;
        let fix = crc32fast::hash(&interlaced[12..29]).to_be_bytes();
        interlaced[29..33].copy_from_slice(&fix);
        let no_plte = png_bytes(8, 3, &[], &rows(256, 0, |_, _| 0));
        let out_of_palette = png_bytes(8, 3, &[(b"PLTE", vec![0; 3])], &rows(256, 0, |_, _| 1));
        // Now native (Pillow-oracle verified): 16-bit colour and short palettes.
        assert!(verified_png(&sixteen).is_ok());
        assert_eq!(&decoded(&out_of_palette).unwrap()[..4], &[0, 0, 0, 255]);
        // An Adam7 flag over a non-interlaced stream has too few bytes: 502.
        assert!(matches!(verified_png(&interlaced), Err(Fail::Domain(..))));
        // UNVERIFIED (not run); expectations come from Pillow 13 probes. A
        // palette image without PLTE is all black; any compression byte is
        // ignored; a filter byte is an error; any nonzero interlace byte is Adam7.
        assert_eq!(&decoded(&no_plte).unwrap()[..4], &[0, 0, 0, 255]);
        let with_ihdr_byte = |index: usize, value: u8| {
            let mut png = good.clone();
            png[16 + index] = value;
            let fix = crc32fast::hash(&png[12..29]).to_be_bytes();
            png[29..33].copy_from_slice(&fix);
            png
        };
        assert_eq!(
            decoded(&with_ihdr_byte(10, 7)).unwrap(),
            decoded(&good).unwrap()
        );
        assert!(matches!(
            verified_png(&with_ihdr_byte(11, 1)),
            Err(Fail::Domain(..))
        ));
        assert!(matches!(
            verified_png(&with_ihdr_byte(12, 2)),
            Err(Fail::Domain(..))
        ));
    }

    /// UNVERIFIED (not run); expectations come from Pillow 13 probes.
    #[test]
    fn pillow_ancillary_chunk_rules() {
        let body = rows(256, 0, |x, _| x as u8);
        // Truncated gAMA/cHRM/sRGB/pHYs are errors; full-length ones are ignored.
        for (kind, short, long) in [
            (b"gAMA", 3, 4),
            (b"cHRM", 31, 32),
            (b"sRGB", 0, 1),
            (b"pHYs", 8, 9),
        ] {
            let png = |n: usize| png_bytes(8, 0, &[(kind, vec![0; n])], &body);
            assert!(matches!(verified_png(&png(short)), Err(Fail::Domain(..))));
            assert!(verified_png(&png(long)).is_ok());
        }
        // Gray/RGB tRNS: first two/six bytes, shorter is an error.
        let gray = |t: Vec<u8>| png_bytes(8, 0, &[(b"tRNS", t)], &body);
        assert!(matches!(
            verified_png(&gray(vec![0])),
            Err(Fail::Domain(..))
        ));
        assert_eq!(
            &decoded(&gray(vec![0, 7, 9, 9])).unwrap()[28..36],
            &[7, 7, 7, 0, 8, 8, 8, 255]
        );
        let rgb_rows = rows(768, 0, |x, _| x as u8);
        assert!(matches!(
            verified_png(&png_bytes(8, 2, &[(b"tRNS", vec![0; 5])], &rgb_rows)),
            Err(Fail::Domain(..))
        ));
        // Gray+alpha and RGBA ignore tRNS.
        let la_rows = rows(512, 0, |x, _| x as u8);
        assert_eq!(
            decoded(&png_bytes(8, 4, &[(b"tRNS", vec![0, 5])], &la_rows)).unwrap(),
            decoded(&png_bytes(8, 4, &[], &la_rows)).unwrap()
        );
        // 1-bit gray: any nonzero key keys white (0x0002 and 0x0100 too).
        let bits = rows(32, 0, |x, _| (x * 7) as u8);
        for key in [[0, 1], [0, 2], [1, 0]] {
            let out = decoded(&png_bytes(1, 0, &[(b"tRNS", key.to_vec())], &bits)).unwrap();
            assert!(out.chunks_exact(4).all(|p| (p[3] == 0) == (p[0] == 255)));
        }
        // Partial palettes: whole entries only, the rest black.
        let pal = png_bytes(8, 3, &[(b"PLTE", vec![10, 11, 12, 13])], &body);
        let out = decoded(&pal).unwrap();
        assert_eq!(&out[..4], &[10, 11, 12, 255]);
        assert_eq!(&out[4..8], &[0, 0, 0, 255]);
    }

    /// UNVERIFIED (not run). Expected values follow Pillow's `load_end`: pixels come
    /// from the first contiguous IDAT run; tRNS afterwards still updates `info`,
    /// PLTE afterwards does not reach the opened image, later IDATs are skipped
    /// and a first run too short for the image is "image file is truncated".
    #[test]
    fn chunks_after_the_first_idat_run_follow_pillow_load_end() {
        let ihdr = [0, 0, 1, 0, 0, 0, 1, 0, 8, 3, 0, 0, 0];
        let body = rows(256, 0, |_, _| 1);
        let build = |before: &[(&[u8; 4], &[u8])], after: &[(&[u8; 4], &[u8])]| {
            let mut out = SIGNATURE.to_vec();
            push_png_chunk(&mut out, b"IHDR", &ihdr);
            for (kind, data) in before {
                push_png_chunk(&mut out, *kind, data);
            }
            push_png_chunk(&mut out, b"IDAT", &zlib(&body));
            for (kind, data) in after {
                push_png_chunk(&mut out, *kind, data);
            }
            push_png_chunk(&mut out, b"IEND", &[]);
            out
        };
        let pixel = |png: &[u8]| decoded(png).unwrap()[4..8].to_vec();
        // PLTE before the run, tRNS after it: both apply.
        let png = build(
            &[(b"PLTE", &[0, 0, 0, 10, 20, 30])],
            &[(b"tRNS", &[255, 7])],
        );
        assert_eq!(pixel(&png), [10, 20, 30, 7]);
        // PLTE only after the run: the opened image has no palette entries.
        let png = build(&[], &[(b"PLTE", &[0, 0, 0, 1, 2, 3])]);
        assert_eq!(pixel(&png), [0, 0, 0, 255]);
        // Later IDAT runs are skipped; short ancillary data after the run is rejected.
        let png = build(&[], &[(b"gAMA", &[0; 4]), (b"IDAT", b"junk")]);
        assert_eq!(pixel(&png), [0, 0, 0, 255]);
        assert!(matches!(
            verified_png(&build(&[], &[(b"gAMA", &[0; 3])])),
            Err(Fail::Domain(..))
        ));
        // A run cut short by another chunk is truncated even if a second run follows.
        let z = zlib(&body);
        let (head, tail) = z.split_at(z.len() / 2);
        let mut split = SIGNATURE.to_vec();
        push_png_chunk(&mut split, b"IHDR", &ihdr);
        push_png_chunk(&mut split, b"IDAT", head);
        push_png_chunk(&mut split, b"gAMA", &[0; 4]);
        push_png_chunk(&mut split, b"IDAT", tail);
        push_png_chunk(&mut split, b"IEND", &[]);
        assert!(matches!(verified_png(&split), Err(Fail::Domain(..))));
    }
}
