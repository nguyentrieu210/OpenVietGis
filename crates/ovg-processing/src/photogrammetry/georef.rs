//! "Tối ưu camera" job, host independent: a COLMAP text sparse model (either
//! engine), GCPs and camera position priors are adjusted jointly in a local ENU
//! frame on the GCP datum. Produces the residual report, an updated COLMAP text
//! model and the frame manifest. Check GCPs never constrain the solution.
use super::{
    alignment3d,
    camera_opt::{self as opt, Intrinsics},
    colmap_model::{Alignment, View},
    exif::Sensor,
    gcp,
    geodesy::{self, Crs, Datum, Frame, Height},
    survey::Control,
    vertical_grid::Grid,
    xmp::PositionPrior,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

pub const REPORT_SCHEMA: &str = "openvietgis.photo.georef.v1";
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Limit,
    Crs,
    Unanchored,
    Cancelled,
    Solver,
}
impl Error {
    pub fn code(self) -> &'static str {
        match self {
            Self::Invalid => "GEOREF_INVALID_INPUT",
            Self::Limit => "RESOURCE_LIMIT",
            Self::Crs => "GEOREF_CRS_UNSUPPORTED",
            Self::Unanchored => "GEOREF_UNANCHORED",
            Self::Cancelled => "CANCELLED",
            Self::Solver => "GEOREF_NOT_CONVERGED",
        }
    }
}
impl From<geodesy::Error> for Error {
    fn from(_: geodesy::Error) -> Self {
        Self::Crs
    }
}
#[derive(Debug, Clone)]
pub struct TiePoint {
    pub xyz: [f64; 3],
    pub rgb: [u8; 3],
}
#[derive(Debug, Clone, Copy)]
pub struct TieObs {
    /// Index into the view list.
    pub view: usize,
    pub point: usize,
    pub pixel: [f64; 2],
}
#[derive(Debug, Clone, Default)]
pub struct Tracks {
    pub points: Vec<TiePoint>,
    pub obs: Vec<TieObs>,
}
fn num<T: std::str::FromStr>(s: Option<&str>) -> Result<T, Error> {
    s.ok_or(Error::Invalid)?.parse().map_err(|_| Error::Invalid)
}
/// 2D-3D observations of `images.txt` and points of `points3D.txt`. When there are
/// more than `max_points`, the longest, most precise tracks are kept.
pub fn parse_tracks(
    views: &[View],
    images: &str,
    points: &str,
    max_points: usize,
) -> Result<Tracks, Error> {
    if max_points == 0
        || max_points > 2_000_000
        || images.len() > 256 << 20
        || points.len() > 512 << 20
    {
        return Err(Error::Limit);
    }
    let by_id: HashMap<u32, usize> = views.iter().enumerate().map(|(i, v)| (v.id, i)).collect();
    let mut raw = Vec::new();
    let mut lines = images
        .lines()
        .map(str::trim)
        .filter(|l| !l.starts_with('#'));
    while let Some(head) = lines.next() {
        if head.is_empty() {
            continue;
        }
        let id: u32 = num(head.split_whitespace().next())?;
        let view = *by_id.get(&id).ok_or(Error::Invalid)?;
        let mut t = lines.next().ok_or(Error::Invalid)?.split_whitespace();
        while let Some(x) = t.next() {
            let pixel = [num::<f64>(Some(x))?, num(t.next())?];
            let pid: i64 = num(t.next())?;
            if !pixel.iter().all(|v| v.is_finite()) || pid < -1 {
                return Err(Error::Invalid);
            }
            if pid >= 0 {
                raw.push((view, pid as u64, pixel));
            }
        }
        if raw.len() > 20_000_000 {
            return Err(Error::Limit);
        }
    }
    let mut pts = BTreeMap::new();
    for line in points
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        let mut t = line.split_whitespace();
        let id: u64 = num(t.next())?;
        let xyz = [num::<f64>(t.next())?, num(t.next())?, num(t.next())?];
        let rgb = [num::<u8>(t.next())?, num(t.next())?, num(t.next())?];
        let err: f64 = num(t.next())?;
        let track = t.count() / 2;
        if !xyz.iter().all(|v| v.is_finite())
            || !err.is_finite()
            || pts.insert(id, (xyz, rgb, err, track)).is_some()
        {
            return Err(Error::Invalid);
        }
        if pts.len() > 5_000_000 {
            return Err(Error::Limit);
        }
    }
    let mut ids: Vec<_> = pts.iter().map(|(id, p)| (*id, p.3, p.2)).collect();
    ids.sort_by(|a, b| b.1.cmp(&a.1).then(a.2.total_cmp(&b.2)).then(a.0.cmp(&b.0)));
    ids.truncate(max_points);
    let mut index = HashMap::with_capacity(ids.len());
    let mut out = Tracks::default();
    for (id, _, _) in &ids {
        let (xyz, rgb, _, _) = pts[id];
        index.insert(*id, out.points.len());
        out.points.push(TiePoint { xyz, rgb });
    }
    let mut seen = std::collections::HashSet::new();
    for (view, pid, pixel) in raw {
        if let Some(&point) = index.get(&pid) {
            if seen.insert((view, point)) {
                out.obs.push(TieObs { view, point, pixel });
            }
        }
    }
    Ok(out)
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Control,
    Checkpoint,
}
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mark {
    pub view_id: u32,
    pub pixel: [f64; 2],
    pub sigma_px: f64,
}
/// Surveyed point in `Settings::gcp_crs`; marks are on the undistorted model images.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gcp {
    pub id: String,
    pub role: Role,
    pub target: [f64; 3],
    pub sigma_xy_m: f64,
    pub sigma_z_m: f64,
    pub marks: Vec<Mark>,
}
/// Camera position from metadata or PPK: WGS 84 geographic plus height kind.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraPrior {
    pub name: String,
    pub prior: PositionPrior,
    pub height: Height,
}
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub gcp_crs: Crs,
    pub output_crs: Crs,
    /// Estimated intrinsics: f, cx, cy, k1, k2, k3, p1, p2.
    pub free: [bool; opt::K],
    pub camera_priors: bool,
    pub tie_sigma_px: f64,
    pub max_iterations: u32,
    pub max_points: usize,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Accuracy {
    pub count: usize,
    /// Per-axis RMSE (x/east, y/north, z/height), metres.
    pub rmse_m: [f64; 3],
    pub rmse_xy_m: f64,
    pub rmse_3d_m: f64,
    pub max_3d_m: f64,
}
impl Accuracy {
    fn of(d: &[[f64; 3]]) -> Self {
        if d.is_empty() {
            return Self::default();
        }
        let n = d.len() as f64;
        let rmse_m: [f64; 3] =
            std::array::from_fn(|i| (d.iter().map(|v| v[i] * v[i]).sum::<f64>() / n).sqrt());
        Self {
            count: d.len(),
            rmse_m,
            rmse_xy_m: rmse_m[0].hypot(rmse_m[1]),
            rmse_3d_m: rmse_m[0].hypot(rmse_m[1]).hypot(rmse_m[2]),
            max_3d_m: d
                .iter()
                .map(|v| v[0].hypot(v[1]).hypot(v[2]))
                .fold(0., f64::max),
        }
    }
}
/// Residual of one GCP: estimated minus surveyed, in the GCP CRS axes (projected
/// CRS) or local east/north/up metres (geographic CRS).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GcpResidual {
    pub id: String,
    pub role: Role,
    pub images: usize,
    pub delta_m: Option<[f64; 3]>,
    pub distance_m: Option<f64>,
    pub reprojection_rmse_px: Option<f64>,
    pub estimated: Option<[f64; 3]>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Calibration {
    pub width: u32,
    pub height: u32,
    pub images: usize,
    pub intrinsics: Intrinsics,
}
/// Plain serializable result, written as `report.json` next to the updated model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub schema: String,
    pub gcp_crs: Crs,
    pub output_crs: Crs,
    pub frame: Frame,
    pub geoid_sha256: Option<String>,
    pub cameras: usize,
    pub cameras_dropped: Vec<String>,
    pub tie_points: usize,
    pub tie_observations: usize,
    pub iterations: u32,
    pub initial_cost: f64,
    pub final_cost: f64,
    pub reprojection_rmse_px: f64,
    pub control: Accuracy,
    pub check: Accuracy,
    /// Adjusted minus prior camera centres, local east/north/up. Z and 3D are over
    /// the `camera_prior_z` cameras whose prior constrained the height.
    pub camera_prior: Accuracy,
    /// Cameras whose prior constrained Z (0 in receipts written before this field).
    #[serde(default)]
    pub camera_prior_z: usize,
    pub gcps: Vec<GcpResidual>,
    pub intrinsics: Vec<Calibration>,
    pub warnings: Vec<String>,
}
pub const MANIFEST_SCHEMA: &str = "openvietgis.photo.georef-manifest.v1";
/// `georef.json` beside the optimized model: the model is in local east/north/up
/// metres of `frame`; products convert with `frame.from_local(output_crs, ..)`
/// (plus the geoid grid when `vertical` differs from the frame height kind).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub schema: String,
    pub frame: Frame,
    pub output_crs: Crs,
    pub horizontal_datum: Datum,
    pub vertical: Height,
    pub geoid_sha256: Option<String>,
}
impl Report {
    pub fn manifest(&self) -> Manifest {
        Manifest {
            schema: MANIFEST_SCHEMA.to_owned(),
            frame: self.frame,
            output_crs: self.output_crs,
            horizontal_datum: self.output_crs.datum().unwrap_or(self.frame.datum),
            vertical: self.output_crs.height,
            geoid_sha256: self.geoid_sha256.clone(),
        }
    }
}
pub struct Output {
    pub report: Report,
    pub cameras_txt: String,
    pub images_txt: String,
    pub points_txt: String,
}
fn valid_settings(s: &Settings) -> Result<(), Error> {
    s.gcp_crs.kind()?;
    s.output_crs.kind()?;
    // Ranges reject NaN and infinities.
    let ok = (0.05..=20.).contains(&s.tie_sigma_px)
        && (1..=100).contains(&s.max_iterations)
        && (1000..=2_000_000).contains(&s.max_points)
        && s.output_crs.projected()?;
    if !ok {
        return Err(Error::Invalid);
    }
    Ok(())
}
fn valid_gcp(g: &Gcp) -> bool {
    super::valid_id(&g.id)
        && g.target.iter().all(|v| v.is_finite())
        && [g.sigma_xy_m, g.sigma_z_m]
            .iter()
            .all(|s| s.is_finite() && (0.001..=100.).contains(s))
        && g.marks.len() <= 256
        && g.marks.iter().all(|m| {
            m.pixel.iter().all(|v| v.is_finite() && *v >= 0.)
                && m.sigma_px.is_finite()
                && (0.05..=20.).contains(&m.sigma_px)
        })
}
/// Frame on the GCP datum (or WGS 84 for prior-only blocks); ellipsoidal when a
/// geoid grid is given, otherwise the height kind of the anchoring data.
fn frame(gcps: &[Gcp], priors: &[&CameraPrior], s: &Settings, geoid: bool) -> Result<Frame, Error> {
    let controls: Vec<_> = gcps.iter().filter(|g| g.role == Role::Control).collect();
    let (datum, kind, pts) = if !controls.is_empty() {
        let p = controls
            .iter()
            .map(|g| geodesy::to_geodetic(s.gcp_crs, g.target))
            .collect::<Result<Vec<_>, _>>()?;
        (s.gcp_crs.datum()?, s.gcp_crs.height, p)
    } else if !priors.is_empty() {
        let p = priors
            .iter()
            .map(|c| [c.prior.lon, c.prior.lat, c.prior.altitude_m.unwrap_or(0.)])
            .collect();
        (Datum::Wgs84, priors[0].height, p)
    } else {
        return Err(Error::Unanchored);
    };
    let n = pts.len() as f64;
    Ok(Frame {
        datum,
        height: if geoid { Height::Ellipsoidal } else { kind },
        origin: std::array::from_fn(|i| pts.iter().map(|p| p[i]).sum::<f64>() / n),
    })
}
/// Prior centre in the frame. Heights of another kind without a grid, or missing
/// altitudes, leave Z unconstrained; datum-shifted priors carry EPSG:6960 sigma.
fn local_prior(f: &Frame, c: &CameraPrior, g: Option<&Grid>) -> Result<(opt::Prior, bool), Error> {
    let p = c.prior;
    let crs = Crs {
        epsg: 4326,
        height: c.height,
    };
    let shifted_sigma = |s: f64, shifted: bool| {
        if shifted {
            s.hypot(geodesy::EPSG_6960_SIGMA_M)
        } else {
            s
        }
    };
    let z_known = p.altitude_m.is_some();
    match f.to_local(crs, [p.lon, p.lat, p.altitude_m.unwrap_or(f.origin[2])], g) {
        Ok((xyz, sh)) if z_known => Ok((
            opt::Prior {
                xyz,
                sigma: p.sigma_m.map(|s| shifted_sigma(s, sh)),
            },
            true,
        )),
        Ok(_) | Err(geodesy::Error::Grid) => {
            let crs = Crs {
                epsg: 4326,
                height: f.height,
            };
            let (xyz, sh) = f.to_local(crs, [p.lon, p.lat, f.origin[2]], g)?;
            let s = p.sigma_m.map(|s| shifted_sigma(s, sh));
            Ok((
                opt::Prior {
                    xyz,
                    sigma: [s[0], s[1], f64::INFINITY],
                },
                false,
            ))
        }
        Err(e) => Err(e.into()),
    }
}
fn transform(a: &Alignment, x: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| {
        a.offset[i] + a.scale * (0..3).map(|j| a.rotation[i][j] * x[j]).sum::<f64>()
    })
}
fn inverse(a: &Alignment, y: [f64; 3]) -> [f64; 3] {
    let d: [f64; 3] = std::array::from_fn(|i| y[i] - a.offset[i]);
    std::array::from_fn(|j| (0..3).map(|i| a.rotation[i][j] * d[i]).sum::<f64>() / a.scale)
}
fn triangulate_model(views: &HashMap<u32, &View>, marks: &[Mark]) -> Option<[f64; 3]> {
    let obs: Vec<_> = marks
        .iter()
        .filter_map(|m| {
            views.get(&m.view_id).map(|v| gcp::Observation {
                camera_id: m.view_id,
                camera: v.camera,
                pixel: m.pixel,
                sigma_px: m.sigma_px,
            })
        })
        .collect();
    let p = gcp::Policy {
        min_views: 2,
        min_angle_deg: 0.5,
        max_error_px: 10.,
        max_hypotheses: 64,
    };
    gcp::triangulate(&obs, p).ok().map(|r| r.xyz)
}
/// Model-to-frame similarity from control GCPs (preferred) or camera priors.
fn initial_alignment(
    views: &[View],
    controls: &[(&Gcp, [f64; 3])],
    priors: &[(usize, opt::Prior)],
) -> Result<Alignment, Error> {
    let by_id: HashMap<u32, &View> = views.iter().map(|v| (v.id, v)).collect();
    let pairs: Vec<Control> = controls
        .iter()
        .filter_map(|(g, t)| {
            triangulate_model(&by_id, &g.marks).map(|local| Control {
                local,
                target: *t,
                weight: g.sigma_xy_m.powi(-2),
            })
        })
        .collect();
    if pairs.len() >= 3 {
        if let Ok(a) = alignment3d::fit(&pairs) {
            return Ok(a);
        }
    }
    let pairs: Vec<Control> = priors
        .iter()
        .map(|(i, p)| Control {
            local: views[*i].camera.center,
            target: p.xyz,
            weight: p.sigma[0].powi(-2),
        })
        .collect();
    if pairs.len() >= 3 {
        return alignment3d::fit(&pairs).map_err(|_| Error::Unanchored);
    }
    Err(Error::Unanchored)
}
/// Model-to-frame alignment for mark suggestions, from the same rules as the job.
pub fn model_alignment(
    views: &[View],
    gcps: &[Gcp],
    priors: &[CameraPrior],
    s: &Settings,
    g: Option<&Grid>,
) -> Result<(Frame, Alignment), Error> {
    let by_name: HashMap<&str, &CameraPrior> =
        priors.iter().map(|p| (p.name.as_str(), p)).collect();
    let used: Vec<&CameraPrior> = views
        .iter()
        .filter_map(|v| by_name.get(v.name.as_str()).copied())
        .collect();
    let f = frame(gcps, &used, s, g.is_some())?;
    let controls: Vec<_> = gcps
        .iter()
        .filter(|c| c.role == Role::Control)
        .map(|c| Ok((c, f.to_local(s.gcp_crs, c.target, g)?.0)))
        .collect::<Result<_, Error>>()?;
    let pri: Vec<_> = views
        .iter()
        .enumerate()
        .filter_map(|(i, v)| {
            by_name
                .get(v.name.as_str())
                .and_then(|c| local_prior(&f, c, g).ok())
                .map(|p| (i, p.0))
        })
        .collect();
    Ok((f, initial_alignment(views, &controls, &pri)?))
}
/// Pixels where a GCP should appear: triangulated from two or more marks, else
/// from its surveyed position mapped into the model. In-frame, in-front only.
pub fn suggest(
    views: &[View],
    marks: &[Mark],
    model_point: Option<[f64; 3]>,
) -> Vec<(u32, [f64; 2])> {
    let by_id: HashMap<u32, &View> = views.iter().map(|v| (v.id, v)).collect();
    let Some(x) = (if marks.len() >= 2 {
        triangulate_model(&by_id, marks)
    } else {
        None
    })
    .or(model_point) else {
        return Vec::new();
    };
    views
        .iter()
        .filter(|v| !marks.iter().any(|m| m.view_id == v.id))
        .filter_map(|v| {
            let c = v.camera;
            let d: [f64; 3] = std::array::from_fn(|i| x[i] - c.center[i]);
            let p = c
                .world_to_camera
                .map(|r| r[0] * d[0] + r[1] * d[1] + r[2] * d[2]);
            let uv = [c.fx * p[0] / p[2] + c.cx, c.fy * p[1] / p[2] + c.cy];
            (p[2] > 1e-9
                && uv[0] >= 0.
                && uv[1] >= 0.
                && uv[0] < f64::from(v.width)
                && uv[1] < f64::from(v.height))
            .then_some((v.id, uv))
        })
        .collect()
}
pub fn model_point(
    f: &Frame,
    a: &Alignment,
    crs: Crs,
    target: [f64; 3],
    g: Option<&Grid>,
) -> Result<[f64; 3], Error> {
    Ok(inverse(a, f.to_local(crs, target, g)?.0))
}
fn quaternion(r: &[[f64; 3]; 3]) -> [f64; 4] {
    let t = r[0][0] + r[1][1] + r[2][2];
    let q = if t > 0. {
        let s = (t + 1.).sqrt() * 2.;
        [
            s / 4.,
            (r[2][1] - r[1][2]) / s,
            (r[0][2] - r[2][0]) / s,
            (r[1][0] - r[0][1]) / s,
        ]
    } else if r[0][0] > r[1][1] && r[0][0] > r[2][2] {
        let s = (1. + r[0][0] - r[1][1] - r[2][2]).sqrt() * 2.;
        [
            (r[2][1] - r[1][2]) / s,
            s / 4.,
            (r[0][1] + r[1][0]) / s,
            (r[0][2] + r[2][0]) / s,
        ]
    } else if r[1][1] > r[2][2] {
        let s = (1. + r[1][1] - r[0][0] - r[2][2]).sqrt() * 2.;
        [
            (r[0][2] - r[2][0]) / s,
            (r[0][1] + r[1][0]) / s,
            s / 4.,
            (r[1][2] + r[2][1]) / s,
        ]
    } else {
        let s = (1. + r[2][2] - r[0][0] - r[1][1]).sqrt() * 2.;
        [
            (r[1][0] - r[0][1]) / s,
            (r[0][2] + r[2][0]) / s,
            (r[1][2] + r[2][1]) / s,
            s / 4.,
        ]
    };
    let n = q.iter().map(|v| v * v).sum::<f64>().sqrt();
    q.map(|v| v / n)
}
/// Residual of an estimate in GCP CRS axes (projected) or local ENU (geographic).
fn residual(
    f: &Frame,
    s: &Settings,
    g: Option<&Grid>,
    est: [f64; 3],
    gcp: &Gcp,
    target_local: [f64; 3],
) -> Result<([f64; 3], [f64; 3]), Error> {
    let in_crs = f.from_local(s.gcp_crs, est, g)?;
    let d = if s.gcp_crs.projected()? {
        std::array::from_fn(|i| in_crs[i] - gcp.target[i])
    } else {
        std::array::from_fn(|i| est[i] - target_local[i])
    };
    Ok((d, in_crs))
}
/// Intrinsics groups over the kept views: (width, height, member views, seed).
/// Estimated intrinsics are shared per physical camera: image size plus the EXIF
/// identity (make, model, focal length), or the size alone without EXIF. Another
/// lens or zoom at the same size stays apart, while COLMAP's default of one camera
/// per image still gives one group per drone camera. Fixed intrinsics keep each
/// COLMAP camera's own values. Each group is seeded from its members' mean.
fn intrinsics_groups(
    views: &[View],
    kept: &[usize],
    sensors: &HashMap<String, Sensor>,
    free: bool,
) -> Vec<(u32, u32, Vec<usize>, Intrinsics)> {
    let mut groups: Vec<(u32, u32, Vec<usize>)> = Vec::new();
    let mut group_of = HashMap::new();
    for &i in kept {
        let (v, c) = (&views[i], views[i].camera);
        let key = if free {
            let sensor = sensors.get(&v.name).cloned().unwrap_or_default();
            (v.width, v.height, sensor, [0; 4])
        } else {
            let bits = [c.fx, c.fy, c.cx, c.cy].map(f64::to_bits);
            (v.width, v.height, Sensor::default(), bits)
        };
        let g = *group_of.entry(key).or_insert_with(|| {
            groups.push((v.width, v.height, Vec::new()));
            groups.len() - 1
        });
        groups[g].2.push(i);
    }
    groups
        .into_iter()
        .map(|(w, h, m)| {
            let n = m.len() as f64;
            let mean = |f: &dyn Fn(&View) -> f64| m.iter().map(|&i| f(&views[i])).sum::<f64>() / n;
            let seed = Intrinsics::pinhole(
                mean(&|v| v.camera.fx),
                mean(&|v| v.camera.fx) * mean(&|v| v.camera.fy / v.camera.fx),
                mean(&|v| v.camera.cx),
                mean(&|v| v.camera.cy),
            );
            (w, h, m, seed)
        })
        .collect()
}
pub fn run(
    views: &[View],
    tracks: &Tracks,
    gcps: &[Gcp],
    priors: &[CameraPrior],
    sensors: &HashMap<String, Sensor>,
    s: &Settings,
    geoid: Option<(&Grid, &str)>,
    max_work_bytes: u64,
    mut cancelled: impl FnMut() -> bool,
) -> Result<Output, Error> {
    valid_settings(s)?;
    let g = geoid.map(|v| v.0);
    if views.len() < 2 || views.len() > 10_000 || gcps.len() > 1024 || priors.len() > 100_000 {
        return Err(Error::Limit);
    }
    let mut ids = std::collections::BTreeSet::new();
    if !gcps
        .iter()
        .all(|c| valid_gcp(c) && ids.insert(c.id.as_str()))
        || tracks
            .obs
            .iter()
            .any(|o| o.view >= views.len() || o.point >= tracks.points.len())
    {
        return Err(Error::Invalid);
    }
    let mut warnings = Vec::new();
    let by_name: HashMap<&str, &CameraPrior> = if s.camera_priors {
        priors.iter().map(|p| (p.name.as_str(), p)).collect()
    } else {
        HashMap::new()
    };
    let used: Vec<&CameraPrior> = views
        .iter()
        .filter_map(|v| by_name.get(v.name.as_str()).copied())
        .collect();
    let f = frame(gcps, &used, s, g.is_some())?;
    // Products must be expressible: output height kind needs a grid when it differs.
    f.from_local(s.output_crs, [0.; 3], g)
        .map_err(|_| Error::Crs)?;
    if s.output_crs.datum()? != f.datum {
        warnings.push("OUTPUT_DATUM_SHIFT_EPSG_6960".to_owned());
    }
    let targets: Vec<[f64; 3]> = gcps
        .iter()
        .map(|c| Ok(f.to_local(s.gcp_crs, c.target, g)?.0))
        .collect::<Result<_, Error>>()?;
    if gcps.iter().any(|c| c.role == Role::Checkpoint) && s.gcp_crs.datum()? != f.datum {
        warnings.push("CHECK_DATUM_SHIFT_EPSG_6960".to_owned());
    }
    let mut pri = Vec::new();
    let mut z_dropped = 0usize;
    for (i, v) in views.iter().enumerate() {
        if let Some(c) = by_name.get(v.name.as_str()) {
            let (p, z) = local_prior(&f, c, g)?;
            z_dropped += usize::from(!z);
            pri.push((i, p));
        }
    }
    if z_dropped > 0 {
        warnings.push(format!("CAMERA_Z_PRIOR_DROPPED:{z_dropped}"));
    }
    let controls: Vec<_> = gcps
        .iter()
        .zip(&targets)
        .filter(|(c, _)| c.role == Role::Control)
        .map(|(c, t)| (c, *t))
        .collect();
    let a = initial_alignment(views, &controls, &pri)?;
    if cancelled() {
        return Err(Error::Cancelled);
    }
    let prior_of: HashMap<usize, opt::Prior> = pri.iter().copied().collect();
    // Cameras the adjustment can determine: at least 6 observations of usable points
    // (tie points seen by two kept cameras, control marks). Dropping a camera can
    // leave its tie points single-view and starve another camera: repeat until stable.
    let by_id: HashMap<u32, usize> = views.iter().enumerate().map(|(i, v)| (v.id, i)).collect();
    let mut marked = vec![0usize; views.len()];
    for (c, _) in &controls {
        for m in &c.marks {
            if let Some(&i) = by_id.get(&m.view_id) {
                marked[i] += 1;
            }
        }
    }
    let mut keep = vec![true; views.len()];
    let per_point = loop {
        if cancelled() {
            return Err(Error::Cancelled);
        }
        let mut per_point = vec![0usize; tracks.points.len()];
        tracks
            .obs
            .iter()
            .filter(|o| keep[o.view])
            .for_each(|o| per_point[o.point] += 1);
        let mut count = marked.clone();
        tracks
            .obs
            .iter()
            .filter(|o| keep[o.view] && per_point[o.point] >= 2)
            .for_each(|o| count[o.view] += 1);
        let starved: Vec<usize> = (0..views.len())
            .filter(|&i| keep[i] && count[i] < 6)
            .collect();
        if starved.is_empty() {
            break per_point;
        }
        starved.into_iter().for_each(|i| keep[i] = false);
    };
    let kept: Vec<usize> = (0..views.len()).filter(|&i| keep[i]).collect();
    let cameras_dropped: Vec<String> = (0..views.len())
        .filter(|&i| !keep[i])
        .map(|i| views[i].name.clone())
        .collect();
    let groups = intrinsics_groups(views, &kept, sensors, s.free.iter().any(|v| *v));
    let mut cam_group = vec![usize::MAX; views.len()];
    for (g, (_, _, m, _)) in groups.iter().enumerate() {
        m.iter().for_each(|&i| cam_group[i] = g);
    }
    let mut intr: Vec<Intrinsics> = groups.iter().map(|g| g.3).collect();
    let mut slot = vec![usize::MAX; views.len()];
    kept.iter().enumerate().for_each(|(k, &i)| slot[i] = k);
    let mut poses: Vec<opt::Pose> = kept
        .iter()
        .map(|&i| {
            let c = views[i].camera;
            opt::Pose {
                rotation: std::array::from_fn(|r| {
                    std::array::from_fn(|q| {
                        (0..3)
                            .map(|k| c.world_to_camera[r][k] * a.rotation[q][k])
                            .sum()
                    })
                }),
                center: transform(&a, c.center),
                group: cam_group[i],
                prior: prior_of.get(&i).copied(),
            }
        })
        .collect();
    // Tie points seen by at least two kept cameras.
    let mut pslot = vec![usize::MAX; tracks.points.len()];
    let mut points = Vec::new();
    let mut tie_points = Vec::new();
    for (i, p) in tracks.points.iter().enumerate() {
        if per_point[i] >= 2 {
            pslot[i] = points.len();
            points.push(opt::Point {
                xyz: transform(&a, p.xyz),
                prior: None,
            });
            tie_points.push(i);
        }
    }
    let mut obs: Vec<opt::Observation> = tracks
        .obs
        .iter()
        .filter(|o| slot[o.view] != usize::MAX && pslot[o.point] != usize::MAX)
        .map(|o| opt::Observation {
            camera: slot[o.view],
            point: pslot[o.point],
            pixel: o.pixel,
            sigma_px: s.tie_sigma_px,
        })
        .collect();
    let tie_observations = obs.len();
    let model_views: HashMap<u32, &View> = views.iter().map(|v| (v.id, v)).collect();
    let mut control_point = Vec::new();
    for (c, t) in &controls {
        let marks: Vec<_> = c
            .marks
            .iter()
            .filter(|m| {
                by_id
                    .get(&m.view_id)
                    .is_some_and(|&i| slot[i] != usize::MAX)
            })
            .collect();
        if marks.is_empty() {
            control_point.push(None);
            continue;
        }
        let start = triangulate_model(&model_views, &c.marks).map_or(*t, |x| transform(&a, x));
        control_point.push(Some(points.len()));
        for m in marks {
            obs.push(opt::Observation {
                camera: slot[by_id[&m.view_id]],
                point: points.len(),
                pixel: m.pixel,
                sigma_px: m.sigma_px,
            });
        }
        points.push(opt::Point {
            xyz: start,
            prior: Some(opt::Prior {
                xyz: *t,
                sigma: [c.sigma_xy_m, c.sigma_xy_m, c.sigma_z_m],
            }),
        });
    }
    let policy = opt::Policy {
        max_iterations: s.max_iterations,
        huber: 3.,
        free: s.free,
        pcg_iterations: 400,
        pcg_tolerance: 1e-6,
        max_work_bytes,
    };
    let r = opt::optimize(
        &mut intr,
        &mut poses,
        &mut points,
        &obs,
        policy,
        &mut cancelled,
    )
    .map_err(|e| match e {
        opt::Error::Cancelled => Error::Cancelled,
        opt::Error::Limit => Error::Limit,
        opt::Error::Unanchored => Error::Unanchored,
        opt::Error::Invalid => Error::Invalid,
        opt::Error::NonConverged => Error::Solver,
    })?;
    let px = opt::residuals_px(&intr, &poses, &points, &obs).ok_or(Error::Solver)?;
    let rms = |v: &[f64]| (v.iter().map(|x| x * x).sum::<f64>() / v.len().max(1) as f64).sqrt();
    // GCP residuals: controls from the adjustment, checks re-triangulated.
    let mut residuals = Vec::new();
    let (mut dc, mut dk) = (Vec::new(), Vec::new());
    let mut controls_iter = control_point.iter();
    for (c, t) in gcps.iter().zip(&targets) {
        let marks: Vec<(usize, [f64; 2])> = c
            .marks
            .iter()
            .filter_map(|m| {
                by_id
                    .get(&m.view_id)
                    .filter(|&&i| slot[i] != usize::MAX)
                    .map(|&i| (slot[i], m.pixel))
            })
            .collect();
        let est = match c.role {
            Role::Control => controls_iter.next().copied().flatten().map(|p| {
                let e: Vec<f64> = obs
                    .iter()
                    .zip(&px)
                    .filter(|(o, _)| o.point == p)
                    .map(|(_, v)| *v)
                    .collect();
                (points[p].xyz, rms(&e))
            }),
            Role::Checkpoint => opt::triangulate(&intr, &poses, &marks),
        };
        let mut row = GcpResidual {
            id: c.id.clone(),
            role: c.role,
            images: marks.len(),
            delta_m: None,
            distance_m: None,
            reprojection_rmse_px: None,
            estimated: None,
        };
        if let Some((x, e)) = est {
            let (d, in_crs) = residual(&f, s, g, x, c, *t)?;
            if c.role == Role::Control {
                dc.push(d)
            } else {
                dk.push(d)
            }
            row = GcpResidual {
                delta_m: Some(d),
                distance_m: Some(d[0].hypot(d[1]).hypot(d[2])),
                reprojection_rmse_px: Some(e),
                estimated: Some(in_crs),
                ..row
            };
        }
        residuals.push(row);
    }
    let dp: Vec<[f64; 3]> = poses
        .iter()
        .filter_map(|c| {
            c.prior.map(|p| {
                std::array::from_fn(|i| {
                    if p.sigma[i].is_finite() {
                        c.center[i] - p.xyz[i]
                    } else {
                        0.
                    }
                })
            })
        })
        .collect();
    // dp holds 0 for an unconstrained height: Z and 3D come from the constrained priors only.
    let dz: Vec<[f64; 3]> = poses
        .iter()
        .filter_map(|c| {
            c.prior
                .filter(|p| p.sigma[2].is_finite())
                .map(|p| [0., 0., c.center[2] - p.xyz[2]])
        })
        .collect();
    let mut camera_prior = Accuracy::of(&dp);
    camera_prior.rmse_m[2] = Accuracy::of(&dz).rmse_m[2];
    camera_prior.rmse_3d_m = camera_prior.rmse_xy_m.hypot(camera_prior.rmse_m[2]);
    // Updated COLMAP text model in the local frame.
    let mut cameras_txt =
        String::from("# OpenVietGIS georeferenced model: local ENU metres, frame in report.json\n");
    for (i, (w, h, _, _)) in groups.iter().enumerate() {
        let k = intr[i];
        let fy = k.f * k.aspect;
        let line = if k.k == [0.; 3] && k.p == [0.; 2] {
            format!("{} PINHOLE {w} {h} {} {fy} {} {}\n", i + 1, k.f, k.cx, k.cy)
        } else if k.k[2] == 0. {
            format!(
                "{} OPENCV {w} {h} {} {fy} {} {} {} {} {} {}\n",
                i + 1,
                k.f,
                k.cx,
                k.cy,
                k.k[0],
                k.k[1],
                k.p[0],
                k.p[1]
            )
        } else {
            format!(
                "{} FULL_OPENCV {w} {h} {} {fy} {} {} {} {} {} {} {} 0 0 0\n",
                i + 1,
                k.f,
                k.cx,
                k.cy,
                k.k[0],
                k.k[1],
                k.p[0],
                k.p[1],
                k.k[2]
            )
        };
        cameras_txt.push_str(&line);
    }
    // Pinhole consumers (`colmap_model::parse`) refuse this model; `parse_distorted` reads it.
    if intr.iter().any(|k| k.k != [0.; 3] || k.p != [0.; 2]) {
        warnings.push("MODEL_DISTORTION_OPENCV".to_owned());
    }
    let mut per_image: Vec<Vec<(usize, [f64; 2])>> = vec![Vec::new(); poses.len()];
    let mut tracks_out: Vec<Vec<(u32, usize)>> = vec![Vec::new(); tie_points.len()];
    let mut point_err = vec![(0., 0usize); tie_points.len()];
    for (o, e) in obs[..tie_observations].iter().zip(&px) {
        tracks_out[o.point].push((views[kept[o.camera]].id, per_image[o.camera].len()));
        per_image[o.camera].push((o.point, o.pixel));
        point_err[o.point].0 += e;
        point_err[o.point].1 += 1;
    }
    let mut images_txt = String::new();
    for (k, c) in poses.iter().enumerate() {
        if k % 1024 == 0 && cancelled() {
            return Err(Error::Cancelled);
        }
        let q = quaternion(&c.rotation);
        let t: [f64; 3] =
            std::array::from_fn(|i| -(0..3).map(|j| c.rotation[i][j] * c.center[j]).sum::<f64>());
        let v = &views[kept[k]];
        images_txt.push_str(&format!(
            "{} {} {} {} {} {} {} {} {} {}\n",
            v.id,
            q[0],
            q[1],
            q[2],
            q[3],
            t[0],
            t[1],
            t[2],
            c.group + 1,
            v.name
        ));
        let row: Vec<String> = per_image[k]
            .iter()
            .map(|(p, uv)| format!("{} {} {}", uv[0], uv[1], p + 1))
            .collect();
        images_txt.push_str(&row.join(" "));
        images_txt.push('\n');
    }
    let mut points_txt = String::new();
    for (k, &i) in tie_points.iter().enumerate() {
        let (p, rgb) = (points[k].xyz, tracks.points[i].rgb);
        let e = point_err[k].0 / point_err[k].1.max(1) as f64;
        let track: Vec<String> = tracks_out[k]
            .iter()
            .map(|(img, idx)| format!("{img} {idx}"))
            .collect();
        points_txt.push_str(&format!(
            "{} {} {} {} {} {} {} {e} {}\n",
            k + 1,
            p[0],
            p[1],
            p[2],
            rgb[0],
            rgb[1],
            rgb[2],
            track.join(" ")
        ));
    }
    let report = Report {
        schema: REPORT_SCHEMA.to_owned(),
        gcp_crs: s.gcp_crs,
        output_crs: s.output_crs,
        frame: f,
        geoid_sha256: geoid.map(|v| v.1.to_owned()),
        cameras: poses.len(),
        cameras_dropped,
        tie_points: tie_points.len(),
        tie_observations,
        iterations: r.iterations,
        initial_cost: r.initial_cost,
        final_cost: r.final_cost,
        reprojection_rmse_px: rms(&px[..tie_observations]),
        control: Accuracy::of(&dc),
        check: Accuracy::of(&dk),
        camera_prior,
        camera_prior_z: dz.len(),
        gcps: residuals,
        intrinsics: groups
            .iter()
            .zip(&intr)
            .map(|((w, h, m, _), k)| Calibration {
                width: *w,
                height: *h,
                images: m.len(),
                intrinsics: *k,
            })
            .collect(),
        warnings,
    };
    Ok(Output {
        report,
        cameras_txt,
        images_txt,
        points_txt,
    })
}
#[cfg(test)]
pub(crate) mod tests {
    use super::super::{camera_opt::tests::*, colmap_model, ortho::Camera, xmp::PositionClass};
    use super::*;
    /// The synthetic survey as an undistorted COLMAP model in an arbitrary local
    /// frame (rotated, scaled, shifted), with GCPs surveyed in VN-2000 zone 5897.
    pub(crate) fn colmap_case(controls: usize) -> (Vec<View>, Tracks, Vec<Gcp>, Frame, Survey) {
        let s = survey(41, 14, 0.02);
        let k = Intrinsics {
            k: [0.; 3],
            p: [0.; 2],
            ..truth_intrinsics()
        };
        let (pts, obs) = observe(
            &k,
            &s.truth_poses,
            &s.truth_points,
            0.5,
            2,
            &mut Rng::new(5),
        );
        let local = Alignment {
            scale: 0.37,
            rotation: super::super::bundle::rotation([0.3, -0.2, 1.1]),
            offset: [3., -7., 11.],
        };
        let views: Vec<View> = s
            .truth_poses
            .iter()
            .enumerate()
            .map(|(i, c)| View {
                id: i as u32 + 1,
                name: format!("image_{:06}.jpg", i + 1),
                width: 4000,
                height: 3000,
                camera: Camera {
                    world_to_camera: std::array::from_fn(|r| {
                        std::array::from_fn(|q| {
                            (0..3)
                                .map(|m| c.rotation[r][m] * local.rotation[q][m])
                                .sum()
                        })
                    }),
                    center: transform(&local, c.center),
                    fx: k.f,
                    fy: k.f,
                    cx: k.cx,
                    cy: k.cy,
                },
            })
            .collect();
        let tracks = Tracks {
            points: pts
                .iter()
                .map(|p| TiePoint {
                    xyz: transform(&local, *p),
                    rgb: [9, 8, 7],
                })
                .collect(),
            obs: obs
                .iter()
                .map(|o| TieObs {
                    view: o.camera,
                    point: o.point,
                    pixel: o.pixel,
                })
                .collect(),
        };
        let f = Frame {
            datum: Datum::Vn2000,
            height: Height::Orthometric,
            origin: [105.8, 21.0, 0.],
        };
        let crs = Crs {
            epsg: 5897,
            height: Height::Orthometric,
        };
        let gcps = (0..s.gcp_truth.len())
            .map(|i| {
                // Same pinhole marks as the tie observations use (no distortion here).
                let (_, o) = observe(
                    &k,
                    &s.truth_poses,
                    &[s.gcp_truth[i]],
                    0.5,
                    3,
                    &mut Rng::new(100 + i as u64),
                );
                Gcp {
                    id: format!("G{i}"),
                    role: if i < controls {
                        Role::Control
                    } else {
                        Role::Checkpoint
                    },
                    target: f.from_local(crs, s.gcp_surveyed[i], None).unwrap(),
                    sigma_xy_m: 0.02,
                    sigma_z_m: 0.02,
                    marks: o
                        .iter()
                        .map(|o| Mark {
                            view_id: o.camera as u32 + 1,
                            pixel: o.pixel,
                            sigma_px: 0.5,
                        })
                        .collect(),
                }
            })
            .collect();
        (views, tracks, gcps, f, s)
    }
    pub(crate) fn settings() -> Settings {
        let c = Crs {
            epsg: 5897,
            height: Height::Orthometric,
        };
        Settings {
            gcp_crs: c,
            output_crs: c,
            free: [false; opt::K],
            camera_priors: true,
            tie_sigma_px: 0.5,
            max_iterations: 50,
            max_points: 100_000,
        }
    }
    #[test]
    fn vn2000_gcp_job_reports_checks_and_writes_model() {
        let (views, tracks, gcps, _, _) = colmap_case(5);
        let out = run(
            &views,
            &tracks,
            &gcps,
            &[],
            &HashMap::new(),
            &settings(),
            None,
            1 << 30,
            || false,
        )
        .unwrap();
        let r = &out.report;
        eprintln!(
            "job: reprojection {:.3} px control {:?} check {:?}",
            r.reprojection_rmse_px, r.control.rmse_m, r.check.rmse_m
        );
        assert_eq!((r.control.count, r.check.count, r.cameras), (5, 9, 48));
        assert!(r.warnings.is_empty(), "{:?}", r.warnings);
        assert!(
            r.check.rmse_xy_m <= 0.045 && r.check.rmse_m[2] <= 0.045,
            "{:?}",
            r.check
        );
        assert!(r.reprojection_rmse_px < 0.8);
        // JSON text round trip is checked for shape; values compare through `Value` (exact f64).
        let _: Report = serde_json::from_str(&serde_json::to_string(r).unwrap()).unwrap();
        let back: Report = serde_json::from_value(serde_json::to_value(r).unwrap()).unwrap();
        assert_eq!(&back, r);
        let m = r.manifest();
        assert_eq!(
            (m.horizontal_datum, m.vertical, m.frame),
            (Datum::Vn2000, Height::Orthometric, r.frame)
        );
        // Pinhole groups stay COLMAP-readable; poses round trip through the parser.
        let parsed = colmap_model::parse(&out.cameras_txt, &out.images_txt, 100).unwrap();
        assert_eq!(parsed.len(), 48);
        let t = parse_tracks(&parsed, &out.images_txt, &out.points_txt, 1_000_000).unwrap();
        assert_eq!(
            (t.points.len(), t.obs.len()),
            (r.tie_points, r.tie_observations)
        );
        // Without control, checks or priors there is no datum.
        let only_checks: Vec<Gcp> = gcps
            .iter()
            .filter(|g| g.role == Role::Checkpoint)
            .cloned()
            .collect();
        assert_eq!(
            run(
                &views,
                &tracks,
                &only_checks,
                &[],
                &HashMap::new(),
                &settings(),
                None,
                1 << 30,
                || false
            )
            .err(),
            Some(Error::Unanchored)
        );
        assert_eq!(
            run(
                &views,
                &tracks,
                &gcps,
                &[],
                &HashMap::new(),
                &settings(),
                None,
                1 << 30,
                || true
            )
            .err(),
            Some(Error::Cancelled)
        );
    }
    #[test]
    fn estimated_distortion_model_round_trips_through_colmap_text() {
        let (views, tracks, gcps, _, _) = colmap_case(5);
        let mut s = settings();
        s.free = [false, false, false, true, true, true, true, true];
        let out = run(
            &views,
            &tracks,
            &gcps,
            &[],
            &HashMap::new(),
            &s,
            None,
            1 << 30,
            || false,
        )
        .unwrap();
        let r = &out.report;
        assert!(r.warnings.contains(&"MODEL_DISTORTION_OPENCV".to_owned()));
        assert!(out.cameras_txt.contains(" FULL_OPENCV "));
        assert_eq!(
            colmap_model::parse(&out.cameras_txt, &out.images_txt, 100).err(),
            Some(colmap_model::Error::Unsupported)
        );
        let parsed = colmap_model::parse_distorted(&out.cameras_txt, &out.images_txt, 100).unwrap();
        let k = r.intrinsics[0].intrinsics;
        assert_eq!(
            (parsed[0].1.k, parsed[0].1.p),
            ([k.k[0], k.k[1], k.k[2], 0., 0., 0.], k.p)
        );
        let v: Vec<View> = parsed.iter().map(|p| p.0.clone()).collect();
        let t = parse_tracks(&v, &out.images_txt, &out.points_txt, 1_000_000).unwrap();
        assert_eq!(t.obs.len(), r.tie_observations);
        let e: Vec<f64> = t
            .obs
            .iter()
            .map(|o| {
                let (view, d) = &parsed[o.view];
                let uv = d.project(&view.camera, t.points[o.point].xyz).unwrap();
                (uv[0] - o.pixel[0]).hypot(uv[1] - o.pixel[1])
            })
            .collect();
        let rmse = (e.iter().map(|x| x * x).sum::<f64>() / e.len() as f64).sqrt();
        // Per point: the solver's own mean pixel error, written in points3D.txt.
        let written: HashMap<[u64; 3], f64> = out
            .points_txt
            .lines()
            .map(|l| {
                let f: Vec<f64> = l
                    .split_whitespace()
                    .take(8)
                    .map(|x| x.parse().unwrap())
                    .collect();
                ([f[1].to_bits(), f[2].to_bits(), f[3].to_bits()], f[7])
            })
            .collect();
        let mut sum = vec![(0., 0.); t.points.len()];
        for (o, e) in t.obs.iter().zip(&e) {
            sum[o.point].0 += e;
            sum[o.point].1 += 1.;
        }
        let worst = t
            .points
            .iter()
            .zip(&sum)
            .map(|(p, (s, n))| (s / n - written[&p.xyz.map(f64::to_bits)]).abs())
            .fold(0f64, f64::max);
        eprintln!(
            "distortion {:?} {:?}: rmse {rmse} vs {}, worst point {worst:e} px",
            k.k, k.p, r.reprojection_rmse_px
        );
        assert!(worst < 1e-6, "{worst}");
        assert!(
            (rmse - r.reprojection_rmse_px).abs() < 1e-6,
            "{rmse} {}",
            r.reprojection_rmse_px
        );
    }
    #[test]
    fn wgs84_priors_on_vn2000_frame_are_inflated_and_suggestions_project() {
        let (views, tracks, gcps, f, s) = colmap_case(5);
        // RTK camera positions on WGS 84 with orthometric heights unknown -> Z dropped.
        let wgs = Crs {
            epsg: 4326,
            height: Height::Ellipsoidal,
        };
        let priors: Vec<CameraPrior> = s
            .truth_poses
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let g = f.from_local(wgs, c.center, None);
                // The frame is orthometric: an ellipsoidal output needs a grid.
                assert_eq!(g, Err(geodesy::Error::Grid));
                let x =
                    geodesy::datum_shift(f.local_to_ecef(c.center), Datum::Vn2000, Datum::Wgs84);
                let [lon, lat, h] = geodesy::ecef_to_geodetic(x);
                CameraPrior {
                    name: format!("image_{:06}.jpg", i + 1),
                    prior: PositionPrior {
                        lon,
                        lat,
                        altitude_m: Some(h),
                        sigma_m: [0.03; 3],
                        class: PositionClass::RtkFixed,
                    },
                    height: Height::Ellipsoidal,
                }
            })
            .collect();
        let out = run(
            &views,
            &tracks,
            &gcps,
            &priors,
            &HashMap::new(),
            &settings(),
            None,
            1 << 30,
            || false,
        )
        .unwrap();
        assert!(
            out.report
                .warnings
                .contains(&"CAMERA_Z_PRIOR_DROPPED:48".to_owned()),
            "{:?}",
            out.report.warnings
        );
        assert!(
            out.report.check.rmse_xy_m <= 0.045,
            "{:?}",
            out.report.check
        );
        // Suggestions: from surveyed coordinates through the model alignment, and
        // from two marks by triangulation, land within a few pixels of the marks.
        let (fr, a) = model_alignment(&views, &gcps, &priors, &settings(), None).unwrap();
        let g = &gcps[7];
        let x = model_point(&fr, &a, settings().gcp_crs, g.target, None).unwrap();
        for (marks, tol) in [(&[][..], 15.), (&g.marks[..2], 10.)] {
            let s = suggest(&views, marks, Some(x));
            let hits: Vec<f64> = g.marks[2..]
                .iter()
                .filter_map(|m| {
                    s.iter()
                        .find(|v| v.0 == m.view_id)
                        .map(|v| (v.1[0] - m.pixel[0]).hypot(v.1[1] - m.pixel[1]))
                })
                .collect();
            assert!(
                !hits.is_empty() && hits.iter().all(|d| *d < tol),
                "{hits:?}"
            );
        }
    }
    #[test]
    fn cameras_starved_after_point_filtering_are_dropped_not_fatal() {
        let (mut views, mut tracks, gcps, _, _) = colmap_case(5);
        // A sees five extra points (too few); B sees those five plus one shared with
        // camera 0. Raw counts keep B, but once A drops B has one usable observation.
        let v0 = views[0].clone();
        for (id, name) in [(49, "extra_a.jpg"), (50, "extra_b.jpg")] {
            views.push(View {
                id,
                name: name.into(),
                ..v0.clone()
            });
        }
        let (a, b, p) = (48, 49, tracks.points.len());
        let xyz = tracks.points[0].xyz;
        tracks
            .points
            .extend((0..6).map(|_| TiePoint { xyz, rgb: [0; 3] }));
        let o = |view, point| TieObs {
            view,
            point,
            pixel: [10., 10.],
        };
        tracks.obs.extend((0..5).map(|k| o(a, p + k)));
        tracks.obs.extend((0..6).map(|k| o(b, p + k)));
        tracks.obs.push(o(0, p + 5));
        let r = run(
            &views,
            &tracks,
            &gcps,
            &[],
            &HashMap::new(),
            &settings(),
            None,
            1 << 30,
            || false,
        )
        .unwrap()
        .report;
        assert_eq!(
            (r.cameras, r.cameras_dropped),
            (48, vec!["extra_a.jpg".to_owned(), "extra_b.jpg".to_owned()])
        );
        assert_eq!(r.intrinsics[0].images, 48);
    }
    /// A 4000 × 3000 view with its own COLMAP camera of focal `fx`.
    fn own_camera(name: String, fx: f64) -> View {
        View {
            id: 1,
            name,
            width: 4000,
            height: 3000,
            camera: Camera {
                world_to_camera: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
                center: [0.; 3],
                fx,
                fy: fx,
                cx: 2000.,
                cy: 1500.,
            },
        }
    }
    fn dji(focal_dmm: u32) -> Sensor {
        Sensor {
            make: Some("DJI".into()),
            model: Some("FC6310R".into()),
            focal_dmm: Some(focal_dmm),
            focal_35mm: None,
        }
    }
    #[test]
    fn intrinsics_group_per_exif_camera_seeded_from_its_members() {
        // Two zoom levels at one image size, each image with its own COLMAP
        // camera, and a camera that was not kept.
        let views: Vec<View> = [3000., 5000., 3002., 8000.]
            .iter()
            .enumerate()
            .map(|(i, f)| own_camera(format!("{i}.jpg"), *f))
            .collect();
        let sensors: HashMap<String, Sensor> = [88, 240, 88, 88]
            .into_iter()
            .enumerate()
            .map(|(i, f)| (format!("{i}.jpg"), dji(f)))
            .collect();
        let g = intrinsics_groups(&views, &[0, 1, 2], &sensors, true);
        assert_eq!(
            g.iter().map(|g| (g.2.clone(), g.3)).collect::<Vec<_>>(),
            [
                (
                    vec![0usize, 2],
                    Intrinsics::pinhole(3001., 3001., 2000., 1500.)
                ),
                (
                    vec![1usize],
                    Intrinsics::pinhole(5000., 5000., 2000., 1500.)
                )
            ]
        );
        // Fixed intrinsics keep each COLMAP camera's own values.
        assert_eq!(
            intrinsics_groups(&views, &[0, 1, 2], &sensors, false).len(),
            3
        );
    }
    #[test]
    fn one_intrinsics_group_for_a_colmap_camera_per_image() {
        // COLMAP's default gives every image its own refined camera; with free
        // intrinsics one drone camera stays one group (camera_opt allows 256).
        let views: Vec<View> = (0..300u32)
            .map(|i| own_camera(format!("{i}.jpg"), 3000. + f64::from(i) * 0.01))
            .collect();
        let kept: Vec<usize> = (0..views.len()).collect();
        let sensors: HashMap<String, Sensor> =
            views.iter().map(|v| (v.name.clone(), dji(88))).collect();
        let g = intrinsics_groups(&views, &kept, &sensors, true);
        assert_eq!((g.len(), g[0].2.len()), (1, 300));
        assert!((g[0].3.f - 3001.495).abs() < 1e-6, "{}", g[0].3.f);
        // Without EXIF the image size alone groups them, as before.
        assert_eq!(
            intrinsics_groups(&views, &kept, &HashMap::new(), true).len(),
            1
        );
    }
}
