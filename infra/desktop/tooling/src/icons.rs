use png::{BitDepth, ColorType, Compression, Encoder};
use std::{fs, io::Write, path::Path};

const SIZE: usize = 128;
const CANVAS: f64 = 512.0;
const MARK: [(f64, f64); 9] = [
    (88.0, 142.0),
    (200.0, 102.0),
    (312.0, 142.0),
    (424.0, 102.0),
    (424.0, 370.0),
    (312.0, 410.0),
    (200.0, 370.0),
    (88.0, 410.0),
    (88.0, 142.0),
];

fn distance_to_segment(point: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length_squared = dx * dx + dy * dy;
    let t = (((point.0 - a.0) * dx + (point.1 - a.1) * dy) / length_squared).clamp(0.0, 1.0);
    (point.0 - a.0 - t * dx).hypot(point.1 - a.1 - t * dy)
}

fn rgba_icon() -> Vec<u8> {
    let mut pixels = Vec::with_capacity(SIZE * SIZE * 4);
    for row in 0..SIZE {
        for column in 0..SIZE {
            let point = (
                (column as f64 + 0.5) * CANVAS / SIZE as f64,
                (row as f64 + 0.5) * CANVAS / SIZE as f64,
            );
            let edge = ((point.0 - 256.0).abs() - 160.0)
                .max(0.0)
                .hypot(((point.1 - 256.0).abs() - 160.0).max(0.0));
            let in_background = edge <= 96.0;
            let mut color = if in_background {
                [22, 78, 99, 255]
            } else {
                [0, 0, 0, 0]
            };
            if in_background {
                let outline = MARK
                    .windows(2)
                    .any(|segment| distance_to_segment(point, segment[0], segment[1]) <= 9.0)
                    || distance_to_segment(point, (200.0, 102.0), (200.0, 370.0)) <= 7.0
                    || distance_to_segment(point, (312.0, 142.0), (312.0, 410.0)) <= 7.0;
                if outline {
                    color = [255, 255, 255, 255];
                }
                let radius = (point.0 - 256.0).hypot(point.1 - 256.0);
                if radius <= 48.0 {
                    color = [255, 255, 255, 255];
                }
                if radius <= 36.0 {
                    color = [34, 197, 94, 255];
                }
            }
            pixels.extend_from_slice(&color);
        }
    }
    pixels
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
            .write_image_data(&rgba_icon())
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
    fn retains_transparency_and_the_candidate_center_mark() {
        let decoder = png::Decoder::new(std::io::Cursor::new(png_bytes().unwrap()));
        let mut reader = decoder.read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        let frame = reader.next_frame(&mut pixels).unwrap();
        let pixel = |x: usize, y: usize| {
            let index = (y * SIZE + x) * 4;
            &pixels[index..index + 4]
        };
        assert_eq!(pixel(0, 0), [0, 0, 0, 0]);
        assert_eq!(pixel(SIZE / 2, SIZE / 2), [34, 197, 94, 255]);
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
