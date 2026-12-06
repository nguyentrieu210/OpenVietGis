//! Bounded XMP packet reader for drone camera metadata (DJI `drone-dji:` and the
//! generic Pix4D `Camera:` accuracy tags). Values are validated, never guessed:
//! a malformed value fails the image instead of becoming a silent default.
use super::exif;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Limit,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Drone {
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub absolute_altitude_m: Option<f64>,
    pub relative_altitude_m: Option<f64>,
    /// Yaw, pitch, roll in degrees.
    pub gimbal_ypr_deg: Option<[f64; 3]>,
    pub flight_ypr_deg: Option<[f64; 3]>,
    /// DJI: 0 none, 16 single point, 34 RTK float, 50 RTK fixed.
    pub rtk_flag: Option<u8>,
    /// DJI RtkStdLon, RtkStdLat, RtkStdHgt in metres.
    pub rtk_std_m: Option<[f64; 3]>,
    /// Generic horizontal / vertical accuracy (Camera:GPSXYAccuracy, GPSZAccuracy).
    pub accuracy_m: Option<[f64; 2]>,
}
/// Value of `name` as an XML attribute (`name="v"`) or simple element (`<name>v</name>`).
fn value<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let mut from = 0;
    while let Some(i) = xml[from..].find(name).map(|i| i + from) {
        from = i + name.len();
        let before = xml[..i].chars().next_back();
        if !before.is_none_or(|c| c.is_whitespace() || c == '<') {
            continue;
        }
        let rest = xml[from..].trim_start();
        if before == Some('<') {
            if let Some(body) = rest.strip_prefix('>') {
                return body.find('<').map(|end| &body[..end]);
            }
        } else if let Some(rest) = rest.strip_prefix('=') {
            let rest = rest.trim_start();
            let q = rest.chars().next().filter(|c| *c == '"' || *c == '\'')?;
            return rest[1..].find(q).map(|end| &rest[1..1 + end]);
        }
    }
    None
}
fn number(
    xml: &str,
    name: &str,
    range: std::ops::RangeInclusive<f64>,
) -> Result<Option<f64>, Error> {
    value(xml, name)
        .map(|v| {
            v.trim()
                .parse::<f64>()
                .ok()
                .filter(|x| x.is_finite() && range.contains(x))
                .ok_or(Error::Invalid)
        })
        .transpose()
}
fn triple(xml: &str, names: [&str; 3], r: f64) -> Result<Option<[f64; 3]>, Error> {
    let v = names.map(|n| number(xml, n, -r..=r));
    let v = [v[0]?, v[1]?, v[2]?];
    Ok(match v {
        [Some(a), Some(b), Some(c)] => Some([a, b, c]),
        [None, None, None] => None,
        _ => return Err(Error::Invalid),
    })
}
pub fn parse(xml: &str) -> Result<Drone, Error> {
    if xml.len() > 1 << 20 {
        return Err(Error::Limit);
    }
    let d = "drone-dji:";
    let n = |s: &str| format!("{d}{s}");
    let lon = match number(xml, &n("GpsLongitude"), -180.0..=180.)? {
        // DJI firmware historically misspells the tag.
        None => number(xml, &n("GpsLongtitude"), -180.0..=180.)?,
        v => v,
    };
    let rtk_flag = value(xml, &n("RtkFlag"))
        .map(|v| v.trim().parse::<u8>().map_err(|_| Error::Invalid))
        .transpose()?;
    let std = [n("RtkStdLon"), n("RtkStdLat"), n("RtkStdHgt")];
    let std = triple(xml, [&std[0], &std[1], &std[2]], 1e4)?;
    if std.is_some_and(|s| s.iter().any(|v| *v < 0.)) {
        return Err(Error::Invalid);
    }
    let xy = number(xml, "Camera:GPSXYAccuracy", 0.0..=1e4)?;
    let z = number(xml, "Camera:GPSZAccuracy", 0.0..=1e4)?;
    let g = [
        n("GimbalYawDegree"),
        n("GimbalPitchDegree"),
        n("GimbalRollDegree"),
    ];
    let f = [
        n("FlightYawDegree"),
        n("FlightPitchDegree"),
        n("FlightRollDegree"),
    ];
    Ok(Drone {
        latitude: number(xml, &n("GpsLatitude"), -90.0..=90.)?,
        longitude: lon,
        absolute_altitude_m: number(xml, &n("AbsoluteAltitude"), -1000.0..=10000.)?,
        relative_altitude_m: number(xml, &n("RelativeAltitude"), -1000.0..=10000.)?,
        gimbal_ypr_deg: triple(xml, [&g[0], &g[1], &g[2]], 360.)?,
        flight_ypr_deg: triple(xml, [&f[0], &f[1], &f[2]], 360.)?,
        rtk_flag,
        rtk_std_m: std,
        accuracy_m: match (xy, z) {
            (Some(a), Some(b)) => Some([a, b]),
            (None, None) => None,
            _ => return Err(Error::Invalid),
        },
    })
}
/// XMP packet of a JPEG, searched in the bounded header only. Extended XMP is ignored.
pub fn jpeg(bytes: &[u8], max_header: usize) -> Result<Option<Drone>, Error> {
    let Some(seg) =
        exif::app1(bytes, max_header, b"http://ns.adobe.com/xap/1.0/\0").map_err(|e| {
            if e == exif::Error::Limit {
                Error::Limit
            } else {
                Error::Invalid
            }
        })?
    else {
        return Ok(None);
    };
    parse(std::str::from_utf8(seg).map_err(|_| Error::Invalid)?).map(Some)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PositionClass {
    RtkFixed,
    RtkFloat,
    Gnss,
    PpkFixed,
    PpkFloat,
}
/// Camera position from photo metadata: geographic WGS 84 longitude/latitude,
/// altitude as written by the drone, one-sigma east/north/up in metres.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PositionPrior {
    pub lon: f64,
    pub lat: f64,
    pub altitude_m: Option<f64>,
    pub sigma_m: [f64; 3],
    pub class: PositionClass,
}
/// Class defaults (horizontal, vertical) when the drone reports no accuracy.
pub const DEFAULT_SIGMA_M: [(PositionClass, f64, f64); 3] = [
    (PositionClass::RtkFixed, 0.05, 0.10),
    (PositionClass::RtkFloat, 0.5, 1.0),
    (PositionClass::Gnss, 5.0, 10.0),
];
/// Reported RTK standard deviations below this are not trusted as weights.
pub const MIN_SIGMA_M: f64 = 0.01;
/// XMP position wins over EXIF GPS (DJI RTK writes more digits there).
pub fn prior(gps: Option<exif::Gps>, drone: Option<Drone>) -> Option<PositionPrior> {
    let d = drone.unwrap_or_default();
    let (lon, lat) = match (d.longitude, d.latitude) {
        (Some(lon), Some(lat)) => (lon, lat),
        _ => gps.map(|g| (g.longitude, g.latitude))?,
    };
    // Any other flag, 0 (no RTK) included, is a plain GNSS position.
    let class = match d.rtk_flag {
        Some(50) => PositionClass::RtkFixed,
        Some(34) => PositionClass::RtkFloat,
        _ => PositionClass::Gnss,
    };
    let (_, h, v) = DEFAULT_SIGMA_M.into_iter().find(|c| c.0 == class)?;
    let sigma_m = match (class, d.rtk_std_m, d.accuracy_m) {
        (PositionClass::RtkFixed | PositionClass::RtkFloat, Some([e, n, u]), _) => [e, n, u],
        (_, _, Some([xy, z])) => [xy, xy, z],
        _ => [h, h, v],
    }
    .map(|s| s.max(MIN_SIGMA_M));
    Some(PositionPrior {
        lon,
        lat,
        altitude_m: d
            .absolute_altitude_m
            .or_else(|| gps.and_then(|g| g.altitude_m)),
        sigma_m,
        class,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    const DJI: &str = r#"<x:xmpmeta><rdf:RDF><rdf:Description rdf:about="DJI Meta Data"
     drone-dji:GpsLatitude="21.02812345" drone-dji:GpsLongtitude="+105.85123456"
     drone-dji:AbsoluteAltitude="+143.36" drone-dji:RelativeAltitude="+100.10"
     drone-dji:GimbalRollDegree="+0.00" drone-dji:GimbalYawDegree="-178.70" drone-dji:GimbalPitchDegree="-89.90"
     drone-dji:FlightRollDegree="+1.10" drone-dji:FlightYawDegree="-177.20" drone-dji:FlightPitchDegree="+2.80"
     drone-dji:RtkFlag="50" drone-dji:RtkStdLon="0.01187" drone-dji:RtkStdLat="0.01334" drone-dji:RtkStdHgt="0.02516"/>
     </rdf:RDF></x:xmpmeta>"#;
    #[test]
    fn parses_dji_rtk_and_builds_prior() {
        let d = parse(DJI).unwrap();
        assert_eq!(d.longitude, Some(105.85123456));
        assert_eq!(d.relative_altitude_m, Some(100.1));
        assert_eq!(d.gimbal_ypr_deg, Some([-178.7, -89.9, 0.]));
        assert_eq!(d.flight_ypr_deg, Some([-177.2, 2.8, 1.1]));
        let p = prior(None, Some(d)).unwrap();
        assert_eq!(p.class, PositionClass::RtkFixed);
        assert_eq!(p.sigma_m, [0.01187, 0.01334, 0.02516]);
        assert_eq!(p.altitude_m, Some(143.36));
        let mut j = vec![0xff, 0xd8, 0xff, 0xe1];
        let ns = b"http://ns.adobe.com/xap/1.0/\0";
        j.extend(((DJI.len() + ns.len() + 2) as u16).to_be_bytes());
        j.extend(ns);
        j.extend(DJI.as_bytes());
        j.extend([0xff, 0xda]);
        assert_eq!(jpeg(&j, 1 << 16).unwrap(), Some(d));
    }
    #[test]
    fn elements_classes_and_malformed_values() {
        let x = "<drone-dji:RtkFlag>34</drone-dji:RtkFlag><Camera:GPSXYAccuracy>0.2</Camera:GPSXYAccuracy>\
                 <Camera:GPSZAccuracy>0.4</Camera:GPSZAccuracy>";
        let d = parse(x).unwrap();
        assert_eq!(d.rtk_flag, Some(34));
        let gps = exif::Gps {
            latitude: 10.,
            longitude: 106.,
            altitude_m: Some(50.),
        };
        let p = prior(Some(gps), Some(d)).unwrap();
        assert_eq!(
            (p.class, p.sigma_m),
            (PositionClass::RtkFloat, [0.2, 0.2, 0.4])
        );
        let p = prior(Some(gps), None).unwrap();
        assert_eq!((p.class, p.sigma_m), (PositionClass::Gnss, [5., 5., 10.]));
        assert!(prior(None, None).is_none());
        // RTK off: the GNSS position keeps its class accuracy, never the RTK std.
        let no_rtk = parse("drone-dji:RtkFlag=\"0\" drone-dji:RtkStdLon=\"0.01\" drone-dji:RtkStdLat=\"0.01\" drone-dji:RtkStdHgt=\"0.02\"").unwrap();
        let p = prior(Some(gps), Some(no_rtk)).unwrap();
        assert_eq!(
            (p.class, p.sigma_m, p.lon, p.altitude_m),
            (PositionClass::Gnss, [5., 5., 10.], 106., Some(50.))
        );
        assert_eq!(parse("drone-dji:GpsLatitude=\"91\""), Err(Error::Invalid));
        assert_eq!(
            parse("drone-dji:GimbalYawDegree=\"1\""),
            Err(Error::Invalid)
        );
        assert_eq!(parse("drone-dji:RtkFlag=\"fixed\""), Err(Error::Invalid));
        // A longer tag sharing the prefix is not the requested value.
        assert_eq!(parse("drone-dji:RtkFlagX=\"x\"").unwrap().rtk_flag, None);
    }
}
