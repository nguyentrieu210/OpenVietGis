//! `_verified_png`: strict chunk policy, decode of the verified Pillow-equivalent
//! PNG subset and metadata-free RGBA re-encode. Other legal variants (16-bit,
//! sub-byte gray, interlace, non-canonical chunk order) return `Unsupported`.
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
            if kind != b"IHDR" || length != 13 || data[..8] != [0, 0, 1, 0, 0, 0, 1, 0] {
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

/// Decode a 256x256 PNG whose chunks already passed `check_chunks` to RGBA
/// with Pillow `convert("RGBA")` semantics.
fn decode(chunks: &[Chunk]) -> Result<Vec<u8>, Fail> {
    let ihdr = chunks[0].data;
    let (depth, color) = (ihdr[8], ihdr[9]);
    if ihdr[10] != 0 || ihdr[11] != 0 || ihdr[12] != 0 {
        return Err(Fail::Unsupported);
    }
    let channels = match (color, depth) {
        (0 | 2 | 4 | 6, 8) => [1, 0, 3, 0, 2, 0, 4][usize::from(color)],
        (3, 1 | 2 | 4 | 8) => 1,
        _ => return Err(Fail::Unsupported),
    };
    // Canonical order only: IHDR, ancillary/PLTE/tRNS, contiguous IDAT, IEND.
    let mut palette: Option<&[u8]> = None;
    let mut trns: Option<&[u8]> = None;
    let mut idat = Vec::new();
    let mut phase = 0; // 0 = before IDAT, 1 = IDAT run, 2 = IEND
    for chunk in &chunks[1..] {
        match (phase, chunk.kind) {
            (0 | 1, b"IDAT") => {
                phase = 1;
                idat.extend_from_slice(chunk.data);
            }
            (1, b"IEND") => phase = 2,
            (0, b"PLTE") if palette.is_none() && trns.is_none() => palette = Some(chunk.data),
            (0, b"tRNS") if trns.is_none() => trns = Some(chunk.data),
            (0, b"sRGB" | b"gAMA" | b"cHRM" | b"pHYs") => {}
            _ => return Err(Fail::Unsupported),
        }
    }
    let alpha_table: Option<Vec<u8>>;
    let mut key: Option<[u8; 3]> = None;
    match color {
        3 => {
            let pal = palette.ok_or(Fail::Unsupported)?;
            if pal.is_empty() || pal.len() % 3 != 0 {
                return Err(Fail::Unsupported);
            }
            let mut alpha = vec![255u8; pal.len() / 3];
            for (a, t) in alpha.iter_mut().zip(trns.unwrap_or_default()) {
                *a = *t;
            }
            alpha_table = Some(alpha);
        }
        // Pillow masks each 16-bit key sample to its low byte (rgbT2rgba).
        0 | 2 => {
            alpha_table = None;
            if let Some(t) = trns {
                key = Some(match (color, t.len()) {
                    (0, 2) => [t[1]; 3],
                    (2, 6) => [t[1], t[3], t[5]],
                    _ => return Err(Fail::Unsupported),
                });
            }
        }
        _ => {
            alpha_table = None;
            if trns.is_some() {
                return Err(Fail::Unsupported);
            }
        }
    }
    let size = MAP_SIZE as usize;
    let row = (size * channels * usize::from(depth)).div_ceil(8);
    let bpp = (channels * usize::from(depth)).div_ceil(8);
    let raw = inflate_rows(&idat, size * (row + 1)).ok_or_else(unavailable)?;
    let mut prev = vec![0u8; row];
    let mut cur = vec![0u8; row];
    let mut out = Vec::with_capacity(size * size * 4);
    for line in raw.chunks_exact(row + 1) {
        let filter = line[0];
        for i in 0..row {
            let x = line[1 + i];
            let a = if i >= bpp { cur[i - bpp] } else { 0 };
            let (b, c) = (prev[i], if i >= bpp { prev[i - bpp] } else { 0 });
            cur[i] = match filter {
                0 => x,
                1 => x.wrapping_add(a),
                2 => x.wrapping_add(b),
                3 => x.wrapping_add(((u16::from(a) + u16::from(b)) / 2) as u8),
                4 => x.wrapping_add(paeth(a, b, c)),
                _ => return Err(unavailable()),
            };
        }
        let keyed = |rgb: [u8; 3]| {
            [
                rgb[0],
                rgb[1],
                rgb[2],
                if key == Some(rgb) { 0 } else { 255 },
            ]
        };
        for px in 0..size {
            let rgba = match color {
                0 => keyed([cur[px]; 3]),
                2 => keyed([cur[px * 3], cur[px * 3 + 1], cur[px * 3 + 2]]),
                4 => [cur[px * 2], cur[px * 2], cur[px * 2], cur[px * 2 + 1]],
                6 => [
                    cur[px * 4],
                    cur[px * 4 + 1],
                    cur[px * 4 + 2],
                    cur[px * 4 + 3],
                ],
                _ => {
                    let bit = px * usize::from(depth);
                    let shift = 8 - usize::from(depth) - bit % 8;
                    let mask = ((1u16 << depth) - 1) as u8;
                    let index = usize::from((cur[bit / 8] >> shift) & mask);
                    let pal = palette.unwrap_or_default();
                    // Pillow pads short palettes with an unverified default: not native.
                    let entry = pal.get(index * 3..index * 3 + 3).ok_or(Fail::Unsupported)?;
                    let alpha = alpha_table.as_deref().unwrap_or_default()[index];
                    [entry[0], entry[1], entry[2], alpha]
                }
            };
            out.extend(rgba);
        }
        std::mem::swap(&mut prev, &mut cur);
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
    let mut out = SIGNATURE.to_vec();
    push_png_chunk(&mut out, b"IHDR", &ihdr);
    push_png_chunk(&mut out, b"IDAT", &zlib(&scanlines));
    push_png_chunk(&mut out, b"IEND", &[]);
    out
}

pub(super) fn image_fields(width: u32, height: u32, rgba: &[u8]) -> Map<String, Value> {
    let png = encode_rgba(width, height, rgba);
    let mut map = Map::new();
    map.insert(
        "image_png_base64".into(),
        json!(base64::engine::general_purpose::STANDARD.encode(png)),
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
        for deferred in [&sixteen, &interlaced, &no_plte, &out_of_palette] {
            assert!(matches!(verified_png(deferred), Err(Fail::Unsupported)));
        }
    }
}
