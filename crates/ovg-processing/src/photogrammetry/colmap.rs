//! COLMAP 4.x command planning. This module never launches a process.
//! The qualified host must verify the pack digest, stage scoped inputs, enforce
//! process-tree limits, and validate outputs before publishing an artifact.
use super::Device;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pairing {
    ExhaustiveSmall,
    Sequential { overlap: u16 },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Extract,
    Match,
    Map,
    Undistort,
    Depth,
    Fuse,
    ConvertModel,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanError {
    InvalidRoot,
    InvalidSettings,
    UnsupportedDevice,
    TooManyImages,
    MissingModel,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub stage: Stage,
    pub args: Vec<OsString>,
}
#[derive(Debug, Clone)]
pub struct Config {
    pub image_count: u32,
    pub max_image_side: u32,
    pub threads: u16,
    pub device: Device,
    pub gpu_index: Option<u16>,
    pub pairing: Pairing,
}
/// Local alignment presets. Limits are native policy, not arbitrary WebView arguments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QualityProfile {
    pub id: &'static str,
    pub max_image_side: u32,
    pub keypoints: u32,
    pub max_matches: u32,
    pub first_octave: i32,
    pub overlap: u16,
    pub gps_neighbors: usize,
    pub local_iterations: u32,
    pub global_iterations: u32,
    pub min_ram: u64,
    pub scratch_extra: u64,
}
pub fn quality_profile(id: &str) -> Option<QualityProfile> {
    let (
        id,
        side,
        keypoints,
        matches,
        octave,
        overlap,
        neighbors,
        local,
        global,
        ram_mib,
        disk_gib,
    ) = match id {
        "quick" => ("quick", 684, 1024, 1024, 0, 6, 8, 10, 20, 1536, 1),
        "fast" => ("fast", 1368, 2048, 2048, 0, 8, 12, 15, 30, 2048, 1),
        "balanced" => ("balanced", 2736, 4096, 4096, 0, 10, 16, 20, 50, 3072, 2),
        "high" => ("high", 5472, 8192, 8192, -1, 12, 20, 25, 70, 4096, 4),
        "highest" => ("highest", 5472, 16384, 16384, -1, 15, 28, 30, 100, 6144, 6),
        _ => return None,
    };
    Some(QualityProfile {
        id,
        max_image_side: side,
        keypoints,
        max_matches: matches,
        first_octave: octave,
        overlap,
        gps_neighbors: neighbors,
        local_iterations: local,
        global_iterations: global,
        min_ram: ram_mib << 20,
        scratch_extra: disk_gib << 30,
    })
}
/// Bounded pair preselection using verified EXIF latitude/longitude as hints only.
/// Sequential edges keep consecutive flight photographs connected. GPS adds
/// cross-strip neighbours. No GPS-only georeferencing or accuracy claim.
pub fn candidate_pairs(
    gps: &[Option<(f64, f64)>],
    ordered: bool,
    profile: &QualityProfile,
) -> Result<Option<Vec<(usize, usize)>>, PlanError> {
    use std::collections::BTreeSet;
    if gps.len() < 2 || gps.len() > 250 {
        return Err(PlanError::InvalidSettings);
    }
    let valid = gps
        .iter()
        .map(|p| {
            p.filter(|(lat, lon)| {
                lat.is_finite() && lon.is_finite() && lat.abs() <= 90. && lon.abs() <= 180.
            })
        })
        .collect::<Vec<_>>();
    let n = valid.len();
    // Missing GPS falls back to the qualified existing pairing mode.
    if valid.iter().any(Option::is_none) {
        return Ok(None);
    }
    let coords = valid
        .iter()
        .map(|p| {
            let (lat, lon) = p.unwrap();
            let (a, b) = (lat.to_radians(), lon.to_radians());
            [a.cos() * b.cos(), a.cos() * b.sin(), a.sin()]
        })
        .collect::<Vec<_>>();
    // Identical coordinates don't provide a meaningful spatial prior.
    if coords
        .iter()
        .all(|x| (0..3).all(|k| (x[k] - coords[0][k]).abs() < 1e-12))
    {
        return Ok(None);
    }
    let mut pairs = BTreeSet::new();
    for i in 0..n {
        if ordered {
            for j in i + 1..(i + 1 + usize::from(profile.overlap)).min(n) {
                pairs.insert((i, j));
            }
        }
        let mut near = (0..n)
            .filter(|&j| j != i)
            .map(|j| {
                let dist = (0..3)
                    .map(|k| (coords[i][k] - coords[j][k]).powi(2))
                    .sum::<f64>();
                (j, dist)
            })
            .collect::<Vec<_>>();
        near.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        for (j, _) in near.into_iter().take(profile.gps_neighbors.min(n - 1)) {
            pairs.insert((i.min(j), i.max(j)));
        }
    }
    if pairs.is_empty() {
        return Ok(None);
    }
    Ok(Some(pairs.into_iter().collect()))
}

#[derive(Debug, Clone)]
pub struct Layout {
    root: PathBuf,
    input_root: Option<PathBuf>,
}
impl Layout {
    /// Only a host-created, canonical, isolated staging directory is allowed.
    /// Canonicalization, symlink checks and ownership checks are host obligations.
    pub fn from_host_root(root: PathBuf) -> Result<Self, PlanError> {
        if !root.is_absolute()
            || root.components().any(|c| {
                matches!(
                    c,
                    std::path::Component::ParentDir | std::path::Component::CurDir
                )
            })
        {
            return Err(PlanError::InvalidRoot);
        }
        Ok(Self {
            root,
            input_root: None,
        })
    }
    /// The host may expose a separately sandboxed, read-only view of the originals.
    pub fn with_input_root(root: PathBuf, input_root: PathBuf) -> Result<Self, PlanError> {
        let mut layout = Self::from_host_root(root)?;
        if !input_root.is_absolute()
            || input_root.starts_with(&layout.root)
            || layout.root.starts_with(&input_root)
            || input_root.components().any(|c| {
                matches!(
                    c,
                    std::path::Component::ParentDir | std::path::Component::CurDir
                )
            })
        {
            return Err(PlanError::InvalidRoot);
        }
        layout.input_root = Some(input_root);
        Ok(layout)
    }
    pub fn images(&self) -> PathBuf {
        self.input_root
            .clone()
            .unwrap_or_else(|| self.root.join("images"))
    }
    pub fn database(&self) -> PathBuf {
        self.root.join("database.db")
    }
    pub fn sparse(&self) -> PathBuf {
        self.root.join("sparse")
    }
    pub fn dense(&self) -> PathBuf {
        self.root.join("dense")
    }
}
fn arg(args: &mut Vec<OsString>, key: &str, value: impl AsRef<std::ffi::OsStr>) {
    args.push(key.into());
    args.push(value.as_ref().to_owned());
}
fn step(stage: Stage, cmd: &str) -> Step {
    Step {
        stage,
        args: vec![cmd.into()],
    }
}
fn path_arg(args: &mut Vec<OsString>, key: &str, p: &Path) {
    arg(args, key, p.as_os_str());
}
fn validate(c: &Config) -> Result<(), PlanError> {
    if c.image_count < 2
        || c.max_image_side < 128
        || c.max_image_side > 16384
        || c.threads == 0
        || c.threads > 256
    {
        return Err(PlanError::InvalidSettings);
    }
    match (c.device, c.gpu_index) {
        (Device::Cpu, None) | (Device::Cuda, Some(_)) | (Device::Hip, Some(_)) => {}
        _ => return Err(PlanError::UnsupportedDevice),
    }
    match c.pairing {
        Pairing::ExhaustiveSmall if c.image_count > 250 => Err(PlanError::TooManyImages),
        Pairing::Sequential { overlap } if overlap == 0 || overlap > 200 => {
            Err(PlanError::InvalidSettings)
        }
        _ => Ok(()),
    }
}
fn compute(args: &mut Vec<OsString>, prefix: &str, c: &Config) {
    arg(
        args,
        &format!("--{prefix}.use_gpu"),
        if c.device == Device::Cpu { "0" } else { "1" },
    );
    arg(
        args,
        &format!("--{prefix}.num_threads"),
        c.threads.to_string(),
    );
    if let Some(i) = c.gpu_index {
        arg(args, &format!("--{prefix}.gpu_index"), i.to_string());
    }
}
/// This is a technical-spike plan, not a production partitioning algorithm.
/// Sequential pairing assumes host-provided ordered flight images.
pub fn sparse_plan(layout: &Layout, c: &Config) -> Result<Vec<Step>, PlanError> {
    sparse_plan_profile(layout, c, None, false)
}
pub fn sparse_plan_profile(
    layout: &Layout,
    c: &Config,
    profile: Option<&QualityProfile>,
    preselected: bool,
) -> Result<Vec<Step>, PlanError> {
    validate(c)?;
    if preselected && profile.is_none() {
        return Err(PlanError::InvalidSettings);
    }
    let mut extract = step(Stage::Extract, "feature_extractor");
    path_arg(&mut extract.args, "--database_path", &layout.database());
    path_arg(&mut extract.args, "--image_path", &layout.images());
    compute(&mut extract.args, "FeatureExtraction", c);
    arg(
        &mut extract.args,
        "--FeatureExtraction.max_image_size",
        c.max_image_side.to_string(),
    );
    if let Some(p) = profile {
        arg(
            &mut extract.args,
            "--SiftExtraction.max_num_features",
            p.keypoints.to_string(),
        );
        arg(
            &mut extract.args,
            "--SiftExtraction.first_octave",
            p.first_octave.to_string(),
        );
        if p.id == "quick" {
            arg(&mut extract.args, "--SiftExtraction.num_octaves", "3");
        }
    }
    let mut matching = step(
        Stage::Match,
        if preselected {
            "matches_importer"
        } else {
            match c.pairing {
                Pairing::ExhaustiveSmall => "exhaustive_matcher",
                Pairing::Sequential { .. } => "sequential_matcher",
            }
        },
    );
    path_arg(&mut matching.args, "--database_path", &layout.database());
    compute(&mut matching.args, "FeatureMatching", c);
    if let Some(p) = profile {
        arg(
            &mut matching.args,
            "--FeatureMatching.max_num_matches",
            p.max_matches.to_string(),
        );
    }
    if preselected {
        path_arg(
            &mut matching.args,
            "--match_list_path",
            &layout.root.join("match-pairs.txt"),
        );
        arg(&mut matching.args, "--match_type", "pairs");
    } else if let Pairing::Sequential { overlap } = c.pairing {
        arg(
            &mut matching.args,
            "--SequentialMatching.overlap",
            overlap.to_string(),
        );
        if profile.is_some_and(|p| p.id == "quick") {
            arg(
                &mut matching.args,
                "--SequentialMatching.quadratic_overlap",
                "0",
            );
        }
    }
    let mut map = step(Stage::Map, "mapper");
    path_arg(&mut map.args, "--database_path", &layout.database());
    path_arg(&mut map.args, "--image_path", &layout.images());
    path_arg(&mut map.args, "--output_path", &layout.sparse());
    arg(&mut map.args, "--Mapper.num_threads", c.threads.to_string());
    if let Some(p) = profile {
        arg(
            &mut map.args,
            "--Mapper.ba_local_max_num_iterations",
            p.local_iterations.to_string(),
        );
        arg(
            &mut map.args,
            "--Mapper.ba_global_max_num_iterations",
            p.global_iterations.to_string(),
        );
        if p.id == "quick" {
            arg(&mut map.args, "--Mapper.ba_global_frames_ratio", "1.3");
            arg(&mut map.args, "--Mapper.ba_global_points_ratio", "1.3");
        }
    }
    Ok(vec![extract, matching, map])
}
/// CPU-compatible preparation of pinhole images for the reference ortho pipeline.
/// COLMAP's dense workspace contains images/ and sparse/ (binary model).
/// The host must create a fresh model-text directory and verify actual outputs.
pub fn ortho_prepare_plan(
    layout: &Layout,
    c: &Config,
    model_index: u32,
) -> Result<Vec<Step>, PlanError> {
    validate(c)?;
    let mut undistort = step(Stage::Undistort, "image_undistorter");
    path_arg(&mut undistort.args, "--image_path", &layout.images());
    path_arg(
        &mut undistort.args,
        "--input_path",
        &layout.sparse().join(model_index.to_string()),
    );
    path_arg(&mut undistort.args, "--output_path", &layout.dense());
    arg(&mut undistort.args, "--output_type", "COLMAP");
    arg(
        &mut undistort.args,
        "--max_image_size",
        c.max_image_side.to_string(),
    );
    let mut convert = step(Stage::ConvertModel, "model_converter");
    path_arg(
        &mut convert.args,
        "--input_path",
        &layout.dense().join("sparse"),
    );
    path_arg(
        &mut convert.args,
        "--output_path",
        &layout.root.join("model-text"),
    );
    arg(&mut convert.args, "--output_type", "TXT");
    Ok(vec![undistort, convert])
}
/// Dense output is a scratch PLY, not a georeferenced point cloud.
/// Host selects and validates a real registered sparse model before planning.
pub fn dense_plan(
    layout: &Layout,
    c: &Config,
    model_index: Option<u32>,
    source_views: u16,
    cache_gib: u16,
) -> Result<Vec<Step>, PlanError> {
    validate(c)?;
    if !matches!(c.device, Device::Cuda | Device::Hip) {
        return Err(PlanError::UnsupportedDevice);
    }
    let i = model_index.ok_or(PlanError::MissingModel)?;
    if source_views == 0 || source_views > 64 || cache_gib == 0 || cache_gib > 128 {
        return Err(PlanError::InvalidSettings);
    }
    let mut undistort = step(Stage::Undistort, "image_undistorter");
    path_arg(&mut undistort.args, "--image_path", &layout.images());
    path_arg(
        &mut undistort.args,
        "--input_path",
        &layout.sparse().join(i.to_string()),
    );
    path_arg(&mut undistort.args, "--output_path", &layout.dense());
    arg(&mut undistort.args, "--output_type", "COLMAP");
    arg(
        &mut undistort.args,
        "--max_image_size",
        c.max_image_side.to_string(),
    );
    let mut depth = step(Stage::Depth, "patch_match_stereo");
    path_arg(&mut depth.args, "--workspace_path", &layout.dense());
    arg(&mut depth.args, "--workspace_format", "COLMAP");
    arg(
        &mut depth.args,
        "--PatchMatchStereo.gpu_index",
        c.gpu_index.ok_or(PlanError::UnsupportedDevice)?.to_string(),
    );
    arg(
        &mut depth.args,
        "--PatchMatchStereo.max_image_size",
        c.max_image_side.to_string(),
    );
    arg(
        &mut depth.args,
        "--PatchMatchStereo.cache_size",
        cache_gib.to_string(),
    );
    // Host must rewrite and validate patch-match.cfg after undistort:
    // bound each reference to source_views qualified source images.
    let mut fuse = step(Stage::Fuse, "stereo_fusion");
    path_arg(&mut fuse.args, "--workspace_path", &layout.dense());
    arg(&mut fuse.args, "--workspace_format", "COLMAP");
    arg(&mut fuse.args, "--input_type", "geometric");
    arg(
        &mut fuse.args,
        "--StereoFusion.cache_size",
        cache_gib.to_string(),
    );
    arg(
        &mut fuse.args,
        "--StereoFusion.num_threads",
        c.threads.to_string(),
    );
    path_arg(
        &mut fuse.args,
        "--output_path",
        &layout.dense().join("fused.ply"),
    );
    Ok(vec![undistort, depth, fuse])
}

/// A bounded patch-match.cfg generated from registered, host-verified image names.
/// Reject duplicate references and ambiguous delimiter characters; do not allow
/// COLMAP's unbounded __all__ mode or arbitrary source paths.
pub fn patch_match_config(names: &[String], max_source_views: u16) -> Result<String, PlanError> {
    use std::collections::BTreeSet;
    if names.len() < 2 || names.len() > 100_000 || max_source_views == 0 || max_source_views > 64 {
        return Err(PlanError::InvalidSettings);
    }
    let mut unique = BTreeSet::new();
    let mut result = String::new();
    let views = usize::from(max_source_views).min(names.len() - 1);
    for name in names {
        if name.is_empty()
            || name.len() > 255
            || name.starts_with('.')
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
            || name.starts_with("__")
            || !unique.insert(name)
        {
            return Err(PlanError::InvalidSettings);
        }
        result.push_str(name);
        result.push('\n');
        result.push_str(&format!("__auto__, {views}\n"));
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn layout() -> Layout {
        Layout::from_host_root(std::env::temp_dir().join("job with spaces")).unwrap()
    }
    fn config() -> Config {
        Config {
            image_count: 20,
            max_image_side: 1600,
            threads: 2,
            device: Device::Cpu,
            gpu_index: None,
            pairing: Pairing::ExhaustiveSmall,
        }
    }
    #[test]
    fn quality_profiles_drive_real_commands_and_gps_pairs() {
        let mut cfg = config();
        let quick = quality_profile("quick").unwrap();
        let high = quality_profile("highest").unwrap();
        assert!(quality_profile("invalid").is_none());
        assert!(
            quick.max_image_side < high.max_image_side
                && quick.keypoints < high.keypoints
                && quick.min_ram < high.min_ram
        );
        cfg.max_image_side = quick.max_image_side;
        let p = sparse_plan_profile(&layout(), &cfg, Some(&quick), true).unwrap();
        assert!(p[0]
            .args
            .windows(2)
            .any(|w| w[0] == "--SiftExtraction.max_num_features" && w[1] == "1024"));
        assert!(p[0]
            .args
            .windows(2)
            .any(|w| w[0] == "--FeatureExtraction.max_image_size" && w[1] == "684"));
        assert_eq!(p[1].args[0], "matches_importer");
        assert!(p[1]
            .args
            .windows(2)
            .any(|w| w[0] == "--match_type" && w[1] == "pairs"));
        assert!(p[2]
            .args
            .windows(2)
            .any(|w| w[0] == "--Mapper.ba_global_max_num_iterations" && w[1] == "20"));
        let gps = (0..176)
            .map(|i| {
                Some((
                    11. + f64::from(i % 20) * 0.0001,
                    106. + f64::from(i / 20) * 0.0001,
                ))
            })
            .collect::<Vec<_>>();
        let pairs = candidate_pairs(&gps, true, &quick).unwrap().unwrap();
        assert!(pairs.len() < 176 * 175 / 2);
        assert!(pairs.iter().all(|(i, j)| i < j && *j < 176));
        assert!((0..175).all(|i| pairs.contains(&(i, i + 1))));
        assert!(candidate_pairs(&[None, Some((11., 106.))], true, &quick)
            .unwrap()
            .is_none());
    }
    #[test]
    fn cpu_sparse_uses_bounded_args() {
        let p = sparse_plan(&layout(), &config()).unwrap();
        assert_eq!(
            p.iter().map(|s| s.stage).collect::<Vec<_>>(),
            vec![Stage::Extract, Stage::Match, Stage::Map]
        );
        assert!(p[0]
            .args
            .windows(2)
            .any(|w| w[0] == "--FeatureExtraction.use_gpu" && w[1] == "0"));
        assert!(p[0].args.iter().any(|a| a == layout().images().as_os_str()));
    }
    #[test]
    fn refuses_exhaustive_large_job() {
        let mut c = config();
        c.image_count = 251;
        assert_eq!(sparse_plan(&layout(), &c), Err(PlanError::TooManyImages));
    }
    #[test]
    fn refuses_unqualified_device_and_model() {
        let mut c = config();
        assert_eq!(
            dense_plan(&layout(), &c, Some(0), 8, 1),
            Err(PlanError::UnsupportedDevice)
        );
        c.device = Device::Cuda;
        c.gpu_index = Some(0);
        assert_eq!(
            dense_plan(&layout(), &c, None, 8, 1),
            Err(PlanError::MissingModel)
        );
        assert_eq!(dense_plan(&layout(), &c, Some(0), 8, 1).unwrap().len(), 3);
    }
    #[test]
    fn ortho_preparation_needs_no_dense_gpu() {
        let p = ortho_prepare_plan(&layout(), &config(), 0).unwrap();
        assert_eq!(
            p.iter().map(|s| s.stage).collect::<Vec<_>>(),
            vec![Stage::Undistort, Stage::ConvertModel]
        );
        assert!(p[1].args.iter().any(|s| s == "TXT"));
        assert!(p[0]
            .args
            .iter()
            .any(|s| s == layout().sparse().join("0").as_os_str()));
    }
    #[test]
    fn bounded_source_config() {
        let names = vec!["a.jpg".into(), "b.jpg".into()];
        assert_eq!(
            patch_match_config(&names, 8).unwrap(),
            "a.jpg\n__auto__, 1\nb.jpg\n__auto__, 1\n"
        );
        assert!(patch_match_config(&["../a.jpg".into(), "b.jpg".into()], 8).is_err());
        assert!(patch_match_config(&["a.jpg".into(), "a.jpg".into()], 8).is_err());
    }
    #[test]
    fn refuses_relative_root_and_invalid_settings() {
        assert!(Layout::from_host_root("relative".into()).is_err());
        let mut c = config();
        c.threads = 0;
        assert_eq!(sparse_plan(&layout(), &c), Err(PlanError::InvalidSettings));
    }
}
