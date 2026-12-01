//! Trusted local qualification example. No Desktop IPC or capability activation.
use ovg_processing::photogrammetry::{
    colmap, flight,
    local_worker::{ApprovedPack, Limits},
    windows_job::{self, DatasetIdentity, JobScope, PrepareRequest, PreparedProof},
    Device,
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
    let usage = "usage: <prepare|admit|reopen> <input> <runs> <job-uuid> <approved-manifest-sha> <count> <bytes> [prepare: colmap.exe approved-exe-sha | admit: model-index sparse-sha prepared-model-sha registered]";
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
    let receipt = match mode.as_str() {
        "prepare" => {
            let pack = ApprovedPack {
                binary: PathBuf::from(args.next().ok_or(usage)?),
                sha256: args.next().ok_or(usage)?,
            };
            if args.next().is_some() {
                return Err(usage.into());
            }
            let config = colmap::Config {
                image_count: dataset.count,
                max_image_side: 1200,
                threads: 2,
                device: Device::Cpu,
                gpu_index: None,
                pairing: colmap::Pairing::Sequential { overlap: 5 },
            };
            windows_job::prepare_staged(
                PrepareRequest {
                    scope,
                    pack: &pack,
                    config: &config,
                    limits,
                    max_processes: 16,
                },
                &cancel,
                |stage, n, total| {
                    if stage != flight::Stage::Import || n == 0 || n == total {
                        println!("phase={stage:?} completed={n} total={total}");
                    }
                },
            )
            .map_err(|e| format!("{e:?}"))?
        }
        "admit" => {
            let proof = PreparedProof {
                model_index: args.next().ok_or(usage)?.parse()?,
                sparse_sha256: args.next().ok_or(usage)?,
                model_sha256: args.next().ok_or(usage)?,
                registered: args.next().ok_or(usage)?.parse()?,
            };
            if args.next().is_some() {
                return Err(usage.into());
            }
            windows_job::admit_prepared(&scope, &proof, limits, &cancel)
                .map_err(|e| format!("{e:?}"))?
        }
        "reopen" => {
            if args.next().is_some() {
                return Err(usage.into());
            }
            let (receipt, cameras) = windows_job::reopen_for_gcp(&scope, limits, &cancel)
                .map_err(|e| format!("{e:?}"))?;
            println!("reopened_cameras={}", cameras.views.len());
            receipt
        }
        _ => return Err(usage.into()),
    };
    println!("result={mode}_ok");
    println!("receipt={}", serde_json::to_string(&receipt)?);
    println!("elapsed_ms={}", start.elapsed().as_millis());
    Ok(())
}
