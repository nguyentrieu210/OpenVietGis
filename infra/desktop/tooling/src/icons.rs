use png::{BitDepth, ColorType, Compression, Encoder};
use std::{fs, io::Write, path::Path};

const SIZE: usize = 128;
// The Desktop icon preserves the approved opaque native product mark.
// Its web/PWA counterpart may be transparent. Both live in the canonical
// frontend public brand directory; generate deterministic development icons.
const BRAND: &[u8] = include_bytes!("../../../../apps/frontend/public/brand/ovg-desktop-icon-512.png");

fn rgba_icon() -> Result<Vec<u8>, String> {
    let decoder = png::Decoder::new(std::io::Cursor::new(BRAND));
    let mut reader = decoder.read_info().map_err(|error| error.to_string())?;
    let capacity = reader.output_buffer_size().ok_or("brand image too large")?;
    if capacity > 4 * 512 * 512 {
        return Err("brand image too large".into());
    }
    let mut source = vec![0; capacity];
    let frame = reader.next_frame(&mut source).map_err(|error| error.to_string())?;
    if frame.width != 512 || frame.height != 512 || frame.bit_depth != BitDepth::Eight {
        return Err("expected a 512 × 512, 8-bit brand PNG".into());
    }
    let channels = match frame.color_type {
        ColorType::Rgb => 3,
        ColorType::Rgba => 4,
        _ => return Err("expected RGB or RGBA brand PNG".into()),
    };
    let mut pixels = Vec::with_capacity(SIZE * SIZE * 4);
    let factor = 512 / SIZE;
    for row in 0..SIZE {
        for column in 0..SIZE {
            let mut sums = [0_u32; 4];
            for dy in 0..factor {
                for dx in 0..factor {
                    let i = ((row * factor + dy) * 512 + column * factor + dx) * channels;
                    for c in 0..3 {
                        sums[c] += u32::from(source[i + c]);
                    }
                    sums[3] += if channels == 4 { u32::from(source[i + 3]) } else { 255 };
                }
            }
            let n = (factor * factor) as u32;
            pixels.extend(sums.map(|sum| ((sum + n / 2) / n) as u8));
        }
    }
    Ok(pixels)
}

fn png_bytes() -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    {
        let mut encoder = Encoder::new(&mut bytes, SIZE as u32, SIZE as u32);
        encoder.set_color(ColorType::Rgba);
        encoder.set_depth(BitDepth::Eight);
        encoder.set_compression(Compression::High);
        let mut writer = encoder.write_header().map_err(|error| error.to_string())?;
        writer
            .write_image_data(&rgba_icon()?)
            .map_err(|error| error.to_string())?;
    }
    Ok(bytes)
}

fn ico_bytes(png: &[u8]) -> Result<Vec<u8>, String> {
    let size = u32::try_from(png.len()).map_err(|_| "icon PNG is too large")?;
    let mut ico = Vec::with_capacity(22 + png.len());
    for value in [0_u16, 1, 1] {
        ico.write_all(&value.to_le_bytes())
            .map_err(|error| error.to_string())?;
    }
    ico.write_all(&[SIZE as u8, SIZE as u8, 0, 0])
        .map_err(|error| error.to_string())?;
    for value in [1_u16, 32] {
        ico.write_all(&value.to_le_bytes())
            .map_err(|error| error.to_string())?;
    }
    ico.write_all(&size.to_le_bytes())
        .map_err(|error| error.to_string())?;
    ico.write_all(&22_u32.to_le_bytes())
        .map_err(|error| error.to_string())?;
    ico.extend_from_slice(png);
    Ok(ico)
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut file =
        fs::File::create(path).map_err(|error| format!("create {}: {error}", path.display()))?;
    file.write_all(bytes)
        .map_err(|error| format!("write {}: {error}", path.display()))
}

pub fn generate(repository_root: &Path) -> Result<(), String> {
    let png = png_bytes()?;
    let ico = ico_bytes(&png)?;
    let tauri_icons = repository_root.join("apps/desktop/src-tauri/icons");
    let spike_icons = repository_root.join("infra/desktop/wave0/tauri-spike/icons");
    fs::create_dir_all(&tauri_icons).map_err(|error| error.to_string())?;
    fs::create_dir_all(&spike_icons).map_err(|error| error.to_string())?;
    write_new(&tauri_icons.join("icon.png"), &png)?;
    write_new(&tauri_icons.join("icon.ico"), &ico)?;
    write_new(&spike_icons.join("icon.png"), &png)?;
    write_new(&spike_icons.join("icon.ico"), &ico)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{generate, ico_bytes, png_bytes, SIZE};

    #[test]
    fn generates_windows_icons_for_both_hosts() {
        let root = tempfile::tempdir().unwrap();
        generate(root.path()).unwrap();
        let desktop =
            std::fs::read(root.path().join("apps/desktop/src-tauri/icons/icon.ico")).unwrap();
        let spike = std::fs::read(
            root.path()
                .join("infra/desktop/wave0/tauri-spike/icons/icon.ico"),
        )
        .unwrap();
        assert_eq!(desktop, spike);
    }

    #[test]
    fn emits_a_valid_sized_rgba_png() {
        let png = png_bytes().unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(
            u32::from_be_bytes(png[16..20].try_into().unwrap()),
            SIZE as u32
        );
        assert_eq!(
            u32::from_be_bytes(png[20..24].try_into().unwrap()),
            SIZE as u32
        );
        assert_eq!(png[24], 8);
        assert_eq!(png[25], 6);
    }

    #[test]
    fn uses_the_canonical_product_mark() {
        let decoder = png::Decoder::new(std::io::Cursor::new(png_bytes().unwrap()));
        let mut reader = decoder.read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        let frame = reader.next_frame(&mut pixels).unwrap();
        assert_eq!(&pixels[..frame.buffer_size()], super::rgba_icon().unwrap().as_slice());
        assert!(pixels.chunks_exact(4).all(|pixel| pixel[3] == 255));
        assert_eq!(frame.width, SIZE as u32);
    }

    #[test]
    fn emits_a_windows_ico_with_embedded_png() {
        let png = png_bytes().unwrap();
        let ico = ico_bytes(&png).unwrap();
        assert_eq!(&ico[..6], &[0, 0, 1, 0, 1, 0]);
        assert_eq!(&ico[6..10], &[SIZE as u8, SIZE as u8, 0, 0]);
        assert_eq!(
            u32::from_le_bytes(ico[14..18].try_into().unwrap()) as usize,
            png.len()
        );
        assert_eq!(u32::from_le_bytes(ico[18..22].try_into().unwrap()), 22);
        assert_eq!(&ico[22..], png.as_slice());
    }
}
