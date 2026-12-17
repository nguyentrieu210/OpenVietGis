//! Survey deliverables from a qualified dense job: DSM and DTM COGs, contour
//! Shapefile, orthomosaic COG, LAS 1.4 and PLY point clouds, and `products.json`.
//! Every pass streams or tiles; every file is read back before it is listed.
use super::{
    cloud_dsm, cog, colmap_model, contour_export, contours,
    flight::{self, QualifiedAlignment},
    fused_ply, images, jpeg_source, las14,
    ortho::{self, Grid},
    ortho_mosaic, pmf, product_crs,
    terrain_analysis::Raster,
    tiled_dtm, tiled_surface,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{BufWriter, Read, Write},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Debug)]
pub enum Error {
    Invalid,
    Limit,
    Cancelled,
    Coverage,
    Cloud,
    Model,
    Stage(&'static str),
    Io(std::io::Error),
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Dsm,
    Dtm,
    Contours,
    Orthomosaic,
    PointCloud,
    Verify,
}
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Options {
    pub dsm_gsd: f64,
    pub ortho_gsd: Option<f64>,
    pub dtm: bool,
    pub contour_interval_m: Option<f64>,
    pub las: bool,
    pub ply: bool,
    /// LASzip copy of `DenseCloud.las`; needs `las`. Absent in older requests.
    #[serde(default)]
    pub laz: bool,
}
/// Where the dense cloud's coordinates come from.
#[derive(Clone, Copy)]
pub enum Georef<'a> {
    /// GCP similarity: cloud and cameras in the reconstruction frame.
    Gcp(&'a QualifiedAlignment),
    /// SPEC 100 "Tối ưu camera" run: the cloud is already in `ground.crs` minus
    /// `offset`, and `views` are the run's cameras in `ground.frame`.
    Optimized {
        /// Run id and `georef.json` SHA-256, recorded in `products.json`.
        id: &'a str,
        georef_sha256: &'a str,
        model_sha256: &'a str,
        views: &'a [colmap_model::View],
        ground: &'a ortho::Ground,
        offset: [f64; 3],
        vertical_datum: &'a str,
    },
}
pub struct Request<'a> {
    pub georef: Georef<'a>,
    /// Sparse reconstruction root with `dense/images` (undistorted views).
    pub model_root: &'a Path,
    pub registered: usize,
    pub cloud: &'a Path,
    pub cloud_sha256: &'a str,
    pub cloud_bytes: u64,
    pub points: u64,
    /// Area of interest: the dense job grid, in the alignment CRS.
    pub extent: Grid,
    pub options: Options,
    /// Fresh empty directory receiving the deliverables.
    pub out: &'a Path,
    /// Fresh empty private directory for intermediates.
    pub scratch: &'a Path,
    pub memory_bytes: u64,
    pub disk_bytes: u64,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Product {
    pub kind: String,
    pub file: String,
    pub bytes: u64,
    pub sha256: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gsd: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// min x, min y, max x, max y in the product CRS.
    pub extent: [f64; 4],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub coverage: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub points: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub features: Option<u64>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub version: u32,
    pub epsg: u16,
    pub vertical_datum: String,
    pub crs_wkt: String,
    pub options: Options,
    pub products: Vec<Product>,
    /// WGS 84 contours for a project layer (UTM products only), `Contours.geojson`.
    pub contours_geojson: bool,
    /// SPEC 100: the "Tối ưu camera" run, when the products come from one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub optimized: Option<OptimizedSource>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OptimizedSource {
    pub id: String,
    pub georef_sha256: String,
}
fn regrid(e: Grid, gsd: f64) -> Result<Grid, Error> {
    let w = (f64::from(e.width) * e.gsd / gsd).ceil();
    let h = (f64::from(e.height) * e.gsd / gsd).ceil();
    if !gsd.is_finite()
        || gsd <= 0.
        || !(1. ..=262_144.).contains(&w)
        || !(1. ..=262_144.).contains(&h)
    {
        return Err(Error::Limit);
    }
    Ok(Grid {
        origin_x: e.origin_x,
        origin_y: e.origin_y,
        gsd,
        width: w as u32,
        height: h as u32,
    })
}
fn extent(g: Grid) -> [f64; 4] {
    [
        g.origin_x,
        g.origin_y - f64::from(g.height) * g.gsd,
        g.origin_x + f64::from(g.width) * g.gsd,
        g.origin_y,
    ]
}
fn file_sha(path: &Path) -> Result<(u64, String), Error> {
    let mut f = File::open(path)?;
    let mut h = Sha256::new();
    let mut b = vec![0u8; 1 << 20];
    let mut n = 0u64;
    loop {
        let k = f.read(&mut b)?;
        if k == 0 {
            break;
        }
        h.update(&b[..k]);
        n += k as u64;
    }
    Ok((n, format!("{:x}", h.finalize())))
}
fn transform(a: colmap_model::Alignment, xyz: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| {
        a.offset[i] + a.scale * (0..3).map(|j| a.rotation[i][j] * xyz[j]).sum::<f64>()
    })
}

/// Validate one COG against the grid it was written for.
fn verify_cog(path: &Path, g: Grid, epsg: u16, kind: cog::Kind) -> Result<(), Error> {
    let i = cog::inspect(path).map_err(|_| Error::Stage("COG_VERIFY"))?;
    let l = i.levels.first().ok_or(Error::Stage("COG_VERIFY"))?;
    if i.kind != kind
        || i.epsg != epsg
        || i.gsd != g.gsd
        || i.origin_x != g.origin_x
        || i.origin_y != g.origin_y
        || (l.width, l.height) != (g.width, g.height)
    {
        return Err(Error::Stage("COG_VERIFY"));
    }
    cog::read_tile(path, &i, 0, 0).map_err(|_| Error::Stage("COG_VERIFY"))?;
    Ok(())
}

pub fn build(
    r: &Request<'_>,
    cancel: &AtomicBool,
    mut progress: impl FnMut(Stage, u64, u64),
) -> Result<Manifest, Error> {
    let o = r.options;
    let (epsg, a, datum, model_sha256) = match r.georef {
        Georef::Gcp(q) => (
            q.epsg(),
            q.transform(),
            q.vertical_datum().to_owned(),
            q.model_sha256(),
        ),
        Georef::Optimized {
            model_sha256,
            ground,
            offset,
            vertical_datum,
            ..
        } => (
            u16::try_from(ground.crs.epsg).map_err(|_| Error::Invalid)?,
            colmap_model::Alignment::translation(offset),
            vertical_datum.to_owned(),
            model_sha256,
        ),
    };
    let wkt = product_crs::wkt(epsg).ok_or(Error::Invalid)?;
    let stop = || cancel.load(Ordering::Acquire);
    if !r.out.is_dir()
        || !r.scratch.is_dir()
        || fs::read_dir(r.out)?.next().is_some()
        || r.points == 0
        || r.cloud_bytes == 0
        || o.ortho_gsd.is_some_and(|g| !g.is_finite() || g <= 0.)
        || o.contour_interval_m
            .is_some_and(|v| !v.is_finite() || v <= 0. || v > 1000.)
        || r.memory_bytes < 256 << 20
        || (o.laz && !o.las)
    {
        return Err(Error::Invalid);
    }
    let cloud_policy = fused_ply::Policy {
        max_points: r.points,
        max_bytes: r.cloud_bytes,
        max_abs_coordinate: 1e7,
    };
    let verify_cloud = || -> Result<(), Error> {
        if flight::cloud_fingerprint(r.cloud, r.cloud_bytes, cancel).map_err(|_| Error::Cloud)?
            != r.cloud_sha256
        {
            return Err(Error::Cloud);
        }
        Ok(())
    };
    verify_cloud()?;
    let surface = |g: Grid,
                   product: tiled_surface::Product,
                   name: &str|
     -> Result<cloud_dsm::Receipt, Error> {
        let policy = tiled_surface::Policy {
            cloud: cloud_dsm::Policy {
                cloud: cloud_policy,
                min_points: 1,
                min_coverage: 0.01,
                max_work_bytes: r.memory_bytes,
                min_z: -10_000.,
                max_z: 10_000.,
            },
            tile_side: 512,
            max_cells: 1_000_000_000,
            max_tiles: 100_000,
            scratch_bytes: r.disk_bytes,
            open_buckets: 32,
            product,
        };
        tiled_surface::build(
            File::open(r.cloud)?,
            &r.scratch.join(format!("{name}-buckets")),
            &r.scratch.join(format!("{name}.raw")),
            g,
            a,
            policy,
            stop,
        )
        .map_err(|e| match e {
            tiled_surface::Error::Cancelled => Error::Cancelled,
            tiled_surface::Error::Coverage => Error::Coverage,
            tiled_surface::Error::Limit => Error::Limit,
            _ => Error::Stage("DSM_FAILED"),
        })
    };
    let md_base = [
        ("VERTICAL_DATUM", datum.as_str()),
        ("SOFTWARE", "OpenVietGIS photogrammetry"),
    ];
    let raster =
        |name: &str, kind: &str, g: Grid, raw: &Path, coverage: f64| -> Result<Product, Error> {
            let file = format!("{name}.tif");
            let path = r.out.join(&file);
            let mut md = md_base.to_vec();
            md.push(("PRODUCT", kind));
            let bands = cog::raw_f32_bands(raw, g).map_err(|_| Error::Stage("COG_FAILED"))?;
            cog::write(
                &path,
                r.scratch,
                cog::Kind::Float32,
                g,
                epsg,
                &md,
                bands,
                stop,
            )
            .map_err(|e| match e {
                cog::Error::Cancelled => Error::Cancelled,
                _ => Error::Stage("COG_FAILED"),
            })?;
            verify_cog(&path, g, epsg, cog::Kind::Float32)?;
            let (bytes, sha256) = file_sha(&path)?;
            Ok(Product {
                kind: kind.into(),
                file,
                bytes,
                sha256,
                gsd: Some(g.gsd),
                width: Some(g.width),
                height: Some(g.height),
                extent: extent(g),
                coverage: Some(coverage),
                points: None,
                features: None,
            })
        };
    let mut products = Vec::new();

    // DSM: highest point per cell.
    progress(Stage::Dsm, 0, 1);
    let dsm_grid = regrid(r.extent, o.dsm_gsd)?;
    let dsm_raw = r.scratch.join("dsm.raw");
    let dsm = surface(dsm_grid, tiled_surface::Product::Dsm, "dsm")?;
    let cells = |q: u64, g: Grid| q as f64 / (f64::from(g.width) * f64::from(g.height));
    products.push(raster(
        "DSM",
        "dsm",
        dsm_grid,
        &dsm_raw,
        cells(dsm.covered, dsm_grid),
    )?);
    progress(Stage::Dsm, 1, 1);

    // DTM: lower envelope + progressive morphological filter, radius ~15 m.
    let mut dtm_raster = None;
    if o.dtm {
        progress(Stage::Dtm, 0, 1);
        let g = regrid(r.extent, o.dsm_gsd.max(0.1))?;
        let lower = surface(g, tiled_surface::Product::LowerEnvelope, "lower")?;
        let radius = (15. / g.gsd).ceil().clamp(2., 256.) as u16;
        let out = r.scratch.join("dtm.raw");
        let raster_in = Raster {
            path: &r.scratch.join("lower.raw"),
            sha256: &lower.sha256,
            grid: g,
            epsg,
            vertical_datum: &datum,
        };
        let q = tiled_dtm::build(
            &raster_in,
            &out,
            tiled_dtm::Policy {
                filter: pmf::Policy {
                    max_radius: radius,
                    initial_threshold_m: 0.2,
                    slope: 0.3,
                    max_threshold_m: 2.5,
                    max_work_bytes: r.memory_bytes,
                    max_cell_passes: u64::MAX,
                },
                tile_side: 512,
                max_cells: 1_000_000_000,
                max_tiles: 100_000,
                max_work_bytes: r.memory_bytes,
                max_output_bytes: r.disk_bytes,
                max_cell_passes: u64::MAX,
                min_coverage: 0.01,
            },
            stop,
        )
        .map_err(|e| match e {
            tiled_dtm::Error::Cancelled => Error::Cancelled,
            tiled_dtm::Error::Coverage => Error::Coverage,
            tiled_dtm::Error::Limit => Error::Limit,
            _ => Error::Stage("DTM_FAILED"),
        })?;
        let _ = fs::remove_file(r.scratch.join("lower.raw"));
        products.push(raster("DTM", "dtm", g, &out, cells(q.covered, g))?);
        dtm_raster = Some((out, g));
        progress(Stage::Dtm, 1, 1);
    }

    // Contours on the DTM, else on the DSM.
    let mut contours_geojson = false;
    if let Some(interval) = o.contour_interval_m {
        progress(Stage::Contours, 0, 1);
        let (raw, g) = dtm_raster.clone().unwrap_or((dsm_raw.clone(), dsm_grid));
        let mut shp = contour_export::Shapefile::create(r.out, "Contours", &wkt)
            .map_err(|_| Error::Stage("CONTOURS_FAILED"))?;
        let mut wgs = product_crs::wgs84_utm(epsg).then(Vec::new);
        let mut vertices = 0usize;
        let policy = contours::Policy {
            interval_m: interval,
            base_m: 0.,
            max_cells: 16_000_000,
            max_levels: 4096,
            max_segments: 50_000_000,
            max_work: 4_000_000_000,
        };
        let n = contour_export::from_raw(
            &raw,
            g,
            policy,
            |l| {
                if let Some(v) = wgs.as_mut() {
                    let s = contour_export::simplify(&l.points, g.gsd);
                    vertices += s.len();
                    // shortcut: a project layer import takes 16 MiB and 250k vertices per feature; larger sets keep the Shapefile only.
                    if vertices > 250_000 {
                        wgs = None;
                    } else {
                        v.push(contour_export::Line {
                            elevation: l.elevation,
                            points: s,
                        });
                    }
                }
                shp.push(&l)
            },
            stop,
        )
        .map_err(|e| match e {
            contour_export::Error::Cancelled => Error::Cancelled,
            contour_export::Error::Limit
            | contour_export::Error::Contour(contours::Error::Limit) => Error::Limit,
            _ => Error::Stage("CONTOURS_FAILED"),
        })?;
        let features = shp.finish().map_err(|_| Error::Stage("CONTOURS_FAILED"))?;
        if u64::from(features) != n {
            return Err(Error::Stage("CONTOURS_FAILED"));
        }
        if let Some(lines) = wgs.filter(|v| !v.is_empty()) {
            let text = contour_export::geojson_wgs84(&lines, epsg, 0.)
                .map_err(|_| Error::Stage("CONTOURS_FAILED"))?;
            let mut f = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(r.out.join("Contours.geojson"))?;
            f.write_all(text.as_bytes())?;
            f.sync_all()?;
            contours_geojson = true;
        }
        let shp_path = r.out.join("Contours.shp");
        let (bytes, sha256) = file_sha(&shp_path)?;
        let mut head = Vec::with_capacity(100);
        File::open(&shp_path)?.take(100).read_to_end(&mut head)?;
        if head.len() < 100
            || u64::from(u32::from_be_bytes(head[24..28].try_into().expect("4"))) * 2 != bytes
        {
            return Err(Error::Stage("CONTOURS_VERIFY"));
        }
        products.push(Product {
            kind: "contours".into(),
            file: "Contours.shp".into(),
            bytes,
            sha256,
            gsd: Some(g.gsd),
            width: None,
            height: None,
            extent: extent(g),
            coverage: None,
            points: None,
            features: Some(n),
        });
        progress(Stage::Contours, 1, 1);
    }

    // Orthomosaic on the DSM.
    if let Some(gsd) = o.ortho_gsd {
        let og = regrid(r.extent, gsd)?;
        let model = flight::reopen_model(r.model_root, model_sha256, r.registered, cancel)
            .map_err(|_| Error::Model)?;
        let (z0, z1) = (f64::from(dsm.min_z) - 1., f64::from(dsm.max_z) + 1.);
        // Optimized cameras stay in their frame; each ground point is mapped into it.
        let (candidates, ground, cameras) = match r.georef {
            Georef::Gcp(_) => (&model.views[..], None, a),
            Georef::Optimized { views, ground, .. } => (
                views,
                Some(ground),
                colmap_model::Alignment::translation([0.; 3]),
            ),
        };
        let mut views = Vec::new();
        let mut footprints = BTreeMap::new();
        for v in candidates {
            let f = match ground {
                None => {
                    let c = colmap_model::align(v, a).map_err(|_| Error::Model)?;
                    ortho_mosaic::footprint(&c, v.width, v.height, og, z0, z1)
                }
                Some(g) => ortho_mosaic::footprint_in(&v.camera, v.width, v.height, og, z0, z1, g),
            };
            if let Some(f) = f {
                footprints.insert(v.name.clone(), f);
                views.push(v.clone());
            }
        }
        if views.is_empty() {
            return Err(Error::Coverage);
        }
        let budget = r.memory_bytes.min(6 << 30);
        let mut source = jpeg_source::Source::from_model(
            &model.images,
            dsm_raw.clone(),
            dsm_grid.width,
            dsm_grid.height,
            &views,
            cameras,
            &footprints,
            jpeg_source::Policy {
                max_compressed_bytes: 128 << 20,
                max_decode_bytes: (budget / 2).min(2 << 30),
                cache_bytes: budget / 2,
                header: images::Limits {
                    max_header_bytes: 1 << 20,
                    max_side: 16384,
                    max_pixels: 80_000_000,
                },
            },
        )
        .map_err(|_| Error::Model)?;
        if let Some(g) = ground {
            source = source.with_ground(g.clone());
        }
        let path = r.out.join("Orthomosaic.tif");
        let mut md = md_base.to_vec();
        md.push(("PRODUCT", "orthomosaic"));
        let q = ortho_mosaic::build(
            &dsm_raw,
            dsm_grid,
            og,
            epsg,
            &md,
            &mut source,
            &path,
            r.scratch,
            ortho_mosaic::Policy {
                image_bytes: budget / 2,
                ..Default::default()
            },
            stop,
            |n, t| progress(Stage::Orthomosaic, n, t),
        )
        .map_err(|e| match e {
            ortho_mosaic::Error::Cancelled => Error::Cancelled,
            ortho_mosaic::Error::Source(super::pipeline::Error::Limit) => Error::Limit,
            _ => Error::Stage("ORTHO_FAILED"),
        })?;
        verify_cog(&path, og, epsg, cog::Kind::Rgba)?;
        let (bytes, sha256) = file_sha(&path)?;
        if bytes != q.bytes || sha256 != q.sha256 {
            return Err(Error::Stage("ORTHO_VERIFY"));
        }
        products.push(Product {
            kind: "orthomosaic".into(),
            file: "Orthomosaic.tif".into(),
            bytes,
            sha256,
            gsd: Some(gsd),
            width: Some(og.width),
            height: Some(og.height),
            extent: extent(og),
            coverage: None,
            points: None,
            features: None,
        });
    }

    // Point clouds: one pass, classified against the DTM when present.
    if o.las || o.ply {
        progress(Stage::PointCloud, 0, r.points);
        verify_cloud()?;
        let ground = match &dtm_raster {
            Some((raw, g)) => Some(Coarse::load(raw, *g)?),
            None => None,
        };
        let offset = [
            dsm_grid.origin_x.floor(),
            (dsm_grid.origin_y - f64::from(dsm_grid.height) * dsm_grid.gsd).floor(),
            f64::from(dsm.min_z).floor(),
        ];
        let mut las = if o.las {
            let f = OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .open(r.out.join("DenseCloud.las"))?;
            Some(
                las14::Writer::new(BufWriter::with_capacity(1 << 20, f), &wkt, 0.001, offset)
                    .map_err(|_| Error::Invalid)?,
            )
        } else {
            None
        };
        let mut ply = if o.ply {
            let mut f = BufWriter::with_capacity(
                1 << 20,
                OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(r.out.join("DenseCloud.ply"))?,
            );
            write!(
                f,
                "ply\nformat binary_little_endian 1.0\ncomment crs EPSG:{epsg}\ncomment vertical_datum {}\n\
element vertex {}\nproperty double x\nproperty double y\nproperty double z\n\
property uchar red\nproperty uchar green\nproperty uchar blue\nproperty uchar classification\nend_header\n",
                datum.replace(['\n', '\r'], " "),
                r.points
            )?;
            Some(f)
        } else {
            None
        };
        let mut seen = 0u64;
        let mut bad = None;
        let summary = fused_ply::visit_rgb(File::open(r.cloud)?, cloud_policy, stop, |xyz, rgb| {
            let p = transform(a, xyz);
            let class = match &ground {
                Some(c) if c.is_ground(p) => las14::GROUND,
                _ => las14::UNCLASSIFIED,
            };
            if let Some(w) = las.as_mut() {
                if let Err(e) = w.push(las14::Point {
                    xyz: p,
                    rgb: rgb.map(|v| u16::from(v) * 257),
                    class,
                }) {
                    bad = Some(e);
                    return Err(fused_ply::Error::Invalid);
                }
            }
            if let Some(f) = ply.as_mut() {
                let mut b = [0u8; 28];
                for i in 0..3 {
                    b[i * 8..i * 8 + 8].copy_from_slice(&p[i].to_le_bytes());
                }
                b[24..27].copy_from_slice(&rgb);
                b[27] = class;
                f.write_all(&b).map_err(fused_ply::Error::Io)?;
            }
            seen += 1;
            if seen % 1_000_000 == 0 {
                progress(Stage::PointCloud, seen, r.points);
            }
            Ok(())
        })
        .map_err(|e| match (e, bad) {
            (_, Some(las14::Error::Coordinate)) => Error::Limit,
            // Disk full or a failed write of DenseCloud.las/.ply is storage, not a bad cloud.
            (_, Some(las14::Error::Io(e))) | (fused_ply::Error::Io(e), _) => Error::Io(e),
            (fused_ply::Error::Cancelled, _) => Error::Cancelled,
            _ => Error::Cloud,
        })?;
        if summary.count != r.points || seen != r.points {
            return Err(Error::Cloud);
        }
        verify_cloud()?;
        if let Some(w) = las {
            let (q, out) = w.finish().map_err(|_| Error::Stage("LAS_FAILED"))?;
            let file = out.into_inner().map_err(|e| Error::Io(e.into_error()))?;
            file.sync_all()?;
            let h = las14::inspect(File::open(r.out.join("DenseCloud.las"))?)
                .map_err(|_| Error::Stage("LAS_VERIFY"))?;
            if h.points != q.points || h.version != (1, 4) || h.format != 7 || h.wkt != wkt {
                return Err(Error::Stage("LAS_VERIFY"));
            }
            let (bytes, sha256) = file_sha(&r.out.join("DenseCloud.las"))?;
            products.push(Product {
                kind: "las".into(),
                file: "DenseCloud.las".into(),
                bytes,
                sha256,
                gsd: None,
                width: None,
                height: None,
                extent: [q.min[0], q.min[1], q.max[0], q.max[1]],
                coverage: None,
                points: Some(q.points),
                features: Some(q.ground),
            });
            if o.laz {
                let laz = r.out.join("DenseCloud.laz");
                las14::compress(&r.out.join("DenseCloud.las"), &laz, &stop).map_err(
                    |e| match e {
                        las14::Error::Cancelled => Error::Cancelled,
                        las14::Error::Io(e) => Error::Io(e),
                        _ => Error::Stage("LAZ_VERIFY"),
                    },
                )?;
                let (bytes, sha256) = file_sha(&laz)?;
                products.push(Product {
                    kind: "laz".into(),
                    file: "DenseCloud.laz".into(),
                    bytes,
                    sha256,
                    gsd: None,
                    width: None,
                    height: None,
                    extent: [q.min[0], q.min[1], q.max[0], q.max[1]],
                    coverage: None,
                    points: Some(q.points),
                    features: Some(q.ground),
                });
            }
        }
        if let Some(f) = ply {
            let file = f.into_inner().map_err(|e| Error::Io(e.into_error()))?;
            file.sync_all()?;
            let (bytes, sha256) = file_sha(&r.out.join("DenseCloud.ply"))?;
            products.push(Product {
                kind: "ply".into(),
                file: "DenseCloud.ply".into(),
                bytes,
                sha256,
                gsd: None,
                width: None,
                height: None,
                extent: extent(dsm_grid),
                coverage: None,
                points: Some(r.points),
                features: None,
            });
        }
    }
    progress(Stage::Verify, 1, 1);
    if stop() {
        return Err(Error::Cancelled);
    }
    let manifest = Manifest {
        version: 1,
        epsg,
        vertical_datum: datum,
        crs_wkt: wkt,
        options: o,
        products,
        contours_geojson,
        optimized: match r.georef {
            Georef::Gcp(_) => None,
            Georef::Optimized {
                id, georef_sha256, ..
            } => Some(OptimizedSource {
                id: id.to_owned(),
                georef_sha256: georef_sha256.to_owned(),
            }),
        },
    };
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(r.out.join("products.json"))?;
    f.write_all(&serde_json::to_vec_pretty(&manifest).map_err(|_| Error::Invalid)?)?;
    f.sync_all()?;
    Ok(manifest)
}

/// DTM held at no more than 4 M cells for per-point ground tests.
struct Coarse {
    g: Grid,
    z: Vec<f32>,
    tolerance: f64,
}
impl Coarse {
    fn load(raw: &Path, g: Grid) -> Result<Self, Error> {
        let n = u64::from(g.width) * u64::from(g.height);
        let k = ((n as f64 / 4_000_000.).sqrt().ceil() as u32).max(1);
        let cg = Grid {
            gsd: g.gsd * f64::from(k),
            width: g.width.div_ceil(k),
            height: g.height.div_ceil(k),
            ..g
        };
        let mut sum = vec![0f64; cg.width as usize * cg.height as usize];
        let mut cnt = vec![0u32; sum.len()];
        let mut f = std::io::BufReader::with_capacity(1 << 20, File::open(raw)?);
        let mut row = vec![0u8; g.width as usize * 4];
        for y in 0..g.height {
            f.read_exact(&mut row)?;
            for (x, b) in row.chunks_exact(4).enumerate() {
                let v = f32::from_le_bytes(b.try_into().expect("4 bytes"));
                if v.is_finite() {
                    let i = (y / k) as usize * cg.width as usize + x / k as usize;
                    sum[i] += f64::from(v);
                    cnt[i] += 1;
                }
            }
        }
        let z = sum
            .iter()
            .zip(&cnt)
            .map(|(s, c)| {
                if *c == 0 {
                    f32::NAN
                } else {
                    (s / f64::from(*c)) as f32
                }
            })
            .collect();
        Ok(Self {
            g: cg,
            z,
            tolerance: (cg.gsd * 0.5).max(0.3),
        })
    }
    fn is_ground(&self, p: [f64; 3]) -> bool {
        let x = ((p[0] - self.g.origin_x) / self.g.gsd).floor();
        let y = ((self.g.origin_y - p[1]) / self.g.gsd).floor();
        if x < 0. || y < 0. || x >= f64::from(self.g.width) || y >= f64::from(self.g.height) {
            return false;
        }
        let v = self.z[y as usize * self.g.width as usize + x as usize];
        v.is_finite() && (p[2] - f64::from(v)).abs() <= self.tolerance
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn regrid_and_coarse_ground_test() {
        let e = Grid {
            origin_x: 500000.,
            origin_y: 1200000.,
            gsd: 0.05,
            width: 1000,
            height: 500,
        };
        let g = regrid(e, 0.1).unwrap();
        assert_eq!((g.width, g.height), (500, 250));
        assert_eq!(extent(g), [500000., 1199975., 500050., 1200000.]);
        assert!(regrid(e, 0.).is_err());
        let d = std::env::temp_dir().join(format!("ovg-products-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&d).unwrap();
        let raw = d.join("dtm.raw");
        let small = Grid {
            width: 4,
            height: 2,
            gsd: 1.,
            ..e
        };
        fs::write(
            &raw,
            [10f32, 10., 10., f32::NAN, 10., 10., 10., 10.]
                .iter()
                .flat_map(|v| v.to_le_bytes())
                .collect::<Vec<_>>(),
        )
        .unwrap();
        let c = Coarse::load(&raw, small).unwrap();
        assert!(c.is_ground([500000.5, 1199999.5, 10.2]));
        assert!(!c.is_ground([500000.5, 1199999.5, 12.]));
        assert!(!c.is_ground([500003.5, 1199999.5, 10.]));
        assert!(!c.is_ground([499999., 1199999.5, 10.]));
        fs::remove_dir_all(d).unwrap();
    }
}
