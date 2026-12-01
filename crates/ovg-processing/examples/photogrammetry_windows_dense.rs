//! Local qualification example for dense staging only; never starts CUDA.
use ovg_processing::photogrammetry::{
    local_worker::Limits,
    windows_dense::{self, SnapshotProof},
    windows_job::{DatasetIdentity, JobScope},
};
use std::{
    error::Error,
    path::PathBuf,
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};
use uuid::Uuid;

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let usage = "usage: <inspect|stage> <input> <runs> <job-uuid> <manifest-sha> <count> <input-bytes> [stage: fresh-worker model-sha snapshot-sha registered snapshot-bytes]";
    let mode = args.next().ok_or(usage)?;
    let input = PathBuf::from(args.next().ok_or(usage)?);
    let runs = PathBuf::from(args.next().ok_or(usage)?);
    let id = Uuid::parse_str(&args.next().ok_or(usage)?)?;
    let dataset = DatasetIdentity {
        manifest_sha256: args.next().ok_or(usage)?,
        count: args.next().ok_or(usage)?.parse()?,
        bytes: args.next().ok_or(usage)?.parse()?,
    };
    let scope = JobScope {
        input: &input,
        runs: &runs,
        id,
        dataset: &dataset,
    };
    let limits = Limits {
        timeout: Duration::from_secs(600),
        address_space_bytes: 4 << 30,
        max_file_bytes: 2 << 30,
        input_bytes: dataset.bytes,
    };
    let cancel = AtomicBool::new(false);
    let start = Instant::now();
    match mode.as_str() {
        "inspect" => {
            if args.next().is_some() {
                return Err(usage.into());
            }
            let proof = windows_dense::inspect_snapshot(&scope, limits, 2 << 30, &cancel)
                .map_err(|e| format!("{e:?}"))?;
            println!("model_sha256={}", proof.model_sha256);
            println!("snapshot_sha256={}", proof.snapshot_sha256);
            println!("registered={}", proof.images);
            println!("snapshot_bytes={}", proof.bytes);
        }
        "stage" => {
            let worker = PathBuf::from(args.next().ok_or(usage)?);
            let proof = SnapshotProof {
                model_sha256: args.next().ok_or(usage)?,
                snapshot_sha256: args.next().ok_or(usage)?,
                images: args.next().ok_or(usage)?.parse()?,
                bytes: args.next().ok_or(usage)?.parse()?,
            };
            if args.next().is_some() {
                return Err(usage.into());
            }
            windows_dense::stage_snapshot(&scope, &proof, &worker, limits, 2 << 30, &cancel)
                .map_err(|e| format!("{e:?}"))?;
            println!("verified_snapshot_sha256={}", proof.snapshot_sha256);
            println!("staged_images={}", proof.images);
            println!("staged_bytes={}", proof.bytes);
        }
        _ => return Err(usage.into()),
    }
    println!("result={mode}_ok; no CUDA process launched");
    println!("elapsed_ms={}", start.elapsed().as_millis());
    Ok(())
}
