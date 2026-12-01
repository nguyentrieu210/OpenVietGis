//! Local trusted-file range-reader benchmark. No network or Desktop IPC.
//! The input must be an immutable PDAL-generated COPC fixture.
use ovg_native_providers::remote_copc::{Budget, Point, View, ViewSession};
use std::{
    collections::HashMap,
    error::Error,
    fs::File,
    io::{BufReader, Read, Seek, SeekFrom},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Instant,
};
#[derive(Default)]
struct Counters {
    bytes: std::sync::atomic::AtomicU64,
    seeks: std::sync::atomic::AtomicU64,
}
struct Metered {
    file: File,
    counts: Arc<Counters>,
}
impl Read for Metered {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        let n = self.file.read(b)?;
        self.counts.bytes.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}
impl Seek for Metered {
    fn seek(&mut self, p: SeekFrom) -> std::io::Result<u64> {
        self.counts.seeks.fetch_add(1, Ordering::Relaxed);
        self.file.seek(p)
    }
}
/// Independently compare returned point records with the original LAS fixture.
/// Test-only streaming scan, outside the measured COPC viewport latency.
fn verify_las(
    path: &std::path::Path,
    points: &[Point],
    expected_count: u64,
) -> Result<(), Box<dyn Error>> {
    let mut r = BufReader::new(File::open(path)?);
    let mut h = [0u8; 227];
    r.read_exact(&mut h)?;
    let u16at = |i: usize| u16::from_le_bytes(h[i..i + 2].try_into().unwrap());
    let u32at = |i: usize| u32::from_le_bytes(h[i..i + 4].try_into().unwrap());
    let f64at = |i: usize| f64::from_le_bytes(h[i..i + 8].try_into().unwrap());
    let count = u64::from(u32at(107));
    if &h[..4] != b"LASF"
        || h[24] != 1
        || h[25] != 2
        || h[104] != 2
        || u16at(105) != 26
        || count != expected_count
    {
        return Err("unexpected LAS reference profile".into());
    }
    let scale: [f64; 3] = std::array::from_fn(|i| f64at(131 + i * 8));
    let offset: [f64; 3] = std::array::from_fn(|i| f64at(155 + i * 8));
    let mut need = HashMap::new();
    for p in points {
        let key = (p.xyz.map(f64::to_bits), p.rgb.ok_or("RGB missing")?);
        *need.entry(key).or_insert(0usize) += 1;
    }
    r.seek(SeekFrom::Start(u64::from(u32at(96))))?;
    let mut row = [0u8; 26];
    for _ in 0..count {
        r.read_exact(&mut row)?;
        let xyz: [u64; 3] = std::array::from_fn(|i| {
            let n = i32::from_le_bytes(row[i * 4..i * 4 + 4].try_into().unwrap());
            (f64::from(n) * scale[i] + offset[i]).to_bits()
        });
        let rgb = std::array::from_fn(|i| {
            u16::from_le_bytes(row[20 + i * 2..22 + i * 2].try_into().unwrap())
        });
        if let Some(v) = need.get_mut(&(xyz, rgb)) {
            *v = v.saturating_sub(1);
        }
    }
    if need.values().any(|&n| n != 0) {
        return Err("point or RGB mismatch against original LAS".into());
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let path = PathBuf::from(
        args.next()
            .ok_or("usage: copc_viewport_smoke <immutable-local-copc> [reference-las]")?,
    );
    let reference = args.next().map(PathBuf::from);
    if args.next().is_some()
        || !path.is_absolute()
        || reference.as_ref().is_some_and(|p| !p.is_absolute())
    {
        return Err("invalid arguments".into());
    }
    let f = File::open(path)?;
    let len = f.metadata()?.len();
    let counts = Arc::new(Counters::default());
    let mut session = ViewSession::open(
        Metered {
            file: f,
            counts: counts.clone(),
        },
        len,
        16 << 20,
    )?;
    let info = session.info().clone();
    println!(
        "file_bytes={len} header_read_bytes={} info={}",
        counts.bytes.load(Ordering::Relaxed),
        serde_json::to_string(&info)?
    );
    let bounds = [
        info.center[0] - info.halfsize,
        info.center[1] - info.halfsize,
        info.center[2] - info.halfsize,
        info.center[0] + info.halfsize,
        info.center[1] + info.halfsize,
        info.center[2] + info.halfsize,
    ];
    let v = View {
        generation: 1,
        bounds,
        target_spacing: info.spacing,
        max_level: 16,
    };
    let budget = Budget {
        max_points: 16384,
        max_examined_points: 262144,
        max_read_bytes: 16 << 20,
        max_selected_nodes: 1024,
    };
    let cancel = AtomicBool::new(false);
    let query = |s: &mut ViewSession<Metered>, label: &str, view: View| {
        let start = Instant::now();
        let b = counts.bytes.load(Ordering::Relaxed);
        let k = counts.seeks.load(Ordering::Relaxed);
        let out = s.query_view(view, budget, &cancel)?;
        assert!(out.points.len() <= budget.max_points);
        assert!(out.stats.examined_points <= budget.max_examined_points);
        assert!(out.stats.cache_bytes <= 16 << 20);
        assert!(out
            .points
            .iter()
            .all(|p| (0..3).all(|i| p.xyz[i] >= view.bounds[i] && p.xyz[i] <= view.bounds[i + 3])));
        if info.has_rgb {
            assert!(out.points.iter().all(|p| p.rgb.is_some()));
        }
        println!(
            "{label}={}",
            serde_json::json!({
                "elapsed_us":start.elapsed().as_micros(),
                "read_bytes":counts.bytes.load(Ordering::Relaxed)-b,
                "seeks":counts.seeks.load(Ordering::Relaxed)-k,
                "stats":out.stats,
            })
        );
        Ok::<_, std::io::Error>(out)
    };
    let coarse = query(&mut session, "coarse", v)?;
    assert!(!coarse.points.is_empty());
    let half = info.halfsize / 8.;
    let near = [
        info.center[0] - half,
        info.center[1] - half,
        bounds[2],
        info.center[0] + half,
        info.center[1] + half,
        bounds[5],
    ];
    let fine = View {
        generation: 2,
        bounds: near,
        target_spacing: info.spacing / 16.,
        ..v
    };
    let cold = query(&mut session, "near_cold", fine)?;
    let hot = query(
        &mut session,
        "near_hot",
        View {
            generation: 3,
            ..fine
        },
    )?;
    assert_eq!(cold.points, hot.points);
    assert!(!hot.points.is_empty());
    assert!(hot.stats.cache_hits > 0);
    assert!(hot.stats.compressed_bytes <= cold.stats.compressed_bytes);
    assert!(session.query_view(v, budget, &cancel).is_err());
    cancel.store(true, Ordering::Release);
    assert!(session
        .query_view(
            View {
                generation: 4,
                ..fine
            },
            budget,
            &cancel
        )
        .is_err());
    cancel.store(false, Ordering::Release);
    let limited = session.query_view(
        View {
            generation: 5,
            ..fine
        },
        Budget {
            max_points: 1,
            ..budget
        },
        &cancel,
    )?;
    assert_eq!(limited.points.len(), 1);
    assert!(limited.stats.limited);
    if let Some(path) = reference {
        for result in [&coarse, &cold, &hot, &limited] {
            verify_las(&path, &result.points, info.points)?;
        }
        println!("PASS all returned XYZ/RGB records against original LAS, including multiplicity");
    }
    println!("PASS spatial LOD, bounded read, RGB, cache, cancellation and stale generation");
    Ok(())
}
