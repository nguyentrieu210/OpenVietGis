use ovg_processing::photogrammetry::{
    colmap, images,
    ingest::{self, Policy},
    local_worker::{ApprovedPack, Limits},
    windows_worker, Device,
};
use sha2::{Digest, Sha256};
use std::{
    error::Error,
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};

fn sha256(path: &Path) -> Result<String, Box<dyn Error>> {
    let mut file = File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = [0; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hash.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hash.finalize()))
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let images_dir = PathBuf::from(
        args.next()
            .ok_or("usage: <images-dir> <colmap.exe> <fresh-stage-root>")?,
    );
    let binary = PathBuf::from(args.next().ok_or("missing colmap.exe")?);
    let root = PathBuf::from(args.next().ok_or("missing stage root")?);
    let max_images = args
        .next()
        .map(|v| v.to_string_lossy().parse::<u32>())
        .transpose()?
        .unwrap_or(20);
    let timeout_seconds = args
        .next()
        .map(|v| v.to_string_lossy().parse::<u64>())
        .transpose()?
        .unwrap_or(600);
    let memory_gib = args
        .next()
        .map(|v| v.to_string_lossy().parse::<u64>())
        .transpose()?
        .unwrap_or(2);
    let input_gib = args
        .next()
        .map(|v| v.to_string_lossy().parse::<u64>())
        .transpose()?
        .unwrap_or(2);
    if args.next().is_some()
        || root.exists()
        || !(1..=1000).contains(&max_images)
        || !(1..=43200).contains(&timeout_seconds)
        || !(1..=7).contains(&memory_gib)
        || !(1..=32).contains(&input_gib)
    {
        return Err("unexpected arguments or stage root already exists".into());
    }
    let mut source = fs::read_dir(images_dir)?
        .map(|entry| entry.map(|e| e.path()))
        .collect::<Result<Vec<_>, _>>()?;
    source.retain(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("jpg")));
    source.sort();
    source.truncate(max_images as usize);
    let input_bytes = input_gib * 1024 * 1024 * 1024;
    let staged = ingest::stage_jpeg(
        &root,
        &source,
        Policy {
            max_files: max_images as usize,
            max_file_bytes: 64 * 1024 * 1024,
            max_total_bytes: input_bytes,
            header: images::Limits {
                max_header_bytes: 1024 * 1024,
                max_side: 8192,
                max_pixels: 50_000_000,
            },
        },
    )
    .map_err(|e| format!("failed to stage fixture: {e:?}"))?;
    let manifest = sha256(&root.join("input-manifest.json"))?;
    let pack = ApprovedPack {
        sha256: sha256(&binary)?,
        binary,
    };
    let config = colmap::Config {
        image_count: staged.len() as u32,
        max_image_side: 1200,
        threads: 2,
        device: Device::Cpu,
        gpu_index: None,
        pairing: colmap::Pairing::Sequential { overlap: 5 },
    };
    let limits = Limits {
        timeout: Duration::from_secs(timeout_seconds),
        address_space_bytes: memory_gib * 1024 * 1024 * 1024,
        max_file_bytes: input_bytes,
        input_bytes,
    };
    println!("fixture_images={}", staged.len());
    println!("input_manifest_sha256={manifest}");
    println!("colmap_exe_sha256={}", pack.sha256);
    let started = std::time::Instant::now();
    windows_worker::sparse_candidate(&root, &pack, &config, limits, &manifest, 16, || false)
        .map_err(|e| format!("Windows sparse worker failed: {e:?}"))?;
    println!(
        "result=success elapsed_ms={}",
        started.elapsed().as_millis()
    );
    for model in fs::read_dir(root.join("sparse"))? {
        let model = model?;
        if model.file_type()?.is_dir() {
            for name in ["cameras.bin", "images.bin", "points3D.bin"] {
                let path = model.path().join(name);
                println!(
                    "output={} bytes={}",
                    path.display(),
                    fs::metadata(&path)?.len()
                );
            }
        }
    }
    println!("staging_root={}", root.display());
    Ok(())
}
