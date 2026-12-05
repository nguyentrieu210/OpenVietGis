//! Existing unified scene IPC adapter for the bounded native COPC reader.
//! The file is the host's private immutable snapshot; no user paths or URLs.
//! XY is transformed only from an explicitly declared WGS84/UTM CRS.
//! Z is unchanged and must be explicitly confirmed as WGS84 ellipsoid metres.
use ovg_native_providers::remote_copc::{Budget, View, ViewSession};
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    fs::File,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
use uuid::Uuid;

type R<T> = Result<T, &'static str>;
const CACHE: usize = 8 << 20;
pub const MAX_POINTS: usize = 16_384;
const MAX_DECODE: usize = 262_144;
const MAX_READ: u64 = 16 << 20;
const HEADER: u16 = 56;

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Read {
        session: Uuid,
        generation: u64,
        bounds: [f64; 6],
        width: u32,
        height: u32,
        assert_ellipsoid: bool,
    },
    Release {
        session: Uuid,
    },
}
#[derive(Debug, Serialize)]
pub struct Metadata {
    pub version: u8,
    pub center: [f64; 2],
    pub zoom: f64,
    pub has_rgb: bool,
    pub source_epsg: u32,
    pub max_points: usize,
}
pub struct Scene {
    reader: ViewSession<File>,
    actual: [f64; 6],
    active: Option<(Uuid, u64)>,
    retired: VecDeque<Uuid>,
    serial: u64,
}
fn valid_bounds(b: [f64; 6]) -> bool {
    b.iter().all(|v| v.is_finite()) && (0..3).all(|i| b[i] <= b[i + 3])
}
fn geographic(b: [f64; 6]) -> bool {
    valid_bounds(b)
        && b[0] >= -180.
        && b[3] <= 180.
        && b[1] >= -85.
        && b[4] <= 85.
        && b[2] >= -12000.
        && b[5] <= 100000.
}
fn supported_crs(epsg: u32) -> bool {
    epsg == 4326 || (32601..=32660).contains(&epsg) || (32701..=32760).contains(&epsg)
}
fn utm(epsg: u32) -> bool {
    epsg != 4326 && supported_crs(epsg)
}
// This is an authority consistency check for the restricted WKT profile,
// not a general WKT parser or a datum transformation. A projected cloud
// without matching top-level authority is not placed on the globe.
fn crs_matches(epsg: u32, wkt: Option<&str>) -> bool {
    if !supported_crs(epsg) {
        return false;
    }
    let Some(wkt) = wkt else {
        return epsg == 4326;
    };
    let v: String = wkt.chars().filter(|c| !c.is_whitespace()).collect();
    let start = if utm(epsg) {
        v.starts_with("PROJCS[") || v.starts_with("PROJCRS[")
    } else {
        v.starts_with("GEOGCS[") || v.starts_with("GEOGCRS[")
    };
    start
        && (v.ends_with(&format!(",AUTHORITY[\"EPSG\",\"{epsg}\"]]"))
            || v.ends_with(&format!(",ID[\"EPSG\",{epsg}]]")))
}
fn lonlat(epsg: u32, x: f64, y: f64) -> R<[f64; 2]> {
    if epsg == 4326 {
        if x.is_finite()
            && y.is_finite()
            && (-180. ..=180.).contains(&x)
            && (-85. ..=85.).contains(&y)
        {
            Ok([x, y])
        } else {
            Err("COPC_CRS_OUT_OF_RANGE")
        }
    } else if utm(epsg) {
        ovg_processing::photogrammetry::preview::lonlat(epsg as u16, x, y)
            .map_err(|_| "COPC_CRS_OUT_OF_RANGE")
    } else {
        Err("COPC_CRS_UNSUPPORTED")
    }
}
fn metadata(epsg: u32, actual: [f64; 6], wkt: Option<&str>, rgb: bool) -> R<Metadata> {
    if !crs_matches(epsg, wkt)
        || !valid_bounds(actual)
        || actual[2] < -12000.
        || actual[5] > 100000.
    {
        return Err("COPC_CRS_UNSUPPORTED");
    }
    let center = lonlat(
        epsg,
        (actual[0] + actual[3]) * 0.5,
        (actual[1] + actual[4]) * 0.5,
    )?;
    let corners = [
        lonlat(epsg, actual[0], actual[1])?,
        lonlat(epsg, actual[3], actual[1])?,
        lonlat(epsg, actual[0], actual[4])?,
        lonlat(epsg, actual[3], actual[4])?,
    ];
    let span = corners
        .iter()
        .map(|p| 2. * (p[0] - center[0]).abs().max((p[1] - center[1]).abs()))
        .fold(0f64, f64::max);
    if span > 4. || center[1].abs() > 85. {
        return Err("COPC_SCENE_EXTENT_UNSUPPORTED");
    }
    let zoom = (180. / span.max(0.000025)).log2().clamp(8., 21.);
    Ok(Metadata {
        version: 1,
        center,
        zoom,
        has_rgb: rgb,
        source_epsg: epsg,
        max_points: MAX_POINTS,
    })
}
// The camera window is an approximate geographic rectangle, not a certified
// frustum. Sample the perimeter in the existing UTM forward projection and
// pad it before native-node selection; exact geographic filtering follows.
fn native_window(epsg: u32, b: [f64; 6], actual: [f64; 6]) -> R<Option<[f64; 6]>> {
    if !geographic(b) || b[3] - b[0] > 4.00000002 || b[4] - b[1] > 4.00000002 {
        return Err("INVALID_COPC_CAMERA_QUERY");
    }
    let mut out = b;
    if utm(epsg) {
        let south = epsg >= 32701;
        let zone = if south { epsg - 32700 } else { epsg - 32600 };
        let meridian = f64::from(zone) * 6. - 183.;
        let left = b[0].max(meridian - 6.);
        let right = b[3].min(meridian + 6.);
        let bottom = b[1].max(if south { -80. } else { 0. });
        let top = b[4].min(if south { 0. } else { 84. });
        if left > right || bottom > top {
            return Ok(None);
        }
        let mut lo = [f64::INFINITY; 2];
        let mut hi = [f64::NEG_INFINITY; 2];
        for i in 0..=4 {
            for j in 0..=4 {
                let lon = left + (right - left) * f64::from(i) / 4.;
                let lat = bottom + (top - bottom) * f64::from(j) / 4.;
                let xy = ovg_processing::photogrammetry::xyz::forward(epsg as u16, lon, lat)
                    .ok_or("COPC_CRS_OUT_OF_RANGE")?;
                for k in 0..2 {
                    lo[k] = lo[k].min(xy[k]);
                    hi[k] = hi[k].max(xy[k]);
                }
            }
        }
        let pad = 1. + 0.02 * (hi[0] - lo[0]).max(hi[1] - lo[1]);
        out = [
            lo[0] - pad,
            lo[1] - pad,
            b[2],
            hi[0] + pad,
            hi[1] + pad,
            b[5],
        ];
    } else if epsg != 4326 {
        return Err("COPC_CRS_UNSUPPORTED");
    }
    for i in 0..3 {
        out[i] = out[i].max(actual[i]);
        out[i + 3] = out[i + 3].min(actual[i + 3]);
        if out[i] > out[i + 3] {
            return Ok(None);
        }
    }
    Ok(Some(out))
}
fn u32out(out: &mut Vec<u8>, n: usize) {
    out.extend((n as u32).to_le_bytes());
}
// v2 record (36 bytes): XYZ f64, RGB u16x3, intensity u16, ASPRS class u8, return number u8, 2 zero bytes.
type Row = ([f64; 3], Option<[u16; 3]>, u16, u8, u8);
fn packet(
    points: &[Row],
    rgb: bool,
    s: &ovg_native_providers::remote_copc::QueryStats,
) -> R<Vec<u8>> {
    if points.len() > MAX_POINTS || s.target_level < 0 || s.target_level > 24 {
        return Err("INVALID_COPC_FRAME");
    }
    let mut out = Vec::with_capacity(HEADER as usize + points.len() * 36);
    out.extend(b"OVGC");
    out.extend(2u16.to_le_bytes());
    out.extend(HEADER.to_le_bytes());
    out.extend((u32::from(s.limited) | u32::from(rgb) << 1).to_le_bytes());
    u32out(&mut out, points.len());
    u32out(&mut out, s.target_level as usize);
    u32out(&mut out, s.selected_nodes);
    u32out(&mut out, s.examined_points);
    u32out(&mut out, s.decoded_points);
    u32out(&mut out, s.cache_hits);
    out.extend(0u32.to_le_bytes());
    out.extend(s.compressed_bytes.to_le_bytes());
    out.extend((s.cache_bytes as u64).to_le_bytes());
    for (xyz, color, intensity, class, returns) in points {
        if rgb != color.is_some() {
            return Err("INVALID_COPC_COLOR");
        }
        for v in xyz {
            out.extend(v.to_le_bytes());
        }
        for v in color.unwrap_or([0; 3]) {
            out.extend(v.to_le_bytes());
        }
        out.extend(intensity.to_le_bytes());
        out.extend([*class, *returns, 0, 0]);
    }
    Ok(out)
}
impl Scene {
    pub fn open(path: &Path, len: u64, header: &las::Header) -> R<Self> {
        let file = File::open(path).map_err(|_| "INVALID_COPC")?;
        let reader =
            ViewSession::open(file, len, CACHE).map_err(|_| "COPC_STREAM_PROFILE_UNSUPPORTED")?;
        let b = header.bounds();
        let actual = [b.min.x, b.min.y, b.min.z, b.max.x, b.max.y, b.max.z];
        if !valid_bounds(actual) || reader.info().points != header.number_of_points() {
            return Err("INVALID_COPC");
        }
        Ok(Self {
            reader,
            actual,
            active: None,
            retired: VecDeque::new(),
            serial: 0,
        })
    }
    pub fn metadata(&self, epsg: u32) -> R<Metadata> {
        metadata(
            epsg,
            self.actual,
            self.reader.info().crs_wkt.as_deref(),
            self.reader.info().has_rgb,
        )
    }
    fn remember_retired(&mut self, id: Uuid) {
        if !self.retired.contains(&id) {
            self.retired.push_back(id);
        }
        if self.retired.len() > 32 {
            self.retired.pop_front();
        }
    }
    fn retire(&mut self, id: Uuid) {
        self.reader.clear_cache();
        self.remember_retired(id);
        self.active = None;
    }
    pub fn run(&mut self, epsg: u32, request: Request, cancel: &AtomicBool) -> R<Vec<u8>> {
        if cancel.load(Ordering::Acquire) {
            return Err("CANCELLED");
        }
        let meta = self.metadata(epsg)?;
        match request {
            Request::Release { session } => {
                if session.is_nil() {
                    return Err("INVALID_COPC_CAMERA_QUERY");
                }
                if self.active.is_some_and(|(id, _)| id == session) {
                    self.retire(session);
                } else {
                    self.remember_retired(session);
                }
                return Ok(vec![]);
            }
            Request::Read {
                session,
                generation,
                bounds,
                width,
                height,
                assert_ellipsoid,
            } => {
                if session.is_nil()
                    || generation == 0
                    || !assert_ellipsoid
                    || !(1..=4096).contains(&width)
                    || !(1..=4096).contains(&height)
                {
                    return Err("INVALID_COPC_CAMERA_QUERY");
                }
                if self.retired.contains(&session) {
                    return Err("STALE_COPC_VIEW");
                }
                if let Some((id, last)) = self.active {
                    if id == session && generation <= last {
                        return Err("STALE_COPC_VIEW");
                    }
                    if id != session {
                        self.retire(id);
                    }
                }
                self.active = Some((session, generation));
                self.serial = self.serial.checked_add(1).ok_or("RESOURCE_LIMIT")?;
                let Some(b) = native_window(epsg, bounds, self.actual)? else {
                    return packet(&[], meta.has_rgb, &Default::default());
                };
                // Use the VIEW extent, not the data-clipped extent: zooming out
                // must coarsen LOD even when the full cloud fits in the view.
                let (sx, sy) = if utm(epsg) {
                    let lat = (bounds[1] + bounds[4]) * 0.5;
                    (111320. * lat.to_radians().cos().abs(), 111320.)
                } else {
                    (1., 1.)
                };
                let spacing = (2.
                    * ((bounds[3] - bounds[0]) * sx / f64::from(width))
                        .max((bounds[4] - bounds[1]) * sy / f64::from(height)))
                .max(if utm(epsg) { 0.0001 } else { 1e-10 });
                let view = View {
                    generation: self.serial,
                    bounds: b,
                    target_spacing: spacing,
                    max_level: 16,
                };
                let result = self
                    .reader
                    .query_view(
                        view,
                        Budget {
                            max_points: MAX_POINTS,
                            max_examined_points: MAX_DECODE,
                            max_read_bytes: MAX_READ,
                            max_selected_nodes: 1024,
                        },
                        cancel,
                    )
                    .map_err(|e| {
                        if cancel.load(Ordering::Acquire) {
                            "CANCELLED"
                        } else if e.to_string().contains("RESOURCE_LIMIT") {
                            "POINT_DENSITY_LIMIT"
                        } else {
                            "INVALID_COPC_VIEW"
                        }
                    })?;
                let mut points = Vec::with_capacity(result.points.len());
                for (i, p) in result.points.into_iter().enumerate() {
                    if i % 256 == 0 && cancel.load(Ordering::Acquire) {
                        return Err("CANCELLED");
                    }
                    let [lon, lat] = lonlat(epsg, p.xyz[0], p.xyz[1])?;
                    let xyz = [lon, lat, p.xyz[2]];
                    if (0..3).all(|k| xyz[k] >= bounds[k] && xyz[k] <= bounds[k + 3]) {
                        points.push((xyz, p.rgb, p.intensity, p.classification, p.return_number));
                    }
                }
                if cancel.load(Ordering::Acquire) {
                    return Err("CANCELLED");
                }
                packet(&points, meta.has_rgb, &result.stats)
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn utm_preview_and_camera_window_are_explicitly_scoped() {
        let wkt = "PROJCS[\"WGS 84 / UTM zone 48N\",AUTHORITY[\"EPSG\",\"32648\"]]";
        let b = [499900., 1199900., 100., 500100., 1200100., 140.];
        assert!(metadata(32648, b, Some(wkt), true).is_ok());
        assert!(metadata(32649, b, Some(wkt), true).is_err());
        assert!(metadata(32648, b, None, true).is_err());
        let m = metadata(32648, b, Some(wkt), true).unwrap();
        assert!((m.center[0] - 105.).abs() < 1e-8);
        let [x, y] = m.center;
        let q = native_window(
            32648,
            [
                x - 0.0001,
                y - 0.0001,
                -12000.,
                x + 0.0001,
                y + 0.0001,
                100000.,
            ],
            b,
        )
        .unwrap()
        .unwrap();
        assert!(q[0] < 500000. && q[3] > 500000. && q[1] < 1200000. && q[4] > 1200000.);
        assert!(native_window(32648, [20., 10., 0., 21., 11., 100.], b)
            .unwrap()
            .is_none());
        assert!(native_window(32648, [-180., -85., 0., 180., 85., 100.], b).is_err());
    }
    #[test]
    fn frame_is_bounded_and_little_endian() {
        let p = packet(
            &[([105., 10., 120.], Some([65535, 257, 0]), 300, 2, 1)],
            true,
            &ovg_native_providers::remote_copc::QueryStats {
                limited: true,
                target_level: 4,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(&p[..4], b"OVGC");
        assert_eq!(p.len(), 92);
        assert_eq!(u16::from_le_bytes(p[4..6].try_into().unwrap()), 2);
        assert_eq!(u32::from_le_bytes(p[8..12].try_into().unwrap()), 3);
        assert_eq!(f64::from_le_bytes(p[56..64].try_into().unwrap()), 105.);
        assert_eq!(u16::from_le_bytes(p[80..82].try_into().unwrap()), 65535);
        assert_eq!(u16::from_le_bytes(p[86..88].try_into().unwrap()), 300);
        assert_eq!(p[88..92], [2, 1, 0, 0]);
        assert!(packet(&[([0.; 3], None, 0, 0, 0)], true, &Default::default()).is_err());
    }
}
