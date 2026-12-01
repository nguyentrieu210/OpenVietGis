//! Host qualification example only: run on a private COPY of a sparse fixture.
//! No installer, application capability or survey accuracy claim is implied.
use ovg_processing::photogrammetry::{
    colmap,
    local_worker::{ApprovedPack, Limits},
    windows_worker, Device,
};
use std::{
    error::Error,
    path::PathBuf,
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let root = PathBuf::from(args.next().ok_or(
        "usage: <private-sparse-copy> <colmap.exe> <approved-exe-sha> <approved-manifest-sha> <image-count> <input-bytes> <model-index> <approved-sparse-sha|inspect>",
    )?);
    let binary = PathBuf::from(args.next().ok_or("missing binary")?);
    let mut next = || {
        args.next()
            .and_then(|s| s.into_string().ok())
            .ok_or("missing argument")
    };
    let binary_sha = next()?;
    let manifest = next()?;
    let count: u32 = next()?.parse()?;
    let input_bytes: u64 = next()?.parse()?;
    let index: u32 = next()?.parse()?;
    let sparse_sha = next()?;
    if args.next().is_some()
        || !(2..=4096).contains(&count)
        || input_bytes == 0
        || input_bytes > 8 << 30
    {
        return Err("invalid qualification arguments".into());
    }
    let limits = Limits {
        timeout: Duration::from_secs(600),
        address_space_bytes: 4 << 30,
        max_file_bytes: 2 << 30,
        input_bytes,
    };
    let cancel = AtomicBool::new(false);
    if sparse_sha == "inspect" {
        let digest =
            windows_worker::sparse_model_fingerprint(&root, index, limits.max_file_bytes, || false)
                .map_err(|e| format!("{e:?}"))?;
        println!("sparse_sha256={digest}");
        return Ok(());
    }
    let config = colmap::Config {
        image_count: count,
        max_image_side: 1200,
        threads: 2,
        device: Device::Cpu,
        gpu_index: None,
        pairing: colmap::Pairing::Sequential { overlap: 5 },
    };
    let start = Instant::now();
    let result = windows_worker::prepare_ortho_candidate(
        &root,
        &ApprovedPack {
            binary,
            sha256: binary_sha,
        },
        &config,
        limits,
        &manifest,
        index,
        &sparse_sha,
        16,
        &cancel,
    )
    .map_err(|e| format!("Windows preparation failed: {e:?}"))?;
    println!("result=prepared_candidate");
    println!("registered={}/{}", result.registered, count);
    println!("input_sha256={}", result.input_sha256);
    println!("sparse_sha256={}", result.sparse_sha256);
    println!("prepared_model_sha256={}", result.model_sha256);
    println!("elapsed_ms={}", start.elapsed().as_millis());
    Ok(())
}
