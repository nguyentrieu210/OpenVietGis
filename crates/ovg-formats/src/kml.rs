//! KML 2.2 / KMZ placemarks. Folders, names, descriptions and ExtendedData become
//! attributes; styles, overlays and tracks are ignored. DTDs are refused (roxmltree default).
use crate::geom::{close, Pos};
use crate::{archive, Dataset, Error, Feature, Geometry};
use roxmltree::{Document, Node};
use serde_json::{json, Map, Value};

const INVALID: Error = Error::invalid("INVALID_KML", "File is not a readable KML document.");

fn child<'a, 'i>(n: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    n.children().find(|c| c.tag_name().name() == name)
}
fn text(n: Node<'_, '_>, name: &str) -> Option<String> {
    child(n, name)
        .and_then(|c| c.text())
        .map(|t| t.trim().to_owned())
        .filter(|t| !t.is_empty())
}

fn coordinates(n: Node<'_, '_>) -> Option<Vec<Pos>> {
    let raw = child(n, "coordinates")?.text()?;
    // Some writers put spaces around the comma inside a tuple ("106.7, 10.8").
    let raw = raw.split(',').map(str::trim).collect::<Vec<_>>().join(",");
    raw.split_ascii_whitespace()
        .map(|tuple| {
            let mut it = tuple.split(',').map(|v| v.trim().parse::<f64>().ok());
            let p = [it.next()??, it.next()??];
            (p[0].is_finite() && p[1].is_finite()).then_some(p)
        })
        .collect()
}

/// Simple geometries of one KML geometry element, MultiGeometry flattened.
fn simple(n: Node<'_, '_>, out: &mut Vec<Geometry>, depth: usize) -> Option<()> {
    (depth < 32).then_some(())?;
    match n.tag_name().name() {
        "Point" => out.push(Geometry::Point(*coordinates(n)?.first()?)),
        "LineString" | "LinearRing" => out.push(Geometry::LineString(coordinates(n)?)),
        "Polygon" => {
            let ring = |b: Node| child(b, "LinearRing").and_then(coordinates).map(close);
            let mut rings = vec![ring(child(n, "outerBoundaryIs")?)?];
            for inner in n
                .children()
                .filter(|c| c.tag_name().name() == "innerBoundaryIs")
            {
                rings.push(ring(inner)?);
            }
            out.push(Geometry::Polygon(rings));
        }
        "MultiGeometry" => {
            for c in n.children().filter(Node::is_element) {
                simple(c, out, depth + 1)?;
            }
        }
        _ => {}
    }
    Some(())
}

/// One geometry for a placemark: a single part, or a homogeneous Multi* of its parts.
/// `Ok(None)` when the placemark has no geometry element; malformed geometry is an error.
fn geometry(placemark: Node<'_, '_>) -> Result<Option<Geometry>, Error> {
    let mut parts = Vec::new();
    for c in placemark.children().filter(Node::is_element) {
        simple(c, &mut parts, 0).ok_or(crate::BAD_GEOMETRY)?;
    }
    if parts.is_empty() {
        return Ok(None);
    }
    let mixed = Error::invalid(
        "UNSUPPORTED_GEOMETRY",
        "A MultiGeometry mixes points, lines and polygons.",
    );
    combine(parts)
        .ok_or(mixed)?
        .checked()
        .map(Some)
        .ok_or(crate::BAD_GEOMETRY)
}

fn combine(mut parts: Vec<Geometry>) -> Option<Geometry> {
    Some(match parts.len() {
        1 => parts.pop()?,
        _ => match &parts[0] {
            Geometry::Point(_) => Geometry::MultiPoint(
                parts
                    .iter()
                    .map(|g| {
                        if let Geometry::Point(p) = g {
                            Some(*p)
                        } else {
                            None
                        }
                    })
                    .collect::<Option<_>>()?,
            ),
            Geometry::LineString(_) => Geometry::MultiLineString(
                parts
                    .into_iter()
                    .map(|g| {
                        if let Geometry::LineString(l) = g {
                            Some(l)
                        } else {
                            None
                        }
                    })
                    .collect::<Option<_>>()?,
            ),
            _ => Geometry::MultiPolygon(
                parts
                    .into_iter()
                    .map(|g| {
                        if let Geometry::Polygon(p) = g {
                            Some(p)
                        } else {
                            None
                        }
                    })
                    .collect::<Option<_>>()?,
            ),
        },
    })
}

// Nesting is bounded so hostile documents cannot exhaust the stack.
fn walk(
    n: Node<'_, '_>,
    folder: &mut Vec<String>,
    out: &mut Dataset,
    depth: usize,
) -> Result<(), Error> {
    if depth > 32 {
        return Err(INVALID);
    }
    for c in n.children().filter(Node::is_element) {
        match c.tag_name().name() {
            "Folder" | "Document" => {
                let named = c.tag_name().name() == "Folder";
                if named {
                    folder.push(text(c, "name").unwrap_or_default());
                }
                walk(c, folder, out, depth + 1)?;
                if named {
                    folder.pop();
                }
            }
            "Placemark" => {
                let index = out.features.len() + out.skipped;
                let Some(geometry) = geometry(c).map_err(|e| e.at(index))? else {
                    out.skipped += 1;
                    continue;
                };
                let mut properties = Map::new();
                for key in ["name", "description"] {
                    if let Some(v) = text(c, key) {
                        properties.insert(key.into(), json!(v));
                    }
                }
                if !folder.is_empty() {
                    properties.insert("folder".into(), json!(folder.join("/")));
                }
                for d in c
                    .descendants()
                    .filter(|d| matches!(d.tag_name().name(), "Data" | "SimpleData"))
                {
                    let Some(key) = d.attribute("name").filter(|k| !k.is_empty()) else {
                        continue;
                    };
                    let value = if d.tag_name().name() == "Data" {
                        text(d, "value")
                    } else {
                        d.text().map(|t| t.trim().to_owned())
                    };
                    properties.insert(key.into(), value.map_or(Value::Null, Value::String));
                }
                out.push(Feature {
                    geometry,
                    properties,
                })?;
            }
            _ => {}
        }
    }
    Ok(())
}

pub(crate) fn read(bytes: &[u8]) -> Result<Dataset, Error> {
    let text = std::str::from_utf8(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
        .map_err(|_| INVALID)?;
    let doc = Document::parse(text).map_err(|_| INVALID)?;
    if doc.root_element().tag_name().name() != "kml" {
        return Err(INVALID);
    }
    let mut out = Dataset {
        epsg: Some(4326),
        ..Dataset::default()
    };
    walk(doc.root_element(), &mut Vec::new(), &mut out, 0)?;
    Ok(out)
}

/// The root `doc.kml`, else the first `.kml` member.
pub(crate) fn read_kmz(bytes: &[u8], limits: crate::Limits) -> Result<Dataset, Error> {
    let members = archive::unpack(bytes, limits.archive_entries, limits.archive_bytes)?;
    let kml = |m: &&(String, Vec<u8>)| m.0.to_ascii_lowercase().ends_with(".kml");
    let doc = members
        .iter()
        .filter(kml)
        .find(|m| m.0.eq_ignore_ascii_case("doc.kml"))
        .or_else(|| members.iter().find(kml))
        .ok_or(Error::invalid("INVALID_KMZ", "KMZ has no .kml document."))?;
    read(&doc.1)
}

fn esc(t: &str) -> String {
    t.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn kml_geometry(g: &Geometry, o: &mut String) {
    let coords = |p: &[Pos]| {
        p.iter()
            .map(|p| format!("{},{}", p[0], p[1]))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let polygon = |rings: &[Vec<Pos>], o: &mut String| {
        o.push_str("<Polygon>");
        for (i, r) in rings.iter().enumerate() {
            let tag = if i == 0 {
                "outerBoundaryIs"
            } else {
                "innerBoundaryIs"
            };
            o.push_str(&format!(
                "<{tag}><LinearRing><coordinates>{}</coordinates></LinearRing></{tag}>",
                coords(r)
            ));
        }
        o.push_str("</Polygon>");
    };
    match g {
        Geometry::Point(p) => o.push_str(&format!(
            "<Point><coordinates>{}</coordinates></Point>",
            coords(std::slice::from_ref(p))
        )),
        Geometry::LineString(l) => o.push_str(&format!(
            "<LineString><coordinates>{}</coordinates></LineString>",
            coords(l)
        )),
        Geometry::Polygon(r) => polygon(r, o),
        Geometry::MultiPoint(p) => {
            o.push_str("<MultiGeometry>");
            p.iter().for_each(|p| kml_geometry(&Geometry::Point(*p), o));
            o.push_str("</MultiGeometry>");
        }
        Geometry::MultiLineString(m) => {
            o.push_str("<MultiGeometry>");
            m.iter()
                .for_each(|l| kml_geometry(&Geometry::LineString(l.clone()), o));
            o.push_str("</MultiGeometry>");
        }
        Geometry::MultiPolygon(m) => {
            o.push_str("<MultiGeometry>");
            m.iter().for_each(|p| polygon(p, o));
            o.push_str("</MultiGeometry>");
        }
    }
}

pub(crate) fn write(name: &str, features: &[Feature]) -> String {
    let mut o = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<kml xmlns=\"http://www.opengis.net/kml/2.2\"><Document><name>{}</name>",
        esc(name)
    );
    for f in features {
        o.push_str("<Placemark>");
        if let Some(Value::String(n)) = f.properties.get("name") {
            o.push_str(&format!("<name>{}</name>", esc(n)));
        }
        o.push_str("<ExtendedData>");
        for (k, v) in &f.properties {
            let v = match v {
                Value::Null => String::new(),
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            o.push_str(&format!(
                "<Data name=\"{}\"><value>{}</value></Data>",
                esc(k),
                esc(&v)
            ));
        }
        o.push_str("</ExtendedData>");
        kml_geometry(&f.geometry, &mut o);
        o.push_str("</Placemark>");
    }
    o.push_str("</Document></kml>");
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_data_and_multigeometry_become_features() {
        let kml = br#"<?xml version="1.0" encoding="UTF-8"?>
<kml xmlns="http://www.opengis.net/kml/2.2"><Document><Style id="s"/>
<Folder><name>Ranh</name><Placemark><name>A</name><styleUrl>#s</styleUrl>
<ExtendedData><Data name="ma"><value>01</value></Data><SchemaData><SimpleData name="dt">5</SimpleData></SchemaData></ExtendedData>
<Polygon><outerBoundaryIs><LinearRing><coordinates>106,10,0 107,10,0 107,11,0</coordinates></LinearRing></outerBoundaryIs></Polygon></Placemark>
<Placemark><name>no geometry</name></Placemark></Folder>
<Placemark><MultiGeometry><Point><coordinates>1,2</coordinates></Point><Point><coordinates> 3, 4 </coordinates></Point></MultiGeometry></Placemark>
</Document></kml>"#;
        let d = read(kml).unwrap();
        assert_eq!((d.features.len(), d.skipped), (2, 1));
        let a = &d.features[0];
        assert_eq!(a.properties["folder"], "Ranh");
        assert_eq!(a.properties["ma"], "01");
        assert_eq!(a.properties["dt"], "5");
        assert_eq!(
            a.geometry.to_wkt(),
            "POLYGON ((106 10, 107 10, 107 11, 106 10))"
        );
        assert_eq!(d.features[1].geometry.kind(), "MultiPoint");
        // Present but unreadable coordinates fail the document instead of being skipped.
        let bad = br#"<kml><Placemark/><Placemark><Point><coordinates>106,x</coordinates></Point></Placemark></kml>"#;
        let err = read(bad).unwrap_err();
        assert_eq!((err.code, err.record), ("INVALID_GEOMETRY", Some(1)));
    }

    #[test]
    fn dtd_and_non_kml_are_refused() {
        let bomb = br#"<?xml version="1.0"?><!DOCTYPE kml [<!ENTITY a "aaaa"><!ENTITY b "&a;&a;&a;">]><kml>&b;</kml>"#;
        assert_eq!(read(bomb).unwrap_err().code, "INVALID_KML");
        assert_eq!(read(b"<gpx/>").unwrap_err().code, "INVALID_KML");
        assert_eq!(
            read_kmz(
                &archive::zip(&[("a.txt".into(), vec![])]).unwrap(),
                crate::Limits::DESKTOP
            )
            .unwrap_err()
            .code,
            "INVALID_KMZ"
        );
    }
}
