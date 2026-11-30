use super::{Export, Geom, WorkerError};
use crate::transfers::codec::push_float;
use std::io::Write;

fn coord(v: f64) -> Result<String, WorkerError> {
    if !v.is_finite() || v.abs() > 1e9 {
        return Err(WorkerError::coded(
            "CAD_COORDINATE_LIMIT",
            "invalid or unbounded CAD coordinate",
        ));
    }
    let mut text = String::new();
    push_float(&mut text, v);
    Ok(text)
}
pub(super) fn write(layer: &Export, out: &mut impl Write) -> Result<(), WorkerError> {
    if layer.features.is_empty() || layer.features.len() > 50_000 {
        return Err(WorkerError::coded(
            "CAD_FEATURE_LIMIT",
            "DXF export requires 1–50000 features",
        ));
    }
    let mut name: String = layer
        .layer_name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .take(48)
        .collect();
    if name.is_empty() {
        name = "GIS".into()
    }
    writeln!(out,"  0\nSECTION\n  2\nHEADER\n  9\n$ACADVER\n  1\nAC1024\n  9\n$INSUNITS\n 70\n6\n  0\nENDSEC\n  0\nSECTION\n  2\nTABLES\n  0\nTABLE\n  2\nLAYER\n 70\n2\n  0\nLAYER\n  2\n0\n 70\n0\n 62\n7\n  6\nCONTINUOUS\n  0\nLAYER\n  2\n{name}\n 70\n0\n 62\n7\n  6\nCONTINUOUS\n  0\nENDTAB\n  0\nENDSEC\n  0\nSECTION\n  2\nENTITIES")?;
    let mut total = 0;
    for (i, f) in layer.features.iter().enumerate() {
        let geom = layer.geometry(f)?;
        let closed = matches!(geom, Geom::Polygon(_));
        let point = matches!(geom, Geom::Point(_));
        let pts = match &geom {
            Geom::Point(p) => std::slice::from_ref(p),
            Geom::Line(p) => p.as_slice(),
            Geom::Polygon(r) if r.len() == 1 => r[0].as_slice(),
            Geom::Polygon(_) => {
                return Err(WorkerError::coded(
                    "CAD_GEOMETRY_UNSUPPORTED",
                    "DXF simple polylines cannot preserve polygon holes",
                ))
            }
        };
        total += pts.len();
        if pts.len() > 4096 || total > 200_000 {
            return Err(WorkerError::coded(
                "CAD_CURVE_LIMIT",
                "DXF export position limit exceeded",
            ));
        }
        let ty = if point { "POINT" } else { "LWPOLYLINE" };
        writeln!(out, "  0\n{ty}\n  5\n{:X}\n  8\n{name}", 0x100 + i)?;
        if !point {
            writeln!(
                out,
                " 90\n{}\n 70\n{}\n 43\n0.0",
                pts.len(),
                u8::from(closed)
            )?
        }
        for p in pts {
            writeln!(out, " 10\n{}\n 20\n{}", coord(p[0])?, coord(p[1])?)?
        }
        if point {
            writeln!(out, " 30\n0.0")?
        }
    }
    writeln!(out, "  0\nENDSEC\n  0\nEOF")?;
    Ok(())
}
