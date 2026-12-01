//! Local provider qualification only, using synthetic points. No Desktop IPC.
use ovg_processing::photogrammetry::{
    colmap_model::Alignment,
    export_worker::CloudFormat,
    flight, fused_ply, las_export,
    local_worker::{ApprovedPack, Limits},
    windows_compression::{self, Request},
};
use std::{
    error::Error,
    fs::{self, OpenOptions},
    path::PathBuf,
    sync::atomic::AtomicBool,
    time::Duration,
};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let runtime = PathBuf::from(args.next().ok_or(
        "usage: <approved-pdal-runtime> <approved-exe-sha> <fresh-output> [grid-side:16..1024]",
    )?);
    let sha256 = args
        .next()
        .and_then(|s| s.into_string().ok())
        .ok_or("missing digest")?;
    let root = PathBuf::from(args.next().ok_or("missing fresh output")?);
    let side: u64 = args
        .next()
        .map(|v| {
            v.into_string()
                .map_err(|_| "invalid side")
                .and_then(|s| s.parse::<u64>().map_err(|_| "invalid side"))
        })
        .transpose()?
        .unwrap_or(16);
    if !(16..=1024).contains(&side)
        || args.next().is_some()
        || !runtime.is_absolute()
        || !root.is_absolute()
    {
        return Err("invalid arguments".into());
    }
    let pack = ApprovedPack {
        binary: runtime.join("bin/pdal.exe"),
        sha256,
    };
    fs::create_dir(&root)?;
    let count = side * side + 1;
    let raw_cap = (count * 26 + 2 * (1 << 20)).max(8 << 20);
    let output_cap = (raw_cap * 2).max(16 << 20);
    let total_cap = raw_cap * 2 + output_cap + (4 << 20);
    let mut ply=format!("ply\nformat binary_little_endian 1.0\nelement vertex {count}\nproperty float x\nproperty float y\nproperty float z\nproperty uchar red\nproperty uchar green\nproperty uchar blue\nend_header\n").into_bytes();
    for i in 0..count {
        let n = if i == side * side { 0 } else { i };
        for v in [
            ((n % side) as f32 - side as f32 / 2.) * 0.25,
            ((n / side) as f32 - side as f32 / 2.) * 0.25,
            ((n % 7) as f32) * 0.1,
        ] {
            ply.extend(v.to_le_bytes());
        }
        ply.extend([n as u8, 255 - (n as u8), (n % 19) as u8]);
    }
    let cloud = fused_ply::Policy {
        max_points: count,
        max_bytes: count * 15 + 4096,
        max_abs_coordinate: 1024.,
    };
    let a = Alignment {
        scale: 2.,
        rotation: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
        offset: [500000., 1200000., 100.],
    };
    let las = root.join("fixture.las");
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&las)?;
    let result = las_export::write_fused(
        ply.as_slice(),
        &mut file,
        cloud,
        a,
        count,
        32648,
        0.001,
        a.offset,
        raw_cap,
        || false,
    )
    .map_err(|e| format!("{e:?}"))?;
    file.sync_all()?;
    drop(file);
    let cancel = AtomicBool::new(false);
    let digest = flight::cloud_fingerprint(&las, raw_cap, &cancel).map_err(|e| format!("{e:?}"))?;
    println!(
        "synthetic_las_points={} bytes={} sha256={digest}",
        result.points, result.bytes
    );
    for (format, name) in [(CloudFormat::Laz, "laz"), (CloudFormat::Copc, "copc")] {
        let out = root.join(name);
        let receipt = windows_compression::compress(
            Request {
                las: &las,
                las_sha256: &digest,
                expected_points: count,
                epsg: 32648,
                vertical_datum: "WGS84 ellipsoidal",
                runtime: &runtime,
                pack: &pack,
                output: &out,
                format,
                limits: Limits {
                    timeout: Duration::from_secs(300),
                    address_space_bytes: 2 << 30,
                    max_file_bytes: output_cap,
                    input_bytes: raw_cap,
                },
                max_total_bytes: total_cap,
            },
            &cancel,
        )
        .map_err(|e| format!("{name}: {e:?}"))?;
        println!("verified_{}={}", name, serde_json::to_string(&receipt)?);
    }
    Ok(())
}
