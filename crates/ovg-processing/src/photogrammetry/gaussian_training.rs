//! Experimental offline training provider ABI. No bundled trainer image.
//! A separately qualified local OCI image must implement /opt/ovg/train-gaussian.
//! Host owns immutable dataset provenance, actual disk/VRAM isolation and pack licensing.
use super::gaussian;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::Read,
    path::Path,
    time::Duration,
};
#[derive(Debug)]
pub enum Error {
    Invalid,
    Limit,
    Unsupported,
    Cancelled,
    Timeout,
    Failed,
    Quality,
    Io(std::io::Error),
    Ply(gaussian::Error),
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
#[derive(Debug, Clone)]
pub struct Policy {
    pub image_id: String,
    pub gpu_uuid: String,
    pub host_bytes: u64,
    pub threads: u16,
    pub timeout: Duration,
    pub iterations: u32,
    pub max_gaussians: u32,
    pub sh_degree: u8,
    pub max_dataset_bytes: u64,
    pub output: gaussian::Policy,
}
#[derive(Debug)]
pub struct Receipt {
    pub dataset_sha256: String,
    pub provider_image: String,
    pub ply_sha256: String,
    pub summary: gaussian::Summary,
}
fn valid(p: &Policy) -> bool {
    p.image_id
        .strip_prefix("sha256:")
        .is_some_and(super::digest)
        && p.gpu_uuid.strip_prefix("GPU-").is_some_and(|s| {
            s.len() == 36
                && s.bytes().enumerate().all(|(i, b)| {
                    if [8, 13, 18, 23].contains(&i) {
                        b == b'-'
                    } else {
                        b.is_ascii_hexdigit()
                    }
                })
        })
        && p.host_bytes >= 2 << 30
        && p.threads > 0
        && p.threads <= 32
        && !p.timeout.is_zero()
        && p.timeout <= Duration::from_secs(86400)
        && (100..=100000).contains(&p.iterations)
        && p.max_gaussians > 0
        && u64::from(p.max_gaussians) <= p.output.max_points
        && p.sh_degree <= 3
        && p.max_dataset_bytes > 0
        && p.max_dataset_bytes <= 64 << 30
}
fn digest(path: &Path, max: u64, stop: &mut impl FnMut() -> bool) -> Result<String, Error> {
    let m = fs::symlink_metadata(path)?;
    if !m.file_type().is_file() || m.len() == 0 || m.len() > max {
        return Err(Error::Limit);
    }
    let mut f = File::open(path)?;
    let mut h = Sha256::new();
    let mut b = [0u8; 65536];
    let mut n = 0u64;
    loop {
        if stop() {
            return Err(Error::Cancelled);
        }
        let k = f.read(&mut b)?;
        if k == 0 {
            break;
        }
        n += k as u64;
        if n > m.len() {
            return Err(Error::Invalid);
        }
        h.update(&b[..k]);
    }
    if n != m.len() {
        return Err(Error::Invalid);
    }
    Ok(format!("{:x}", h.finalize()))
}
/// Verify a host-issued list of flat files. The dataset manifest is not itself
/// proof of camera accuracy. No arbitrary file paths or unlisted inputs.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    version: u32,
    files: std::collections::BTreeMap<String, String>,
}
fn verify(
    root: &Path,
    expected: &str,
    p: &Policy,
    stop: &mut impl FnMut() -> bool,
) -> Result<(), Error> {
    let manifest = root.join("dataset.json");
    if digest(&manifest, 2 << 20, stop)? != expected {
        return Err(Error::Invalid);
    }
    let mut b = Vec::new();
    File::open(&manifest)?
        .take((2 << 20) + 1)
        .read_to_end(&mut b)?;
    if super::disk_store::hash(&b) != expected {
        return Err(Error::Invalid);
    }
    let v: Input = serde_json::from_slice(&b).map_err(|_| Error::Invalid)?;
    if v.version != 1
        || v.files.len() < 3
        || v.files.len() > 4096
        || !v.files.contains_key("cameras.json")
        || !v.files.contains_key("seed.ply")
    {
        return Err(Error::Invalid);
    }
    let mut total = 0u64;
    let mut count = 0usize;
    for e in fs::read_dir(root)? {
        let e = e?;
        let name = e.file_name().into_string().map_err(|_| Error::Invalid)?;
        if !e.file_type()?.is_file() {
            return Err(Error::Invalid);
        }
        if name == "dataset.json" {
            continue;
        }
        if !super::colmap_model::safe_name(&name)
            || !(name == "cameras.json" || name == "seed.ply" || name.ends_with(".jpg"))
        {
            return Err(Error::Invalid);
        }
        let sha = v.files.get(&name).ok_or(Error::Invalid)?;
        if !super::digest(sha) {
            return Err(Error::Invalid);
        }
        let len = e.metadata()?.len();
        total = total.checked_add(len).ok_or(Error::Limit)?;
        if total > p.max_dataset_bytes || digest(&e.path(), len, stop)? != *sha {
            return Err(Error::Invalid);
        }
        count += 1;
    }
    if count != v.files.len() {
        return Err(Error::Invalid);
    }
    Ok(())
}
/// Execute only a qualified ABI implementation, offline, with fixed arguments.
/// No automatic image pull or fallback. Output PLY is verified, not quality certified.
pub fn run(
    input: &Path,
    output: &Path,
    expected_dataset: &str,
    p: &Policy,
    mut stop: impl FnMut() -> bool,
) -> Result<Receipt, Error> {
    if !valid(p)
        || !super::digest(expected_dataset)
        || !input.is_absolute()
        || !output.is_absolute()
        || output.exists()
    {
        return Err(Error::Invalid);
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = &mut stop;
        Err(Error::Unsupported)
    }
    #[cfg(target_os = "linux")]
    {
        use std::{
            process::{Command, Stdio},
            time::Instant,
        };
        if !Path::new("/usr/bin/podman").is_file() {
            return Err(Error::Unsupported);
        }
        let input = input.canonicalize()?;
        let parent = output.parent().ok_or(Error::Invalid)?.canonicalize()?;
        let output = parent.join(output.file_name().ok_or(Error::Invalid)?);
        if output.starts_with(&input)
            || input.starts_with(&output)
            || [&input, &output].iter().any(|v| {
                v.to_str()
                    .is_none_or(|s| s.contains([',', ':', '\n', '\r']))
            })
        {
            return Err(Error::Invalid);
        }
        verify(&input, expected_dataset, p, &mut stop)?;
        fs::create_dir(&output)?;
        let name = format!("ovg-gs-{}", uuid::Uuid::new_v4());
        let mut cmd = Command::new("/usr/bin/podman");
        cmd.args([
            "run",
            "--rm",
            "--pull=never",
            "--network=none",
            "--cap-drop=all",
            "--security-opt=no-new-privileges",
            "--read-only",
            "--userns=keep-id",
            "--pids-limit=512",
            "--name",
        ])
        .arg(&name)
        .arg(format!("--memory={}", p.host_bytes))
        .arg(format!("--memory-swap={}", p.host_bytes))
        .arg(format!("--cpus={}", p.threads))
        .arg(format!("--timeout={}", p.timeout.as_secs().max(1)))
        .arg(format!("--device=nvidia.com/gpu={}", p.gpu_uuid))
        .arg("--mount")
        .arg(format!(
            "type=bind,src={},destination=/input,ro",
            input.display()
        ))
        .arg("--mount")
        .arg(format!(
            "type=bind,src={},destination=/output",
            output.display()
        ))
        .args(["--entrypoint=/opt/ovg/train-gaussian"])
        .arg(&p.image_id)
        .args([
            "--dataset",
            "/input/dataset.json",
            "--output",
            "/output/model.ply",
            "--iterations",
        ])
        .arg(p.iterations.to_string())
        .arg("--max-gaussians")
        .arg(p.max_gaussians.to_string())
        .arg("--sh-degree")
        .arg(p.sh_degree.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
        let started = Instant::now();
        let mut child = cmd.spawn()?;
        let result = loop {
            match child.try_wait() {
                Ok(Some(v)) => {
                    break if v.success() {
                        Ok(())
                    } else {
                        Err(Error::Failed)
                    }
                }
                Ok(None) => {}
                Err(e) => break Err(Error::Io(e)),
            }
            if stop() {
                break Err(Error::Cancelled);
            }
            if started.elapsed() >= p.timeout {
                break Err(Error::Timeout);
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        if result.is_err() {
            let _ = child.kill();
            let _ = child.wait();
            if let Ok(mut c) = Command::new("/usr/bin/podman")
                .args(["rm", "-f", &name])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                let t = Instant::now();
                loop {
                    if c.try_wait().is_ok_and(|v| v.is_some()) {
                        break;
                    }
                    if t.elapsed() >= Duration::from_secs(10) {
                        let _ = c.kill();
                        let _ = c.wait();
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        }
        result?;
        verify(&input, expected_dataset, p, &mut stop)?;
        let ply = output.join("model.ply");
        let sha = digest(&ply, p.output.max_bytes, &mut stop)?;
        let summary = gaussian::visit(File::open(&ply)?, p.output, &mut stop, |_| Ok(()))
            .map_err(Error::Ply)?;
        if summary.count > u64::from(p.max_gaussians)
            || summary.degree != p.sh_degree
            || digest(&ply, p.output.max_bytes, &mut stop)? != sha
        {
            return Err(Error::Invalid);
        }
        Ok(Receipt {
            dataset_sha256: expected_dataset.into(),
            provider_image: p.image_id.clone(),
            ply_sha256: sha,
            summary,
        })
    }
}

/// Provider-reported holdout screening, not an independent evaluator.
/// The expected holdout list must originate from the host's approved split.
#[derive(Debug, Clone, Copy)]
pub struct QualityPolicy {
    pub min_test_views: usize,
    pub min_mean_psnr_db: f64,
    pub min_view_psnr_db: f64,
    pub min_mean_alpha: f64,
}
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ViewMetric {
    pub file: String,
    pub psnr_db: f64,
    pub mean_alpha: f64,
}
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Metrics {
    pub version: u32,
    pub train_views: usize,
    pub test_views: usize,
    pub gaussians: u64,
    pub iterations: u32,
    pub mean_psnr_db: f64,
    pub views: Vec<ViewMetric>,
}
#[derive(Debug)]
pub struct ScreenedReceipt {
    pub model: Receipt,
    pub metrics: Metrics,
    pub metrics_sha256: String,
}
pub fn screen(
    m: &Metrics,
    expected: &[String],
    expected_train: usize,
    n: u64,
    iterations: u32,
    p: QualityPolicy,
) -> Result<(), Error> {
    use std::collections::BTreeSet;
    if p.min_test_views == 0
        || p.min_test_views > 128
        || ![p.min_mean_psnr_db, p.min_view_psnr_db]
            .iter()
            .all(|v| v.is_finite() && (0. ..=120.).contains(v))
        || !p.min_mean_alpha.is_finite()
        || !(0. ..=1.).contains(&p.min_mean_alpha)
        || expected.len() < p.min_test_views
        || expected.len() > 128
        || expected_train < 4
        || m.version != 1
        || m.train_views != expected_train
        || m.test_views != expected.len()
        || m.views.len() != expected.len()
        || m.gaussians != n
        || m.iterations != iterations
        || !m.mean_psnr_db.is_finite()
    {
        return Err(Error::Invalid);
    }
    let names: BTreeSet<_> = expected.iter().map(String::as_str).collect();
    if names.len() != expected.len()
        || names
            .iter()
            .any(|v| !super::colmap_model::safe_name(v) || !v.ends_with(".jpg"))
    {
        return Err(Error::Invalid);
    }
    let mut seen = BTreeSet::new();
    let (mut mean, mut alpha) = (0., 0.);
    for v in &m.views {
        if !names.contains(v.file.as_str())
            || !seen.insert(v.file.as_str())
            || !v.psnr_db.is_finite()
            || !(0. ..=120.).contains(&v.psnr_db)
            || !v.mean_alpha.is_finite()
            || !(0. ..=1.).contains(&v.mean_alpha)
        {
            return Err(Error::Invalid);
        }
        if v.psnr_db < p.min_view_psnr_db {
            return Err(Error::Quality);
        }
        mean += v.psnr_db;
        alpha += v.mean_alpha;
    }
    mean /= m.views.len() as f64;
    alpha /= m.views.len() as f64;
    if (mean - m.mean_psnr_db).abs() > 1e-6 {
        return Err(Error::Invalid);
    }
    if mean < p.min_mean_psnr_db || alpha < p.min_mean_alpha {
        return Err(Error::Quality);
    }
    Ok(())
}
/// Same staging semantics as run(): failed screening leaves unapproved artifacts
/// for host cleanup. No successful screened receipt is issued below thresholds.
pub fn run_screened(
    input: &Path,
    output: &Path,
    expected_dataset: &str,
    p: &Policy,
    holdout: &[String],
    expected_train: usize,
    quality: QualityPolicy,
    mut stop: impl FnMut() -> bool,
) -> Result<ScreenedReceipt, Error> {
    if holdout.is_empty() || holdout.len() > 128 || expected_train < 4 {
        return Err(Error::Invalid);
    }
    let model = run(input, output, expected_dataset, p, &mut stop)?;
    let path = output.join("metrics.json");
    let sha = digest(&path, 256 * 1024, &mut stop)?;
    let bytes = super::disk_store::bounded_read(&path, 256 * 1024).map_err(|_| Error::Invalid)?;
    if super::disk_store::hash(&bytes) != sha {
        return Err(Error::Invalid);
    }
    let metrics: Metrics = serde_json::from_slice(&bytes).map_err(|_| Error::Invalid)?;
    screen(
        &metrics,
        holdout,
        expected_train,
        model.summary.count,
        p.iterations,
        quality,
    )?;
    if digest(&output.join("model.ply"), p.output.max_bytes, &mut stop)? != model.ply_sha256 {
        return Err(Error::Invalid);
    }
    if stop() {
        return Err(Error::Cancelled);
    }
    Ok(ScreenedReceipt {
        model,
        metrics,
        metrics_sha256: sha,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn screens_exact_heldout_set_and_quality() {
        let m = Metrics {
            version: 1,
            train_views: 4,
            test_views: 1,
            gaussians: 10,
            iterations: 100,
            mean_psnr_db: 25.,
            views: vec![ViewMetric {
                file: "test.jpg".into(),
                psnr_db: 25.,
                mean_alpha: 0.9,
            }],
        };
        let p = QualityPolicy {
            min_test_views: 1,
            min_mean_psnr_db: 24.,
            min_view_psnr_db: 20.,
            min_mean_alpha: 0.5,
        };
        assert!(screen(&m, &["test.jpg".into()], 4, 10, 100, p).is_ok());
        assert!(matches!(
            screen(&m, &["other.jpg".into()], 4, 10, 100, p),
            Err(Error::Invalid)
        ));
        assert!(matches!(
            screen(
                &m,
                &["test.jpg".into()],
                4,
                10,
                100,
                QualityPolicy {
                    min_mean_psnr_db: 30.,
                    ..p
                }
            ),
            Err(Error::Quality)
        ));
    }
    #[test]
    fn requires_pinned_image_and_physical_gpu() {
        let mut p = Policy {
            image_id: format!("sha256:{}", "a".repeat(64)),
            gpu_uuid: "GPU-12345678-1234-1234-1234-123456789abc".into(),
            host_bytes: 4 << 30,
            threads: 4,
            timeout: Duration::from_secs(60),
            iterations: 1000,
            max_gaussians: 100,
            sh_degree: 0,
            max_dataset_bytes: 1 << 30,
            output: gaussian::Policy {
                max_points: 100,
                max_bytes: 1 << 20,
                max_abs_coordinate: 100.,
                max_scale: 10.,
                max_abs_sh: 100.,
            },
        };
        assert!(valid(&p));
        p.image_id = "trainer:latest".into();
        assert!(!valid(&p));
        p.image_id = format!("sha256:{}", "a".repeat(64));
        p.gpu_uuid = "all".into();
        assert!(!valid(&p));
    }
}
