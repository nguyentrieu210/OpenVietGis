//! File side of the georeference job: camera metadata of the staged photos, tie
//! tracks of a saved model, user geoid grids (GTX) and PPK priors. The host
//! validates paths; every read is bounded.
use super::{
    colmap_model::View,
    exif,
    geodesy::{self, Height},
    georef::{self, CameraPrior, Tracks},
    gnss_ppk, ppk,
    vertical_grid::Grid,
    xmp::{self, PositionClass},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Io,
    Invalid,
    Limit,
    Cancelled,
    Ppk(ppk::Error),
    Pos(gnss_ppk::Error),
}
impl Error {
    pub fn code(self) -> &'static str {
        match self {
            Self::Io => "STORAGE_UNAVAILABLE",
            Self::Invalid => "GEOREF_INVALID_INPUT",
            Self::Limit => "RESOURCE_LIMIT",
            Self::Cancelled => "CANCELLED",
            Self::Ppk(ppk::Error::Count) => "PPK_EVENT_COUNT",
            Self::Ppk(ppk::Error::Order) => "PPK_EVENT_ORDER",
            Self::Ppk(_) => "PPK_INVALID_INPUT",
            Self::Pos(_) => "PPK_INVALID_POS",
        }
    }
}
pub fn sha256(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}
/// Whole file up to `cap` bytes, or only its first `cap` bytes with `prefix`.
pub fn read_file(p: &Path, cap: u64, prefix: bool) -> Result<Vec<u8>, Error> {
    let m = fs::symlink_metadata(p).map_err(|_| Error::Io)?;
    if !m.file_type().is_file() {
        return Err(Error::Invalid);
    }
    if !prefix && m.len() > cap {
        return Err(Error::Limit);
    }
    let mut b = Vec::new();
    File::open(p)
        .and_then(|f| f.take(cap).read_to_end(&mut b))
        .map_err(|_| Error::Io)?;
    Ok(b)
}
/// One staged photo: model view id when registered, capture time, drone XMP and
/// the camera position prior derived from them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CameraRef {
    pub name: String,
    pub view_id: Option<u32>,
    pub captured_ns: Option<i64>,
    pub drone: Option<xmp::Drone>,
    pub prior: Option<xmp::PositionPrior>,
    /// Malformed metadata left out of this row: EXIF_INVALID, EXIF_TIME_INVALID, XMP_INVALID.
    pub warnings: Vec<String>,
    /// EXIF camera identity, used only to group intrinsics in the job.
    #[serde(skip)]
    pub sensor: exif::Sensor,
}
pub const HEADER_BYTES: u64 = 256 << 10;
/// The listed photos in order, each a (model image name, original JPEG) pair from
/// the host's reviewed source list; nothing else is read.
pub fn camera_refs(
    files: &[(String, PathBuf)],
    views: &[View],
    mut stop: impl FnMut() -> bool,
) -> Result<Vec<CameraRef>, Error> {
    if !(1..=100_000).contains(&files.len()) {
        return Err(Error::Limit);
    }
    let ids: HashMap<&str, u32> = views.iter().map(|v| (v.name.as_str(), v.id)).collect();
    files
        .iter()
        .map(|(name, path)| {
            if stop() {
                return Err(Error::Cancelled);
            }
            let b = read_file(path, HEADER_BYTES, true)?;
            // Metadata is optional: unreadable parts are left empty and reported per image.
            let meta = exif::jpeg(&b, HEADER_BYTES as usize);
            let drone = xmp::jpeg(&b, HEADER_BYTES as usize);
            let warnings = [
                (meta.is_err(), "EXIF_INVALID"),
                (
                    matches!(&meta, Ok(Some(m)) if m.captured_error.is_some()),
                    "EXIF_TIME_INVALID",
                ),
                (drone.is_err(), "XMP_INVALID"),
            ]
            .into_iter()
            .filter(|w| w.0)
            .map(|w| w.1.to_owned())
            .collect();
            let meta = meta.ok().flatten().unwrap_or_default();
            let drone = drone.ok().flatten();
            Ok(CameraRef {
                view_id: ids.get(name.as_str()).copied(),
                captured_ns: meta.captured_ns,
                prior: xmp::prior(meta.gps, drone),
                drone,
                name: name.clone(),
                warnings,
                sensor: meta.sensor,
            })
        })
        .collect()
}
/// Priors from photo metadata. DJI RTK heights are ellipsoidal; plain GNSS
/// altitudes are taken as orthometric (EGM96) unless `height` says otherwise.
pub fn metadata_priors(refs: &[CameraRef], height: Option<Height>) -> Vec<CameraPrior> {
    refs.iter()
        .filter_map(|r| {
            r.prior.map(|prior| CameraPrior {
                name: r.name.clone(),
                height: height.unwrap_or(
                    if matches!(
                        prior.class,
                        PositionClass::RtkFixed | PositionClass::RtkFloat
                    ) {
                        Height::Ellipsoidal
                    } else {
                        Height::Orthometric
                    },
                ),
                prior,
            })
        })
        .collect()
}
/// Tie tracks of `model-text` (its digest was verified when the model reopened).
pub fn load_tracks(model_root: &Path, views: &[View], max_points: usize) -> Result<Tracks, Error> {
    let text = |name: &str, cap: u64| {
        String::from_utf8(read_file(
            &model_root.join("model-text").join(name),
            cap,
            false,
        )?)
        .map_err(|_| Error::Invalid)
    };
    georef::parse_tracks(
        views,
        &text("images.txt", 256 << 20)?,
        &text("points3D.txt", 512 << 20)?,
        max_points,
    )
    .map_err(|e| {
        if e == georef::Error::Limit {
            Error::Limit
        } else {
            Error::Invalid
        }
    })
}
/// A user-supplied geoid grid; never bundled.
pub struct Geoid {
    pub sha256: String,
    bounds: [f64; 4],
    cols: u32,
    rows: u32,
    data: Vec<f32>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GeoidInfo {
    pub sha256: String,
    pub west: f64,
    pub south: f64,
    pub east: f64,
    pub north: f64,
    pub cols: u32,
    pub rows: u32,
}
impl Geoid {
    pub fn parse(bytes: &[u8]) -> Result<Self, Error> {
        let (bounds, cols, rows, data) = geodesy::read_gtx(bytes).map_err(|_| Error::Invalid)?;
        Ok(Self {
            sha256: sha256(bytes),
            bounds,
            cols,
            rows,
            data,
        })
    }
    pub fn grid(&self) -> Grid<'_> {
        let [west, south, dx, dy] = self.bounds;
        Grid {
            west,
            south,
            dx,
            dy,
            width: self.cols,
            height: self.rows,
            separation: &self.data,
            sigma_m: 0.,
        }
    }
    pub fn info(&self) -> GeoidInfo {
        let [west, south, dx, dy] = self.bounds;
        GeoidInfo {
            sha256: self.sha256.clone(),
            west,
            south,
            east: west + dx * f64::from(self.cols - 1),
            north: south + dy * f64::from(self.rows - 1),
            cols: self.cols,
            rows: self.rows,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PpkOptions {
    /// Match DJI Timestamp.MRK events; otherwise photo time + `offset_s`.
    pub mrk: bool,
    /// GPST minus camera clock read as UTC, seconds (zone, leap seconds, bias).
    pub offset_s: f64,
    pub allow_float: bool,
    pub max_gap_s: f64,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PpkPriors {
    pub options: PpkOptions,
    pub pos_sha256: String,
    pub mrk_sha256: Option<String>,
    pub priors: Vec<CameraPrior>,
    pub missing: Vec<String>,
}
/// GPS epoch 1980-01-06 in Unix seconds; EXIF capture times are Unix-like.
const GPS_EPOCH_UNIX_S: i64 = 315_964_800;
pub fn ppk_priors(
    pos: &[u8],
    mrk: Option<&[u8]>,
    refs: &[CameraRef],
    o: PpkOptions,
) -> Result<PpkPriors, Error> {
    // NaN and infinities fail both range checks.
    let ok = o.offset_s.abs() <= 172_800.
        && (0.01..=60.).contains(&o.max_gap_s)
        && o.mrk == mrk.is_some();
    if !ok {
        return Err(Error::Invalid);
    }
    let policy = gnss_ppk::Policy {
        max_epochs: 1_000_000,
        max_bytes: 256 << 20,
        min_satellites: 5,
        max_age_s: 30.,
        min_fixed_ratio: 3.,
    };
    let epochs = gnss_ppk::read(pos, policy).map_err(Error::Pos)?;
    let events = mrk
        .map(|b| {
            std::str::from_utf8(b)
                .map_err(|_| Error::Ppk(ppk::Error::Invalid))
                .and_then(|s| ppk::parse_mrk(s).map_err(Error::Ppk))
        })
        .transpose()?;
    let photos: Vec<(String, Option<i64>)> = refs
        .iter()
        .map(|r| {
            (
                r.name.clone(),
                r.captured_ns
                    .and_then(|t| t.checked_sub(GPS_EPOCH_UNIX_S * 1_000_000_000)),
            )
        })
        .collect();
    let timing = match &events {
        Some(e) => ppk::Timing::Mrk(e),
        None => ppk::Timing::PhotoTime {
            offset_ns: (o.offset_s * 1e9).round() as i64,
        },
    };
    let p = ppk::Policy {
        max_gap_ns: (o.max_gap_s * 1e9).round() as i64,
        allow_float: o.allow_float,
    };
    let (priors, missing) = ppk::camera_priors(&epochs, &photos, timing, p).map_err(Error::Ppk)?;
    Ok(PpkPriors {
        options: o,
        pos_sha256: sha256(pos),
        mrk_sha256: mrk.map(sha256),
        priors,
        missing,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::photogrammetry::colmap_model;
    #[test]
    fn ppk_from_pos_text_and_photo_times() {
        // RTKLIB LLH at 1 Hz, fixed, flying north; photos at whole seconds UTC+7.
        let mut pos = String::from("% GPST latitude(deg) longitude(deg) height(m) Q ns sdn(m) sde(m) sdu(m) sdne(m) sdeu(m) sdun(m) age(s) ratio\n");
        for s in 0..20 {
            pos.push_str(&format!(
                "2048 {}.000 {:.9} 105.8 120.0 1 15 0.010 0.010 0.020 0 0 0 1.0 9.9\n",
                3600 + s,
                21. + 1e-5 * f64::from(s)
            ));
        }
        let gpst_unix_s = GPS_EPOCH_UNIX_S + 2048 * 604_800 + 3600;
        let refs: Vec<CameraRef> = [2.5, 7.25, 30.]
            .iter()
            .enumerate()
            .map(|(i, t)| CameraRef {
                name: format!("image_{:06}.jpg", i + 1),
                view_id: Some(i as u32 + 1),
                captured_ns: Some(((gpst_unix_s as f64 + t + 7. * 3600. - 18.) * 1e9) as i64),
                drone: None,
                prior: None,
                warnings: Vec::new(),
                sensor: Default::default(),
            })
            .collect();
        let o = PpkOptions {
            mrk: false,
            offset_s: -7. * 3600. + 18.,
            allow_float: false,
            max_gap_s: 1.5,
        };
        let r = ppk_priors(pos.as_bytes(), None, &refs, o).unwrap();
        assert_eq!(r.missing, ["image_000003.jpg"]);
        let p = r.priors[1].prior;
        assert!(
            (p.lat - (21. + 7.25e-5)).abs() < 1e-10 && (p.altitude_m.unwrap() - 120.).abs() < 1e-6,
            "{p:?}"
        );
        assert_eq!(
            (p.class, r.priors[1].height),
            (PositionClass::PpkFixed, Height::Ellipsoidal)
        );
        assert!((p.sigma_m[2] - 0.02).abs() < 1e-9);
        assert_eq!(
            ppk_priors(pos.as_bytes(), Some(&b"x"[..]), &refs, o).err(),
            Some(Error::Invalid)
        );
        assert_eq!(
            ppk_priors(b"bad", None, &refs, o).err().map(Error::code),
            Some("PPK_INVALID_POS")
        );
    }
    #[test]
    fn geoid_grid_and_tracks_from_files() {
        let mut b = Vec::new();
        [20.5f64, 105.5, 0.5, 0.5]
            .iter()
            .for_each(|v| b.extend(v.to_be_bytes()));
        b.extend(3i32.to_be_bytes());
        b.extend(2i32.to_be_bytes());
        [-20f32, -21., -22., -23., -24., -25.]
            .iter()
            .for_each(|v| b.extend(v.to_be_bytes()));
        let g = Geoid::parse(&b).unwrap();
        let i = g.info();
        assert_eq!(
            (i.west, i.south, i.east, i.north, i.cols, i.rows),
            (105.5, 20.5, 106., 21.5, 2, 3)
        );
        assert!((g.grid().interpolate(105.75, 20.5).unwrap() + 20.5).abs() < 1e-6);
        assert!(Geoid::parse(&b[..b.len() - 1]).is_err());

        let dir = std::env::temp_dir().join(format!("ovg-georef-io-{}", std::process::id()));
        fs::create_dir_all(dir.join("model-text")).unwrap();
        let cams = "1 PINHOLE 100 100 100 100 50 50\n";
        let imgs = "1 1 0 0 0 0 0 10 1 a.jpg\n10 20 1 30 40 2\n2 1 0 0 0 1 0 10 1 b.jpg\n11 21 1 31 41 -1\n";
        fs::write(dir.join("model-text/images.txt"), imgs).unwrap();
        fs::write(
            dir.join("model-text/points3D.txt"),
            "1 0 0 0 1 2 3 0.5 1 0 2 0\n2 1 1 1 4 5 6 0.4 1 1\n",
        )
        .unwrap();
        let views = colmap_model::parse(cams, imgs, 10).unwrap();
        let t = load_tracks(&dir, &views, 10).unwrap();
        assert_eq!((t.points.len(), t.obs.len()), (2, 3));
        assert_eq!(
            load_tracks(&dir, &views[..1], 10).err(),
            Some(Error::Invalid)
        );
        let one = [("a.jpg".to_owned(), dir.join("image_000001.jpg"))];
        let refs = camera_refs(&one, &views, || false);
        assert_eq!(refs.err(), Some(Error::Io));
        // Malformed EXIF is reported on its row; the XMP position still makes a prior.
        let xmp = br#"drone-dji:GpsLatitude="21" drone-dji:GpsLongitude="105""#;
        let ns = b"http://ns.adobe.com/xap/1.0/\0";
        let mut j = vec![0xff, 0xd8, 0xff, 0xe1, 0, 10];
        j.extend(b"Exif\0\0XX");
        j.extend([0xff, 0xe1]);
        j.extend(((xmp.len() + ns.len() + 2) as u16).to_be_bytes());
        j.extend(ns);
        j.extend(xmp);
        j.extend([0xff, 0xda]);
        fs::write(dir.join("image_000001.jpg"), &j).unwrap();
        let r = camera_refs(&one, &views, || false).unwrap();
        assert_eq!(r[0].warnings, ["EXIF_INVALID"]);
        assert_eq!(r[0].view_id, Some(1));
        assert_eq!(r[0].prior.map(|p| (p.lon, p.lat)), Some((105., 21.)));
        assert_eq!(
            camera_refs(&one, &views, || true).err(),
            Some(Error::Cancelled)
        );
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            metadata_priors(
                &[CameraRef {
                    name: "a".into(),
                    view_id: None,
                    captured_ns: None,
                    drone: None,
                    prior: None,
                    warnings: Vec::new(),
                    sensor: Default::default(),
                }],
                None
            ),
            Vec::new()
        );
    }
    #[test]
    fn camera_refs_reads_listed_originals_and_matches_model_names() {
        let dir = std::env::temp_dir().join(format!("ovg-camera-refs-{}", std::process::id()));
        let dcim = dir.join("flight").join("DCIM");
        fs::create_dir_all(&dcim).unwrap();
        let views = colmap_model::parse(
            "1 PINHOLE 100 100 100 100 50 50\n",
            "7 1 0 0 0 0 0 10 1 b.jpg\n\n3 1 0 0 0 1 0 10 1 a.jpg\n\n",
            10,
        )
        .unwrap();
        // Originals keep their own names and folder; the host pairs them with model names.
        let originals = ["DJI_0002.JPG", "DJI_0001.JPG", "DJI_0003.JPG"].map(|n| dcim.join(n));
        for p in &originals {
            fs::write(p, [0xff, 0xd8, 0xff, 0xda]).unwrap();
        }
        let files: Vec<(String, PathBuf)> = ["a.jpg", "b.jpg", "c.jpg"]
            .iter()
            .zip(&originals)
            .map(|(n, p)| ((*n).to_owned(), p.clone()))
            .collect();
        let r = camera_refs(&files, &views, || false).unwrap();
        assert_eq!(
            r.iter()
                .map(|c| (c.name.as_str(), c.view_id))
                .collect::<Vec<_>>(),
            [("a.jpg", Some(3)), ("b.jpg", Some(7)), ("c.jpg", None)]
        );
        assert!(r.iter().all(|c| c.warnings.is_empty() && c.prior.is_none()));
        assert_eq!(camera_refs(&[], &views, || false).err(), Some(Error::Limit));
        let mut calls = 0;
        let stop = || {
            calls += 1;
            calls > 1
        };
        assert_eq!(
            camera_refs(&files, &views, stop).err(),
            Some(Error::Cancelled)
        );
        #[cfg(unix)]
        {
            let link = dir.join("link.jpg");
            std::os::unix::fs::symlink(&originals[0], &link).unwrap();
            let linked = [("a.jpg".to_owned(), link)];
            assert_eq!(
                camera_refs(&linked, &views, || false).err(),
                Some(Error::Invalid)
            );
        }
        fs::remove_dir_all(&dir).unwrap();
    }
}
