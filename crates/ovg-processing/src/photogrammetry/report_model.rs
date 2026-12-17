//! SPEC 099 processing report model, filled only from recorded pipeline results.
//! `None` means the stage did not run or the value is not recorded. Never a placeholder.
use super::{
    colmap_model::Alignment,
    colmap_model::View,
    control_network, exif, flight,
    geodesy::{Crs as Crs3, Geoid, Height},
    georef, preview,
};
use ovg_spatial::transform::NATIVE_VN2000_ZONES;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{BufRead, BufReader, Read},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

pub const SCHEMA: &str = "openvietgis.photo.report.v1";
/// Same cap as the model digest reads of `points3D.txt`.
const POINTS_TEXT_CAP: u64 = 256 << 20;
const GRID_SIDE: f64 = 64.;
const GROUND_SAMPLES: usize = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Model,
    Invalid,
    Limit,
    Cancelled,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReportModel {
    pub schema: String,
    pub created_utc: String,
    pub sparse_id: String,
    pub input_sha256: String,
    pub model_sha256: String,
    pub summary: Summary,
    pub cameras: Vec<Calibration>,
    pub camera_locations: Option<CameraLocations>,
    pub control: Option<Control>,
    pub tie_points: TiePoints,
    pub parameters: Vec<Parameter>,
    pub timings: Option<Vec<Timing>>,
    pub crs: Option<Crs>,
    pub products: Option<Vec<Product>>,
    pub mesh: Option<Mesh>,
    pub overlap: Overlap,
    /// SPEC 100: the "Tối ưu camera" run behind control, CRS and calibration.
    pub optimized_id: Option<String>,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    pub images_total: u32,
    pub images_aligned: u32,
    pub images_with_gps: u32,
    pub flying_altitude_m: Option<f64>,
    /// Mean ground sampling distance of the undistorted images used for processing.
    pub gsd_m: Option<f64>,
    /// Area of overlap-grid cells that contain at least one tie point.
    pub coverage_area_m2: Option<f64>,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Calibration {
    pub id: u32,
    pub model: String,
    pub width: u64,
    pub height: u64,
    pub images: Option<u32>,
    pub params: Vec<Param>,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Param {
    pub name: String,
    pub value: f64,
    pub sigma: Option<f64>,
}
/// Root-mean-square errors in metres; an axis is `None` when it was not compared.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Rmse {
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub z: Option<f64>,
    pub xy: Option<f64>,
    pub total: Option<f64>,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CameraLocations {
    pub source: String,
    pub compared: u32,
    pub rmse_m: Rmse,
    pub errors: Vec<CameraError>,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CameraError {
    pub image: String,
    /// Estimated camera centre, project CRS.
    pub position: [f64; 3],
    /// Estimated minus prior, east/north metres.
    pub delta_m: [f64; 2],
    pub dz_m: Option<f64>,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Control {
    pub alignment_id: String,
    pub marks: Vec<Mark>,
    pub rejected_controls: Vec<String>,
    pub control_residuals: Option<Vec<Residual>>,
    pub control_rmse_m: Option<Rmse>,
    pub check_count: u32,
    pub check_xy_rmse_m: f64,
    pub check_z_rmse_m: f64,
    pub check_max_3d_m: f64,
    pub check_residuals: Option<Vec<Residual>>,
    pub check_rmse_m: Option<Rmse>,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Mark {
    pub id: String,
    pub role: String,
    pub target: [f64; 3],
    pub sigma_m: f64,
    pub images: u32,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Residual {
    pub id: String,
    /// Aligned model minus surveyed reference, east/north/up metres.
    pub delta_m: [f64; 3],
    pub distance_m: f64,
}
impl From<control_network::CheckpointResidual> for Residual {
    fn from(r: control_network::CheckpointResidual) -> Self {
        Self {
            id: r.id,
            delta_m: r.delta_m,
            distance_m: r.distance_m,
        }
    }
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TiePoints {
    pub points: u64,
    pub observations: u64,
    pub per_point: f64,
    pub per_image: f64,
    pub reprojection_mean_px: f64,
    pub reprojection_rms_px: f64,
    pub reprojection_max_px: f64,
    pub bundle_rmse_px: Option<f64>,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Parameter {
    pub stage: String,
    pub name: String,
    pub value: String,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Timing {
    pub stage: String,
    pub seconds: f64,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Crs {
    pub epsg: u16,
    pub name: String,
    pub vertical_datum: String,
    pub geoid: Option<String>,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Product {
    pub id: String,
    /// `dense_cloud`, `dsm`, `ortho_preview`; siblings add `dtm`, `ortho`, `las`.
    pub kind: String,
    /// `None`: local reconstruction frame (the dense cloud is not georeferenced).
    pub epsg: Option<u16>,
    pub vertical_datum: String,
    pub gsd_m: Option<f64>,
    pub size_px: Option<[u32; 2]>,
    /// min x, min y, max x, max y in the product CRS.
    pub extent: Option<[f64; 4]>,
    pub points: Option<u64>,
    pub bytes: Option<u64>,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Mesh {
    pub vertices: u64,
    pub faces: u64,
    pub texture_px: Option<[u32; 2]>,
}
/// Distinct images observing tie points per ground cell, row 0 at the top.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Overlap {
    /// `EPSG:<code>` when aligned, else `local` (reconstruction units, not north-up).
    pub frame: String,
    /// Minimum x and maximum y of the grid.
    pub origin: [f64; 2],
    pub cell: f64,
    pub width: u32,
    pub height: u32,
    pub counts: Vec<u16>,
    pub cameras: Vec<[f64; 2]>,
}

impl Rmse {
    /// Per-axis RMS over items; an axis missing on any item stays `None`.
    pub fn of(items: impl IntoIterator<Item = [Option<f64>; 3]>) -> Self {
        let (mut n, mut sum) = (0usize, [Some(0.); 3]);
        for item in items {
            n += 1;
            for (s, v) in sum.iter_mut().zip(item) {
                *s = s.zip(v).map(|(s, v)| s + v * v);
            }
        }
        if n == 0 {
            return Self::default();
        }
        let [x, y, z] = sum.map(|s| s.map(|s| (s / n as f64).sqrt()));
        let xy = x.zip(y).map(|(x, y)| x.hypot(y));
        Self {
            x,
            y,
            z,
            xy,
            total: xy.zip(z).map(|(xy, z)| xy.hypot(z)),
        }
    }
    pub fn of_residuals(r: &[Residual]) -> Self {
        Self::of(r.iter().map(|r| r.delta_m.map(Some)))
    }
}

impl ReportModel {
    /// A report stamped now (UTC) with the sparse sections; the host adds the
    /// alignment, product and parameter sections it has verified.
    pub fn new(sparse_id: String, input_sha256: String, model_sha256: String, s: Sparse) -> Self {
        Self {
            schema: SCHEMA.into(),
            created_utc: ovg_core::Timestamp::now()
                .to_rfc3339_opts(ovg_core::timestamp::SecondsFormat::Secs, true),
            sparse_id,
            input_sha256,
            model_sha256,
            summary: s.summary,
            cameras: s.cameras,
            camera_locations: s.camera_locations,
            tie_points: s.tie_points,
            overlap: s.overlap,
            ..Self::default()
        }
    }
}

/// Product rows of one dense job. DSM and ortho preview share the job grid,
/// whose origin is the top-left corner; the cloud stays in the local frame.
pub fn dense_products(
    id: &str,
    epsg: u16,
    vertical_datum: &str,
    g: super::ortho::Grid,
    points: u64,
    cloud_bytes: u64,
) -> Vec<Product> {
    let (w, h) = (f64::from(g.width) * g.gsd, f64::from(g.height) * g.gsd);
    let raster = |kind: &str| Product {
        id: id.into(),
        kind: kind.into(),
        epsg: Some(epsg),
        vertical_datum: vertical_datum.into(),
        gsd_m: Some(g.gsd),
        size_px: Some([g.width, g.height]),
        extent: Some([g.origin_x, g.origin_y - h, g.origin_x + w, g.origin_y]),
        ..Product::default()
    };
    vec![
        Product {
            id: id.into(),
            kind: "dense_cloud".into(),
            points: Some(points),
            bytes: Some(cloud_bytes),
            ..Product::default()
        },
        raster("dsm"),
        raster("ortho_preview"),
    ]
}

fn rows(stage: &str, items: Vec<(&str, String)>) -> Vec<Parameter> {
    items
        .into_iter()
        .map(|(name, value)| Parameter {
            stage: stage.into(),
            name: name.into(),
            value,
        })
        .collect()
}

/// The policy the GCP alignment ran with: thresholds from gcp.json plus the
/// host's fixed triangulation policy.
pub fn alignment_parameters(p: &control_network::Policy) -> Vec<Parameter> {
    use super::report_pdf::{dec, int};
    let m = |v: f64| format!("{} m", dec(v, 3));
    rows(
        "Căn chỉnh GCP",
        vec![
            ("Sai số điểm khống chế tối đa", m(p.max_control_residual_m)),
            ("RMSE XY điểm kiểm tra tối đa", m(p.max_xy_rmse_m)),
            ("RMSE Z điểm kiểm tra tối đa", m(p.max_z_rmse_m)),
            ("Sai số 3D điểm kiểm tra tối đa", m(p.max_check_3d_m)),
            ("Số điểm khống chế tối thiểu", int(p.min_controls as u64)),
            ("Số điểm kiểm tra tối thiểu", int(p.min_checks as u64)),
            (
                "Số ảnh tối thiểu mỗi điểm",
                int(p.triangulation.min_views as u64),
            ),
            (
                "Góc giao hội tối thiểu",
                format!("{}°", dec(p.triangulation.min_angle_deg, 1)),
            ),
            (
                "Sai số chiếu lại tối đa",
                format!("{} px", dec(p.triangulation.max_error_px, 1)),
            ),
            ("Số lần thử tối đa", int(p.max_trials as u64)),
        ],
    )
}

/// The output grid a dense job ran with.
pub fn dense_parameters(g: super::ortho::Grid, min_coverage: f64) -> Vec<Parameter> {
    use super::report_pdf::{dec, int};
    rows(
        "Tạo bề mặt",
        vec![
            ("Độ phân giải lưới", format!("{} m", dec(g.gsd, 3))),
            (
                "Kích thước lưới",
                format!("{} × {} px", int(g.width.into()), int(g.height.into())),
            ),
            (
                "Góc trên trái (X; Y)",
                format!("{}; {}", dec(g.origin_x, 3), dec(g.origin_y, 3)),
            ),
            ("Độ phủ tối thiểu", dec(min_coverage, 2)),
        ],
    )
}

fn height_name(h: Height, geoid: bool) -> &'static str {
    match (h, geoid) {
        (Height::Ellipsoidal, _) => "cao ellipsoid",
        (Height::Orthometric, true) => "cao thủy chuẩn (lưới geoid)",
        (Height::Orthometric, false) => "cao thủy chuẩn",
    }
}

impl ReportModel {
    /// SPEC 100: control, CRS, calibration and camera-prior sections of one
    /// "Tối ưu camera" run. `gcps`, `s` and `prior_source` are its request.json.
    /// Replaces the COLMAP seed calibration; the caller allows no GCP alignment.
    pub fn apply_georef(
        &mut self,
        run_id: &str,
        r: &georef::Report,
        gcps: &[georef::Gcp],
        s: &georef::Settings,
        prior_source: &str,
        g: Geoid<'_>,
    ) -> Result<(), Error> {
        use super::report_pdf::{dec, int};
        use georef::Role;
        let epsg = u16::try_from(r.output_crs.epsg).map_err(|_| Error::Invalid)?;
        let rmse = |a: &georef::Accuracy| {
            (a.count > 0).then_some(Rmse {
                x: Some(a.rmse_m[0]),
                y: Some(a.rmse_m[1]),
                z: Some(a.rmse_m[2]),
                xy: Some(a.rmse_xy_m),
                total: Some(a.rmse_3d_m),
            })
        };
        let residuals = |role: Role| -> Vec<Residual> {
            r.gcps
                .iter()
                .filter(|g| g.role == role)
                .filter_map(|g| {
                    g.delta_m.map(|d| Residual {
                        id: g.id.clone(),
                        delta_m: d,
                        distance_m: d[0].hypot(d[1]).hypot(d[2]),
                    })
                })
                .collect()
        };
        // Targets are listed in the output CRS and height kind, like the CRS section;
        // `g` is the run's geoid grid, needed only when the height kinds differ.
        let target = |t: [f64; 3]| -> Result<[f64; 3], Error> {
            if s.gcp_crs == r.output_crs {
                return Ok(t);
            }
            let (v, _) = r
                .frame
                .to_local(s.gcp_crs, t, g)
                .map_err(|_| Error::Invalid)?;
            r.frame
                .from_local(r.output_crs, v, g)
                .map_err(|_| Error::Invalid)
        };
        let marks = gcps
            .iter()
            .map(|g| {
                Ok(Mark {
                    id: g.id.clone(),
                    role: match g.role {
                        Role::Control => "control",
                        Role::Checkpoint => "checkpoint",
                    }
                    .into(),
                    target: target(g.target)?,
                    sigma_m: g.sigma_xy_m.max(g.sigma_z_m),
                    images: g.marks.len() as u32,
                })
            })
            .collect::<Result<_, Error>>()?;
        self.control = Some(Control {
            alignment_id: run_id.into(),
            marks,
            // A control the optimizer could not estimate did not constrain the solution.
            rejected_controls: r
                .gcps
                .iter()
                .filter(|g| g.role == Role::Control && g.delta_m.is_none())
                .map(|g| g.id.clone())
                .collect(),
            control_residuals: Some(residuals(Role::Control)),
            control_rmse_m: rmse(&r.control),
            check_count: r.check.count as u32,
            check_xy_rmse_m: r.check.rmse_xy_m,
            check_z_rmse_m: r.check.rmse_m[2],
            check_max_3d_m: r.check.max_3d_m,
            check_residuals: Some(residuals(Role::Checkpoint)),
            // All axes `None` without checks, so no 0 m is shown for them.
            check_rmse_m: Some(rmse(&r.check).unwrap_or_default()),
        });
        self.crs = Some(Crs {
            epsg,
            name: crs_name(epsg),
            vertical_datum: height_name(r.output_crs.height, r.geoid_sha256.is_some()).into(),
            geoid: r.geoid_sha256.clone(),
        });
        self.tie_points.bundle_rmse_px = Some(r.reprojection_rmse_px);
        self.cameras = r
            .intrinsics
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let k = c.intrinsics;
                let params = [
                    ("fx", k.f),
                    ("fy", k.f * k.aspect),
                    ("cx", k.cx),
                    ("cy", k.cy),
                    ("k1", k.k[0]),
                    ("k2", k.k[1]),
                    ("k3", k.k[2]),
                    ("p1", k.p[0]),
                    ("p2", k.p[1]),
                ];
                Calibration {
                    id: i as u32 + 1,
                    model: "Brown–Conrady (tối ưu camera)".into(),
                    width: c.width.into(),
                    height: c.height.into(),
                    images: Some(c.images as u32),
                    params: params
                        .into_iter()
                        .map(|(name, value)| Param {
                            name: name.into(),
                            value,
                            sigma: None,
                        })
                        .collect(),
                }
            })
            .collect();
        // The run records only the RMSE of adjusted minus prior centres, no per-camera list.
        // Z only over cameras with a height prior; the 3D total only when all had one.
        let mut prior = rmse(&r.camera_prior).unwrap_or_default();
        if r.camera_prior_z == 0 {
            prior.z = None;
        }
        if r.camera_prior_z != r.camera_prior.count {
            prior.total = None;
        }
        self.camera_locations = (r.camera_prior.count > 0).then(|| CameraLocations {
            source: prior_source.into(),
            compared: r.camera_prior.count as u32,
            rmse_m: prior,
            errors: Vec::new(),
        });
        self.optimized_id = Some(run_id.into());
        let crs = |c: Crs3| format!("EPSG:{} · {}", c.epsg, height_name(c.height, false));
        const FREE: [&str; 8] = ["f", "cx", "cy", "k1", "k2", "k3", "p1", "p2"];
        let free: Vec<&str> = FREE
            .iter()
            .zip(s.free)
            .filter_map(|(n, f)| f.then_some(*n))
            .collect();
        self.parameters = rows(
            "Tối ưu camera",
            vec![
                ("Hệ tọa độ điểm GCP", crs(s.gcp_crs)),
                ("Hệ tọa độ đầu ra", crs(r.output_crs)),
                ("Nguồn vị trí camera", prior_source.into()),
                (
                    "Tham số nội ước lượng",
                    if free.is_empty() {
                        "Không".into()
                    } else {
                        free.join(", ")
                    },
                ),
                ("σ điểm liên kết", format!("{} px", dec(s.tie_sigma_px, 2))),
                ("Số vòng lặp", int(r.iterations.into())),
                ("Số điểm liên kết dùng", int(r.tie_points as u64)),
                ("Số ảnh bị loại", int(r.cameras_dropped.len() as u64)),
            ],
        );
        Ok(())
    }
}

/// `WGS 84 / UTM zone 48N` style name for the CRS codes the alignment accepts.
pub fn crs_name(epsg: u16) -> String {
    match epsg {
        32601..=32660 => format!("WGS 84 / UTM zone {}N", epsg - 32600),
        32701..=32760 => format!("WGS 84 / UTM zone {}S", epsg - 32700),
        4326 => "WGS 84".into(),
        4756 => "VN-2000".into(),
        _ => match NATIVE_VN2000_ZONES
            .iter()
            .find(|z| z.code == u32::from(epsg))
        {
            Some(z) => format!(
                "VN-2000 / kinh tuyến trục {}°",
                z.central_meridian.to_string().replace('.', ",")
            ),
            None => format!("EPSG:{epsg}"),
        },
    }
}

// COLMAP camera models: id, name and parameter order (colmap/src/colmap/sensor/models.h).
const MODELS: [(&str, &[&str]); 11] = [
    ("SIMPLE_PINHOLE", &["f", "cx", "cy"]),
    ("PINHOLE", &["fx", "fy", "cx", "cy"]),
    ("SIMPLE_RADIAL", &["f", "cx", "cy", "k1"]),
    ("RADIAL", &["f", "cx", "cy", "k1", "k2"]),
    ("OPENCV", &["fx", "fy", "cx", "cy", "k1", "k2", "p1", "p2"]),
    (
        "OPENCV_FISHEYE",
        &["fx", "fy", "cx", "cy", "k1", "k2", "k3", "k4"],
    ),
    (
        "FULL_OPENCV",
        &[
            "fx", "fy", "cx", "cy", "k1", "k2", "p1", "p2", "k3", "k4", "k5", "k6",
        ],
    ),
    ("FOV", &["fx", "fy", "cx", "cy", "omega"]),
    ("SIMPLE_RADIAL_FISHEYE", &["f", "cx", "cy", "k1"]),
    ("RADIAL_FISHEYE", &["f", "cx", "cy", "k1", "k2"]),
    (
        "THIN_PRISM_FISHEYE",
        &[
            "fx", "fy", "cx", "cy", "k1", "k2", "p1", "p2", "k3", "k4", "sx1", "sy1",
        ],
    ),
];

/// Original (distorted) calibration from COLMAP `cameras.bin`. COLMAP stores no covariance.
/// `total` bounds the camera count: COLMAP keeps a camera per input image, registered or not.
pub fn calibration(
    bytes: &[u8],
    registered: usize,
    total: usize,
) -> Result<Vec<Calibration>, Error> {
    let mut at = 0usize;
    let mut take = |n: usize| -> Result<&[u8], Error> {
        let s = bytes.get(at..at + n).ok_or(Error::Invalid)?;
        at += n;
        Ok(s)
    };
    let u64_at = |b: &[u8]| u64::from_le_bytes(b.try_into().unwrap_or_default());
    let count = u64_at(take(8)?);
    if count == 0 || count > total.max(registered).max(1) as u64 {
        return Err(Error::Invalid);
    }
    let mut out = Vec::new();
    for _ in 0..count {
        let id = u32::from_le_bytes(take(4)?.try_into().unwrap_or_default());
        let model = i32::from_le_bytes(take(4)?.try_into().unwrap_or_default());
        let (width, height) = (u64_at(take(8)?), u64_at(take(8)?));
        let (name, names) = usize::try_from(model)
            .ok()
            .and_then(|m| MODELS.get(m))
            .ok_or(Error::Invalid)?;
        let mut params = Vec::new();
        for n in names.iter() {
            let value = f64::from_le_bytes(take(8)?.try_into().unwrap_or_default());
            if !value.is_finite() {
                return Err(Error::Invalid);
            }
            params.push(Param {
                name: (*n).into(),
                value,
                sigma: None,
            });
        }
        if width == 0 || height == 0 || width > 65536 || height > 65536 {
            return Err(Error::Invalid);
        }
        out.push(Calibration {
            id,
            model: (*name).into(),
            width,
            height,
            images: None,
            params,
        });
    }
    if at != bytes.len() {
        return Err(Error::Invalid);
    }
    // shortcut: per-camera image counts need images.bin; known only for a single camera.
    if let [only] = out.as_mut_slice() {
        only.images = u32::try_from(registered).ok();
    }
    Ok(out)
}

fn apply(a: Option<Alignment>, p: [f64; 3]) -> [f64; 3] {
    match a {
        None => p,
        Some(a) => std::array::from_fn(|i| {
            a.offset[i] + a.scale * (0..3).map(|j| a.rotation[i][j] * p[j]).sum::<f64>()
        }),
    }
}

fn num<T: std::str::FromStr>(s: Option<&str>) -> Result<T, Error> {
    s.ok_or(Error::Invalid)?.parse().map_err(|_| Error::Invalid)
}

/// Tie-point statistics, overlap grid and (aligned only) flying height, GSD and covered area.
pub struct SparseStats {
    pub tie_points: TiePoints,
    pub overlap: Overlap,
    pub flying_altitude_m: Option<f64>,
    pub gsd_m: Option<f64>,
    pub coverage_area_m2: Option<f64>,
}

/// Reads COLMAP `points3D.txt` (id X Y Z R G B ERROR (IMAGE_ID POINT2D_IDX)+).
pub fn sparse(
    views: &[View],
    points3d: impl BufRead,
    a: Option<Alignment>,
    cancel: &AtomicBool,
) -> Result<SparseStats, Error> {
    if views.is_empty() || views.len() > usize::from(u16::MAX) {
        return Err(Error::Limit);
    }
    let index: HashMap<u32, u16> = views
        .iter()
        .enumerate()
        .map(|(i, v)| (v.id, i as u16))
        .collect();
    let (mut xy, mut tracks, mut ends) = (Vec::new(), Vec::new(), Vec::new());
    let mut ground: Vec<Vec<f64>> = vec![Vec::new(); views.len()];
    let (mut sum, mut sum2, mut max) = (0f64, 0f64, 0f64);
    for line in points3d.lines() {
        let line = line.map_err(|_| Error::Invalid)?;
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        let mut t = line.split_ascii_whitespace();
        let _: u64 = num(t.next())?;
        let p: [f64; 3] = [num(t.next())?, num(t.next())?, num(t.next())?];
        for _ in 0..3 {
            let _: u8 = num(t.next())?;
        }
        let error: f64 = num(t.next())?;
        if !p.iter().all(|v| v.is_finite()) || !error.is_finite() || error < 0. {
            return Err(Error::Invalid);
        }
        let w = apply(a, p);
        let start = tracks.len();
        while let Some(image) = t.next() {
            let image: u32 = num(Some(image))?;
            let _: u32 = num(t.next())?;
            let i = *index.get(&image).ok_or(Error::Invalid)?;
            let g = &mut ground[usize::from(i)];
            if g.len() < GROUND_SAMPLES {
                g.push(w[2]);
            }
            tracks.push(i);
        }
        if tracks.len() == start {
            return Err(Error::Invalid);
        }
        xy.push([w[0], w[1]]);
        ends.push(tracks.len());
        sum += error;
        sum2 += error * error;
        max = max.max(error);
    }
    if xy.is_empty() {
        return Err(Error::Invalid);
    }
    let n = xy.len() as f64;
    let tie_points = TiePoints {
        points: xy.len() as u64,
        observations: tracks.len() as u64,
        per_point: tracks.len() as f64 / n,
        per_image: tracks.len() as f64 / views.len() as f64,
        reprojection_mean_px: sum / n,
        reprojection_rms_px: (sum2 / n).sqrt(),
        reprojection_max_px: max,
        bundle_rmse_px: None,
    };
    // 1st–99th percentile extent keeps stray far points from shrinking the map.
    let pct = |axis: usize, q: f64| {
        let mut v: Vec<f64> = xy.iter().map(|p| p[axis]).collect();
        let k = ((v.len() - 1) as f64 * q).round() as usize;
        *v.select_nth_unstable_by(k, f64::total_cmp).1
    };
    let (x0, x1, y0, y1) = (pct(0, 0.01), pct(0, 0.99), pct(1, 0.01), pct(1, 0.99));
    let cell = ((x1 - x0).max(y1 - y0) / GRID_SIDE).max(f64::MIN_POSITIVE);
    let width = (((x1 - x0) / cell).ceil() as u32).clamp(1, GRID_SIDE as u32);
    let height = (((y1 - y0) / cell).ceil() as u32).clamp(1, GRID_SIDE as u32);
    let words = views.len().div_ceil(64);
    let mut seen = vec![0u64; width as usize * height as usize * words];
    let mut start = 0;
    for (p, &end) in xy.iter().zip(&ends) {
        let (cx, cy) = ((p[0] - x0) / cell, (y1 - p[1]) / cell);
        if cx >= 0. && cy >= 0. && cx <= f64::from(width) && cy <= f64::from(height) {
            let c = (cy as u32).min(height - 1) as usize * width as usize
                + (cx as u32).min(width - 1) as usize;
            for &i in &tracks[start..end] {
                seen[c * words + usize::from(i) / 64] |= 1 << (i % 64);
            }
        }
        start = end;
    }
    let counts: Vec<u16> = seen
        .chunks_exact(words)
        .map(|c| c.iter().map(|w| w.count_ones()).sum::<u32>() as u16)
        .collect();
    let centres: Vec<[f64; 3]> = views.iter().map(|v| apply(a, v.camera.center)).collect();
    let overlap = Overlap {
        frame: "local".into(),
        origin: [x0, y1],
        cell,
        width,
        height,
        cameras: centres.iter().map(|c| [c[0], c[1]]).collect(),
        counts,
    };
    let (mut flying_altitude_m, mut gsd_m, mut coverage_area_m2) = (None, None, None);
    if a.is_some() {
        let (mut h, mut g, mut k) = (0., 0., 0usize);
        for ((v, c), z) in views.iter().zip(&centres).zip(&mut ground) {
            if z.is_empty() {
                continue;
            }
            let m = z.len() / 2;
            let height = c[2] - *z.select_nth_unstable_by(m, f64::total_cmp).1;
            if height > 0. {
                h += height;
                g += height / ((v.camera.fx + v.camera.fy) / 2.);
                k += 1;
            }
        }
        if k > 0 {
            flying_altitude_m = Some(h / k as f64);
            gsd_m = Some(g / k as f64);
        }
        let covered = overlap.counts.iter().filter(|c| **c > 0).count();
        coverage_area_m2 = Some(covered as f64 * cell * cell);
    }
    Ok(SparseStats {
        tie_points,
        overlap,
        flying_altitude_m,
        gsd_m,
        coverage_area_m2,
    })
}

/// UTM easting/northing of a WGS 84 longitude/latitude, by Newton steps on the
/// existing inverse series in `preview` instead of a second projection engine.
/// `start` is an easting/northing near the answer (the solved camera centre).
fn utm(epsg: u16, start: [f64; 2], lonlat: [f64; 2]) -> Option<[f64; 2]> {
    let mut p = start;
    for _ in 0..8 {
        let at = |e: f64, n: f64| preview::lonlat(epsg, e, n).ok();
        let (f, fe, fn_) = (at(p[0], p[1])?, at(p[0] + 1., p[1])?, at(p[0], p[1] + 1.)?);
        let r = [lonlat[0] - f[0], lonlat[1] - f[1]];
        let j = [[fe[0] - f[0], fn_[0] - f[0]], [fe[1] - f[1], fn_[1] - f[1]]];
        let det = j[0][0] * j[1][1] - j[0][1] * j[1][0];
        if !det.is_finite() || det == 0. {
            return None;
        }
        let d = [
            (r[0] * j[1][1] - r[1] * j[0][1]) / det,
            (j[0][0] * r[1] - j[1][0] * r[0]) / det,
        ];
        p = [p[0] + d[0], p[1] + d[1]];
        if d[0].hypot(d[1]) < 1e-4 {
            return Some(p);
        }
    }
    None
}

/// Solved camera centres versus EXIF GPS, horizontal only: EXIF does not state its
/// height datum, so Z is not compared. Only WGS 84 / UTM shares the EXIF datum.
pub fn camera_errors(
    views: &[View],
    a: Alignment,
    epsg: u16,
    gps: &[Option<exif::Gps>],
) -> Option<CameraLocations> {
    if !matches!(epsg, 32601..=32660 | 32701..=32760) {
        return None;
    }
    let errors: Vec<CameraError> = views
        .iter()
        .zip(gps)
        .filter_map(|(v, g)| {
            let g = g.as_ref()?;
            let c = apply(Some(a), v.camera.center);
            let prior = utm(epsg, [c[0], c[1]], [g.longitude, g.latitude])?;
            Some(CameraError {
                image: v.name.clone(),
                position: c,
                delta_m: [c[0] - prior[0], c[1] - prior[1]],
                dz_m: None,
            })
        })
        .collect();
    if errors.is_empty() {
        return None;
    }
    Some(CameraLocations {
        source: "EXIF GPS".into(),
        compared: errors.len() as u32,
        rmse_m: Rmse::of(
            errors
                .iter()
                .map(|e| [Some(e.delta_m[0]), Some(e.delta_m[1]), e.dz_m]),
        ),
        errors,
    })
}

/// Sparse-model sections of a report: summary, calibration, tie points, overlap
/// and (when aligned) camera-location errors.
pub struct Sparse {
    pub summary: Summary,
    pub cameras: Vec<Calibration>,
    pub tie_points: TiePoints,
    pub overlap: Overlap,
    pub camera_locations: Option<CameraLocations>,
}

fn bounded(path: &Path, cap: u64) -> Result<Vec<u8>, Error> {
    let m = fs::symlink_metadata(path).map_err(|_| Error::Model)?;
    if !m.file_type().is_file() || m.len() > cap {
        return Err(Error::Limit);
    }
    let mut b = Vec::new();
    File::open(path)
        .and_then(|f| f.take(cap + 1).read_to_end(&mut b))
        .map_err(|_| Error::Model)?;
    Ok(b)
}

/// Builds the sparse sections from a verified sparse job directory. The model hash
/// is re-verified; `aligned` must come from qualifying the same model. The original
/// `sparse/<n>/cameras.bin` is outside that hash: it is only size- and format-checked.
pub fn from_sparse_job(
    root: &Path,
    model_sha256: &str,
    total: u32,
    registered: usize,
    aligned: Option<&flight::QualifiedAlignment>,
    cancel: &AtomicBool,
) -> Result<Sparse, Error> {
    if aligned.is_some_and(|q| q.model_sha256() != model_sha256) {
        return Err(Error::Model);
    }
    let model =
        flight::reopen_model(root, model_sha256, registered, cancel).map_err(|_| Error::Model)?;
    let index = flight::model_index(root).map_err(|_| Error::Model)?;
    let cameras = calibration(
        &bounded(
            &root
                .join("sparse")
                .join(index.to_string())
                .join("cameras.bin"),
            1 << 20,
        )?,
        registered,
        total as usize,
    )?;
    let text = root.join("model-text").join("points3D.txt");
    let m = fs::symlink_metadata(&text).map_err(|_| Error::Model)?;
    if !m.file_type().is_file() || m.len() > POINTS_TEXT_CAP {
        return Err(Error::Limit);
    }
    let file = File::open(&text).map_err(|_| Error::Model)?;
    let transform = aligned.map(|q| q.transform());
    let mut stats = sparse(
        &model.views,
        BufReader::new(file.take(POINTS_TEXT_CAP)),
        transform,
        cancel,
    )?;
    let mut gps = Vec::with_capacity(model.views.len());
    for v in &model.views {
        if cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        // Original JPEGs keep EXIF; same 1 MiB header bound as the import preflight.
        let head = File::open(root.join("images").join(&v.name)).and_then(|f| {
            let mut b = Vec::new();
            f.take(1 << 20).read_to_end(&mut b).map(|_| b)
        });
        gps.push(
            head.ok()
                .and_then(|b| exif::jpeg(&b, 1 << 20).ok().flatten())
                .and_then(|m| m.gps),
        );
    }
    let camera_locations =
        aligned.and_then(|q| camera_errors(&model.views, q.transform(), q.epsg(), &gps));
    if let Some(q) = aligned {
        stats.overlap.frame = format!("EPSG:{}", q.epsg());
    }
    Ok(Sparse {
        summary: Summary {
            images_total: total,
            images_aligned: registered as u32,
            images_with_gps: gps.iter().filter(|g| g.is_some()).count() as u32,
            flying_altitude_m: stats.flying_altitude_m,
            gsd_m: stats.gsd_m,
            coverage_area_m2: stats.coverage_area_m2,
        },
        cameras,
        tie_points: stats.tie_points,
        overlap: stats.overlap,
        camera_locations,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::photogrammetry::ortho::Camera;

    fn view(id: u32, center: [f64; 3]) -> View {
        // Nadir camera: looks down -Z, 1000 px focal length.
        View {
            id,
            name: format!("image_{id:06}.jpg"),
            width: 4000,
            height: 3000,
            camera: Camera {
                world_to_camera: [[1., 0., 0.], [0., -1., 0.], [0., 0., -1.]],
                center,
                fx: 1000.,
                fy: 1000.,
                cx: 2000.,
                cy: 1500.,
            },
        }
    }

    pub(crate) fn camera_bin(cameras: &[(u32, i32, &[f64])]) -> Vec<u8> {
        let mut b = (cameras.len() as u64).to_le_bytes().to_vec();
        for (id, model, params) in cameras {
            b.extend(id.to_le_bytes());
            b.extend(model.to_le_bytes());
            b.extend(4000u64.to_le_bytes());
            b.extend(3000u64.to_le_bytes());
            for p in *params {
                b.extend(p.to_le_bytes());
            }
        }
        b
    }

    #[test]
    fn reads_distorted_calibration_in_colmap_order() {
        let one = calibration(&camera_bin(&[(1, 2, &[3000., 2000., 1500., -0.01])]), 7, 7).unwrap();
        assert_eq!(one[0].model, "SIMPLE_RADIAL");
        assert_eq!(one[0].images, Some(7));
        let names: Vec<_> = one[0].params.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["f", "cx", "cy", "k1"]);
        assert_eq!(one[0].params[3].value, -0.01);
        assert!(one[0].params.iter().all(|p| p.sigma.is_none()));
        let opencv = [3000., 3001., 2000., 1500., 0.1, -0.2, 0.001, -0.002];
        let two =
            calibration(&camera_bin(&[(1, 4, &opencv), (2, 0, &[1., 2., 3.])]), 7, 7).unwrap();
        assert_eq!(two[0].params[6].name, "p1");
        assert_eq!(two[0].images, None, "count per camera is unknown");
        assert_eq!(two[1].model, "SIMPLE_PINHOLE");
        let mut bad = camera_bin(&[(1, 2, &[3000., 2000., 1500., -0.01])]);
        bad.pop();
        assert_eq!(calibration(&bad, 7, 7), Err(Error::Invalid));
        assert_eq!(
            calibration(&camera_bin(&[(1, 99, &[])]), 7, 7),
            Err(Error::Invalid)
        );
        assert_eq!(calibration(&camera_bin(&[]), 7, 7), Err(Error::Invalid));
        // One camera per image, unregistered ones included: 3 cameras, 2 registered of 3 images.
        let per_image = camera_bin(&[
            (1, 0, &[1., 2., 3.]),
            (2, 0, &[1., 2., 3.]),
            (3, 0, &[1., 2., 3.]),
        ]);
        assert_eq!(calibration(&per_image, 2, 3).unwrap().len(), 3);
        assert_eq!(calibration(&per_image, 2, 2), Err(Error::Invalid));
    }

    const POINTS: &str = "# 3D point list\n\
        1 0 0 0 255 0 0 0.5 1 0 2 0\n\
        2 10 10 0 0 255 0 1.0 1 1 2 1 3 0\n\
        3 20 0 0 0 0 255 1.5 3 1\n";

    #[test]
    fn tie_points_and_overlap_from_points_text() {
        let views = [
            view(1, [0., 0., 100.]),
            view(2, [10., 0., 100.]),
            view(3, [20., 0., 100.]),
        ];
        let stop = AtomicBool::new(false);
        let s = sparse(&views, POINTS.as_bytes(), None, &stop).unwrap();
        let t = &s.tie_points;
        assert_eq!((t.points, t.observations), (3, 6));
        assert_eq!((t.per_point, t.per_image), (2., 2.));
        assert!((t.reprojection_mean_px - 1.).abs() < 1e-12);
        assert!((t.reprojection_rms_px - (3.5f64 / 3.).sqrt()).abs() < 1e-12);
        assert_eq!(t.reprojection_max_px, 1.5);
        assert_eq!(s.overlap.frame, "local");
        assert_eq!(s.overlap.counts.iter().copied().max(), Some(3));
        assert_eq!(
            s.overlap.counts.iter().map(|&c| u32::from(c)).sum::<u32>(),
            6
        );
        assert_eq!(s.overlap.cameras.len(), 3);
        assert_eq!(
            (s.flying_altitude_m, s.gsd_m, s.coverage_area_m2),
            (None, None, None)
        );
        // An observation of an image outside the model is corrupt, not ignored.
        let bad = "1 0 0 0 255 0 0 0.5 9 0\n";
        assert!(sparse(&views, bad.as_bytes(), None, &stop).is_err());
        stop.store(true, Ordering::Release);
        assert_eq!(
            sparse(&views, POINTS.as_bytes(), None, &stop).err(),
            Some(Error::Cancelled)
        );
    }

    #[test]
    fn aligned_model_gives_height_gsd_and_area() {
        let views = [
            view(1, [0., 0., 100.]),
            view(2, [10., 0., 100.]),
            view(3, [20., 0., 100.]),
        ];
        let a = Alignment {
            scale: 2.,
            rotation: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            offset: [500000., 1200000., 5.],
        };
        let s = sparse(&views, POINTS.as_bytes(), Some(a), &AtomicBool::new(false)).unwrap();
        // Centres at 205 m, ground at 5 m: 200 m height, 1000 px focal length.
        assert!((s.flying_altitude_m.unwrap() - 200.).abs() < 1e-9);
        assert!((s.gsd_m.unwrap() - 0.2).abs() < 1e-12);
        assert!(s.coverage_area_m2.unwrap() > 0.);
        assert_eq!(s.overlap.cameras[1], [500020., 1200000.]);
    }

    #[test]
    fn rmse_keeps_missing_axes_absent() {
        let r = Rmse::of([[Some(3.), Some(4.), None], [Some(-3.), Some(-4.), None]]);
        assert_eq!((r.x, r.y, r.z), (Some(3.), Some(4.), None));
        assert_eq!((r.xy, r.total), (Some(5.), None));
        let c = Rmse::of_residuals(&[Residual {
            id: "K1".into(),
            delta_m: [1., 2., 2.],
            distance_m: 3.,
        }]);
        assert_eq!(c.total, Some(3.));
        assert_eq!(Rmse::of([]), Rmse::default());
    }

    #[test]
    fn exif_prior_is_projected_into_the_same_utm_zone() {
        let truth = [583960.0, 2329300.0];
        let ll = preview::lonlat(32648, truth[0], truth[1]).unwrap();
        let got = utm(32648, [truth[0] + 40., truth[1] - 25.], ll).unwrap();
        assert!((got[0] - truth[0]).abs() < 1e-3 && (got[1] - truth[1]).abs() < 1e-3);
        let identity = Alignment {
            scale: 1.,
            rotation: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            offset: [0.; 3],
        };
        let views = [
            view(1, [truth[0] + 3., truth[1] - 4., 120.]),
            view(2, [truth[0], truth[1], 120.]),
        ];
        let gps = [
            Some(exif::Gps {
                latitude: ll[1],
                longitude: ll[0],
                altitude_m: Some(130.),
            }),
            None,
        ];
        let c = camera_errors(&views, identity, 32648, &gps).unwrap();
        assert_eq!(c.compared, 1);
        assert!((c.errors[0].delta_m[0] - 3.).abs() < 1e-3);
        assert!((c.errors[0].delta_m[1] + 4.).abs() < 1e-3);
        assert!((c.rmse_m.xy.unwrap() - 5.).abs() < 1e-3);
        assert_eq!((c.rmse_m.z, c.errors[0].dz_m), (None, None));
        assert!(camera_errors(&views, identity, 9210, &gps).is_none());
    }

    #[test]
    fn absent_sections_serialize_as_null() {
        let m = ReportModel {
            schema: SCHEMA.into(),
            ..Default::default()
        };
        let v = serde_json::to_value(&m).unwrap();
        for k in [
            "camera_locations",
            "control",
            "timings",
            "crs",
            "products",
            "mesh",
        ] {
            assert!(v[k].is_null(), "{k}");
        }
        assert_eq!(serde_json::from_value::<ReportModel>(v).unwrap(), m);
        assert_eq!(crs_name(32648), "WGS 84 / UTM zone 48N");
    }

    #[test]
    fn dense_products_take_extent_from_the_top_left_grid() {
        let g = crate::photogrammetry::ortho::Grid {
            origin_x: 100.,
            origin_y: 500.,
            gsd: 0.5,
            width: 40,
            height: 20,
        };
        let p = dense_products("d", 32648, "Hòn Dấu", g, 1234, 99);
        let kinds: Vec<_> = p.iter().map(|p| (p.kind.as_str(), p.epsg)).collect();
        assert_eq!(
            kinds,
            [
                ("dense_cloud", None),
                ("dsm", Some(32648)),
                ("ortho_preview", Some(32648))
            ]
        );
        assert_eq!(
            (p[0].points, p[0].bytes, p[0].extent),
            (Some(1234), Some(99), None)
        );
        assert_eq!(p[1].extent, Some([100., 490., 120., 500.]));
        assert_eq!((p[2].gsd_m, p[2].size_px), (Some(0.5), Some([40, 20])));
    }

    #[test]
    fn parameters_print_the_policy_that_ran() {
        let p = control_network::Policy {
            triangulation: crate::photogrammetry::gcp::Policy {
                min_views: 3,
                min_angle_deg: 1.,
                max_error_px: 2.,
                max_hypotheses: 128,
            },
            min_controls: 3,
            min_checks: 3,
            max_control_residual_m: 0.05,
            max_xy_rmse_m: 0.1,
            max_z_rmse_m: 0.15,
            max_check_3d_m: 0.3,
            max_trials: 512,
        };
        let a = alignment_parameters(&p);
        assert_eq!(
            (a[0].value.as_str(), a[9].value.as_str()),
            ("0,050 m", "512")
        );
        let g = crate::photogrammetry::ortho::Grid {
            origin_x: 583_900.5,
            origin_y: 2_329_380.,
            gsd: 0.05,
            width: 12_000,
            height: 800,
        };
        let d = dense_parameters(g, 0.5);
        assert_eq!(d[1].value, "12.000 × 800 px");
        assert_eq!(d[2].value, "583900,500; 2329380,000");
    }

    fn georef_run(
        gcp_epsg: u32,
        output_epsg: u32,
    ) -> (georef::Report, Vec<georef::Gcp>, georef::Settings) {
        use crate::photogrammetry::{
            camera_opt::Intrinsics,
            geodesy::{Datum, Frame},
            georef::{Accuracy, GcpResidual, Role},
        };
        let crs = |epsg| Crs3 {
            epsg,
            height: Height::Ellipsoidal,
        };
        let acc = |count, e: f64| Accuracy {
            count,
            rmse_m: [e, e, 2. * e],
            rmse_xy_m: 1.5 * e,
            rmse_3d_m: 2.5 * e,
            max_3d_m: 3. * e,
        };
        let res = |id: &str, role, delta_m: Option<[f64; 3]>| GcpResidual {
            id: id.into(),
            role,
            images: 4,
            delta_m,
            distance_m: delta_m.map(|d| d[0].hypot(d[1]).hypot(d[2])),
            reprojection_rmse_px: Some(0.5),
            estimated: None,
        };
        let report = georef::Report {
            schema: "test".into(),
            gcp_crs: crs(gcp_epsg),
            output_crs: crs(output_epsg),
            frame: Frame {
                datum: Datum::Wgs84,
                height: Height::Ellipsoidal,
                origin: [105.8, 21.0, 20.],
            },
            geoid_sha256: None,
            cameras: 48,
            cameras_dropped: vec!["image_000049.jpg".into()],
            tie_points: 900,
            tie_observations: 4000,
            iterations: 12,
            initial_cost: 10.,
            final_cost: 1.,
            reprojection_rmse_px: 0.42,
            control: acc(1, 0.01),
            check: acc(1, 0.02),
            camera_prior: acc(47, 0.03),
            camera_prior_z: 47,
            gcps: vec![
                res("C1", Role::Control, Some([0.01, -0.01, 0.02])),
                res("C2", Role::Control, None),
                res("K1", Role::Checkpoint, Some([0.02, 0., -0.03])),
            ],
            intrinsics: vec![georef::Calibration {
                width: 4000,
                height: 3000,
                images: 48,
                intrinsics: Intrinsics {
                    f: 3000.,
                    aspect: 1.001,
                    cx: 2000.,
                    cy: 1500.,
                    k: [0.1, -0.2, 0.03],
                    p: [0.001, -0.002],
                },
            }],
            warnings: vec![],
        };
        let gcp = |id: &str, role, target| georef::Gcp {
            id: id.into(),
            role,
            target,
            sigma_xy_m: 0.02,
            sigma_z_m: 0.03,
            marks: vec![
                georef::Mark {
                    view_id: 1,
                    pixel: [1., 2.],
                    sigma_px: 1.
                };
                3
            ],
        };
        let gcps = vec![
            gcp("C1", Role::Control, [105.81, 21.01, 15.]),
            gcp("C2", Role::Control, [105.79, 20.99, 16.]),
            gcp("K1", Role::Checkpoint, [105.8, 21.0, 17.]),
        ];
        let settings = georef::Settings {
            gcp_crs: crs(gcp_epsg),
            output_crs: crs(output_epsg),
            free: [true, false, false, true, true, false, false, false],
            camera_priors: true,
            tie_sigma_px: 1.,
            max_iterations: 50,
            max_points: 100_000,
        };
        (report, gcps, settings)
    }

    #[test]
    fn georef_run_fills_control_crs_calibration_and_priors() {
        let (r, gcps, s) = georef_run(4326, 32648);
        let mut m = ReportModel::default();
        m.apply_georef("run-1", &r, &gcps, &s, "PPK", None).unwrap();
        assert_eq!(m.optimized_id.as_deref(), Some("run-1"));
        let c = m.control.as_ref().unwrap();
        assert_eq!(c.alignment_id, "run-1");
        assert_eq!(c.rejected_controls, ["C2"]);
        let ctl = c.control_residuals.as_ref().unwrap();
        assert_eq!((ctl.len(), ctl[0].id.as_str()), (1, "C1"));
        let k = &c.check_residuals.as_ref().unwrap()[0];
        assert_eq!((k.id.as_str(), k.delta_m), ("K1", [0.02, 0., -0.03]));
        assert!((k.distance_m - 0.02f64.hypot(0.03)).abs() < 1e-12);
        let cr = c.control_rmse_m.unwrap();
        assert_eq!(
            (cr.x, cr.z, cr.xy, cr.total),
            (
                Some(0.01),
                Some(0.02),
                Some(r.control.rmse_xy_m),
                Some(r.control.rmse_3d_m)
            )
        );
        assert_eq!(
            (
                c.check_count,
                c.check_xy_rmse_m,
                c.check_z_rmse_m,
                c.check_max_3d_m
            ),
            (1, r.check.rmse_xy_m, r.check.rmse_m[2], r.check.max_3d_m)
        );
        assert_eq!(c.check_rmse_m.unwrap().z, Some(r.check.rmse_m[2]));
        assert_eq!(
            (
                c.marks[0].role.as_str(),
                c.marks[0].sigma_m,
                c.marks[0].images
            ),
            ("control", 0.03, 3)
        );
        assert_eq!(c.marks[2].role, "checkpoint");
        // Geographic targets are listed in the output UTM zone (Krüger series), same ellipsoid.
        let [e, n, z] = c.marks[2].target;
        assert!(
            (e - 583_145.072).abs() < 0.01 && (n - 2_322_355.667).abs() < 0.01,
            "{e} {n}"
        );
        assert!((z - 17.).abs() < 1e-6, "{z}");
        assert_eq!(
            m.crs,
            Some(Crs {
                epsg: 32648,
                name: "WGS 84 / UTM zone 48N".into(),
                vertical_datum: "cao ellipsoid".into(),
                geoid: None,
            })
        );
        assert_eq!(m.tie_points.bundle_rmse_px, Some(0.42));
        let cam = &m.cameras[0];
        assert_eq!(
            (m.cameras.len(), cam.width, cam.height, cam.images),
            (1, 4000, 3000, Some(48))
        );
        let p: Vec<(&str, f64)> = cam
            .params
            .iter()
            .map(|p| (p.name.as_str(), p.value))
            .collect();
        assert_eq!(
            p,
            [
                ("fx", 3000.),
                ("fy", 3000. * 1.001),
                ("cx", 2000.),
                ("cy", 1500.),
                ("k1", 0.1),
                ("k2", -0.2),
                ("k3", 0.03),
                ("p1", 0.001),
                ("p2", -0.002)
            ]
        );
        assert!(cam.params.iter().all(|p| p.sigma.is_none()));
        let cl = m.camera_locations.as_ref().unwrap();
        assert_eq!(
            (cl.source.as_str(), cl.compared, cl.rmse_m.z),
            ("PPK", 47, Some(0.06))
        );
        assert_eq!(cl.rmse_m.total, Some(r.camera_prior.rmse_3d_m));
        assert!(cl.errors.is_empty());
        let free = m
            .parameters
            .iter()
            .find(|p| p.name == "Tham số nội ước lượng")
            .unwrap();
        assert_eq!(free.value, "f, k1, k2");
        assert!(m.parameters.iter().all(|p| p.stage == "Tối ưu camera"));
    }

    #[test]
    fn georef_run_without_checks_or_prior_heights_records_neither() {
        let (mut r, gcps, s) = georef_run(32648, 32648);
        r.check = Default::default();
        r.camera_prior = Default::default();
        r.gcps.retain(|g| g.role == georef::Role::Control);
        let mut m = ReportModel::default();
        m.apply_georef("run-2", &r, &gcps, &s, "Không dùng", None)
            .unwrap();
        let c = m.control.as_ref().unwrap();
        assert_eq!(c.check_rmse_m, Some(Rmse::default()));
        assert_eq!(c.check_residuals, Some(vec![]));
        // Same CRS: targets pass through unchanged.
        assert_eq!(c.marks[0].target, [105.81, 21.01, 15.]);
        assert!(m.camera_locations.is_none());
        // Priors without heights: Z and the 3D total are not compared.
        r.camera_prior = georef::Accuracy {
            count: 5,
            rmse_m: [0.1, 0.1, 0.],
            rmse_xy_m: 0.15,
            rmse_3d_m: 0.15,
            max_3d_m: 0.2,
        };
        r.camera_prior_z = 0;
        m.apply_georef("run-2", &r, &gcps, &s, "Không dùng", None)
            .unwrap();
        let cl = m.camera_locations.unwrap();
        assert_eq!(
            (cl.rmse_m.xy, cl.rmse_m.z, cl.rmse_m.total),
            (Some(0.15), None, None)
        );
        // A height-kind change needs the run's geoid grid.
        let mut s2 = s;
        s2.gcp_crs.height = Height::Orthometric;
        assert_eq!(
            ReportModel::default().apply_georef("run-3", &r, &gcps, &s2, "x", None),
            Err(Error::Invalid)
        );
        r.output_crs.epsg = 70_000;
        assert_eq!(
            ReportModel::default().apply_georef("run-3", &r, &gcps, &s, "x", None),
            Err(Error::Invalid)
        );
        assert_eq!(crs_name(5897), "VN-2000 / kinh tuyến trục 105°");
        assert_eq!(crs_name(5899), "VN-2000 / kinh tuyến trục 107,75°");
    }
}
