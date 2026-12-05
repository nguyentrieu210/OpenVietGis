//! Projected CRSs accepted for delivered products and their OGC WKT1 strings.
//! WGS 84 / UTM and the VN-2000 zones of the native registry. Definitions only:
//! no datum transformation is performed here.
use ovg_core::crs::NATIVE_VN2000_ZONES;

fn utm(epsg: u16) -> Option<(u16, bool)> {
    match epsg {
        32601..=32660 => Some((epsg - 32600, false)),
        32701..=32760 => Some((epsg - 32700, true)),
        _ => None,
    }
}
/// True for WGS 84 / UTM north/south and VN-2000 UTM/TM-3 zones.
pub fn supported(epsg: u16) -> bool {
    utm(epsg).is_some()
        || NATIVE_VN2000_ZONES
            .iter()
            .any(|z| z.code == u32::from(epsg))
}
/// True when coordinates are WGS 84 based (same datum as project vector layers).
pub fn wgs84_utm(epsg: u16) -> bool {
    utm(epsg).is_some()
}
fn tm(name: &str, geog: &str, cm: f64, k: f64, false_northing: f64, epsg: u16) -> String {
    format!(
        "PROJCS[\"{name}\",{geog},PROJECTION[\"Transverse_Mercator\"],\
PARAMETER[\"latitude_of_origin\",0],PARAMETER[\"central_meridian\",{cm}],\
PARAMETER[\"scale_factor\",{k}],PARAMETER[\"false_easting\",500000],\
PARAMETER[\"false_northing\",{false_northing}],UNIT[\"metre\",1,AUTHORITY[\"EPSG\",\"9001\"]],\
AXIS[\"Easting\",EAST],AXIS[\"Northing\",NORTH],AUTHORITY[\"EPSG\",\"{epsg}\"]]"
    )
}
const SPHEROID: &str = "SPHEROID[\"WGS 84\",6378137,298.257223563,AUTHORITY[\"EPSG\",\"7030\"]]";
const TAIL: &str = "PRIMEM[\"Greenwich\",0,AUTHORITY[\"EPSG\",\"8901\"]],\
UNIT[\"degree\",0.0174532925199433,AUTHORITY[\"EPSG\",\"9122\"]]";
/// OGC WKT1 (GDAL flavour) with EPSG authority codes, for LAS and `.prj`.
pub fn wkt(epsg: u16) -> Option<String> {
    if let Some((zone, south)) = utm(epsg) {
        let geog = format!(
            "GEOGCS[\"WGS 84\",DATUM[\"WGS_1984\",{SPHEROID},AUTHORITY[\"EPSG\",\"6326\"]],{TAIL},AUTHORITY[\"EPSG\",\"4326\"]]"
        );
        let name = format!("WGS 84 / UTM zone {zone}{}", if south { "S" } else { "N" });
        let cm = -183 + 6 * i32::from(zone);
        return Some(tm(
            &name,
            &geog,
            f64::from(cm),
            0.9996,
            if south { 10_000_000. } else { 0. },
            epsg,
        ));
    }
    let z = NATIVE_VN2000_ZONES
        .iter()
        .find(|z| z.code == u32::from(epsg))?;
    let geog = format!(
        "GEOGCS[\"VN-2000\",DATUM[\"Vietnam_2000\",{SPHEROID},AUTHORITY[\"EPSG\",\"6756\"]],{TAIL},AUTHORITY[\"EPSG\",\"4756\"]]"
    );
    let name = if z.scale_factor == 0.9996 {
        format!(
            "VN-2000 / UTM zone {}N",
            ((z.central_meridian + 183.) / 6.) as u32
        )
    } else {
        let minutes = (z.central_meridian.fract() * 60.).round() as u32;
        format!(
            "VN-2000 / TM-3 {}-{minutes:02}",
            z.central_meridian.trunc() as u32
        )
    };
    Some(tm(
        &name,
        &geog,
        z.central_meridian,
        z.scale_factor,
        0.,
        epsg,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn utm_and_vn2000_definitions() {
        let w = wkt(32648).unwrap();
        assert!(w.starts_with("PROJCS[\"WGS 84 / UTM zone 48N\""));
        assert!(w.contains("PARAMETER[\"central_meridian\",105]"));
        assert!(w.ends_with("AUTHORITY[\"EPSG\",\"32648\"]]"));
        assert!(wkt(32748).unwrap().contains("false_northing\",10000000]"));
        let v = wkt(9210).unwrap();
        assert!(v.starts_with("PROJCS[\"VN-2000 / TM-3 105-45\""));
        assert!(v.contains("central_meridian\",105.75]") && v.contains("scale_factor\",0.9999]"));
        assert!(v.contains("AUTHORITY[\"EPSG\",\"4756\"]"));
        assert!(wkt(3405).unwrap().contains("VN-2000 / UTM zone 48N"));
        assert_eq!(w.matches('[').count(), w.matches(']').count());
        assert!(supported(5899) && supported(32748) && !supported(4326) && !supported(3857));
        assert!(wgs84_utm(32648) && !wgs84_utm(9210));
        assert!(wkt(4326).is_none());
    }
}
