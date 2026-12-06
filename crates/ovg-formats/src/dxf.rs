//! R2010 model-space DXF documents shared by the Web CAD writer and the Desktop layer export.
use crate::{Error, Feature, Geometry};
use std::io::Write;

// Blank R2010 model space, with the required tables, block records and dictionaries.
// All template handles are below FE. 17 owns model-space entities and 1 owns layers.
const TEMPLATE: &str = include_str!("r2010.tpl");
pub const FIRST_ENTITY: usize = 0x100;

/// DXF layer name: up to 48 letters, digits, `_` or `-`; `GIS` when nothing is left.
pub fn layer_name(layer: &str) -> String {
    let name: String = layer
        .chars()
        .take(48)
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if name.is_empty() {
        "GIS".into()
    } else {
        name
    }
}

/// Write the template with `count` entities emitted by `entities`; `units` is `$INSUNITS`.
pub fn document<W: Write, E: From<std::io::Error>>(
    out: &mut W,
    name: &str,
    units: u8,
    count: usize,
    mut entities: impl FnMut(&mut W) -> Result<(), E>,
) -> Result<(), E> {
    let add_layer = name != "0" && !name.eq_ignore_ascii_case("Defpoints");
    for line in TEMPLATE.lines() {
        match line {
            "@NEXT_HANDLE@" => writeln!(out, "{:X}", FIRST_ENTITY + count)?,
            "@UNITS@" => writeln!(out, "{units}")?,
            "@LAYER_COUNT@" => writeln!(out, "{}", if add_layer { 3 } else { 2 })?,
            "@LAYER_RECORD@" => {
                if add_layer {
                    writeln!(
                        out,
                        "  0\nLAYER\n  5\nFE\n330\n1\n100\nAcDbSymbolTableRecord"
                    )?;
                    writeln!(
                        out,
                        "100\nAcDbLayerTableRecord\n  2\n{name}\n 70\n0\n 62\n7\n  6\nContinuous"
                    )?;
                }
            }
            "@ENTITIES@" => entities(out)?,
            _ => writeln!(out, "{line}")?,
        }
    }
    Ok(())
}

pub fn entity_header(
    out: &mut impl Write,
    kind: &str,
    handle: usize,
    layer: &str,
    subclass: &str,
) -> std::io::Result<()> {
    writeln!(
        out,
        "  0\n{kind}\n  5\n{handle:X}\n330\n17\n100\nAcDbEntity\n  8\n{layer}\n100\n{subclass}"
    )
}

/// One entity per vertex path: POINT for points, LWPOLYLINE for lines, closed LWPOLYLINE
/// for every polygon ring (holes included). Coordinates are written as stored.
pub fn write_layer(layer: &str, features: &[Feature]) -> Result<Vec<u8>, Error> {
    let name = layer_name(layer);
    let parts: Vec<(bool, bool, &[[f64; 2]])> = features
        .iter()
        .flat_map(|f| {
            let point = matches!(f.geometry, Geometry::Point(_) | Geometry::MultiPoint(_));
            let closed = matches!(f.geometry, Geometry::Polygon(_) | Geometry::MultiPolygon(_));
            f.geometry
                .paths()
                .into_iter()
                .map(move |p| (point, closed, p))
        })
        .collect();
    if parts.iter().map(|(_, _, p)| p.len()).sum::<usize>() > 5_000_000 {
        return Err(Error::limit(
            "FEATURE_LIMIT",
            "Layer has too many vertices for DXF.",
        ));
    }
    let mut out = Vec::new();
    document(
        &mut out,
        &name,
        6,
        parts.len(),
        |out: &mut Vec<u8>| -> std::io::Result<()> {
            for (i, (point, closed, path)) in parts.iter().enumerate() {
                let handle = FIRST_ENTITY + i;
                if *point {
                    let [x, y] = path[0];
                    entity_header(out, "POINT", handle, &name, "AcDbPoint")?;
                    writeln!(out, " 10\n{x:?}\n 20\n{y:?}\n 30\n0.0")?;
                    continue;
                }
                // A closed LWPOLYLINE does not repeat its first vertex.
                let path = if *closed {
                    &path[..path.len() - 1]
                } else {
                    path
                };
                entity_header(out, "LWPOLYLINE", handle, &name, "AcDbPolyline")?;
                writeln!(out, " 90\n{}\n 70\n{}", path.len(), u8::from(*closed))?;
                for [x, y] in path {
                    writeln!(out, " 10\n{x:?}\n 20\n{y:?}")?;
                }
            }
            Ok(())
        },
    )
    .map_err(|_| Error::invalid("WRITE_FAILED", "DXF could not be written."))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn layer_export_writes_points_polylines_and_closed_rings() {
        let f = |v| Feature {
            geometry: Geometry::from_geojson(&v).unwrap(),
            properties: Default::default(),
        };
        let dxf = write_layer(
            "Ranh giới",
            &[
                f(json!({"type":"MultiPoint","coordinates":[[1,2],[3,4]]})),
                f(json!({"type":"Polygon","coordinates":[[[0,0],[4,0],[4,4],[0,0]],[[1,1],[2,1],[2,2],[1,1]]]})),
            ],
        )
        .unwrap();
        let text = String::from_utf8(dxf).unwrap();
        assert_eq!(text.matches("\nPOINT\n").count(), 2);
        assert_eq!(text.matches("\nLWPOLYLINE\n").count(), 2);
        assert!(text.contains("  2\nRanh_giới\n"));
        assert!(text.contains(" 90\n3\n 70\n1\n"));
        assert!(text.contains(&format!("{:X}", FIRST_ENTITY + 4)));
    }
}
