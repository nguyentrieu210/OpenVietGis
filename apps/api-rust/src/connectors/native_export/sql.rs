use super::{invalid, Export, Geom, WorkerError};
use crate::transfers::codec::push_float;
use ovg_storage::integration_hub::ascii_fold;
use serde_json::Value;
use std::{collections::HashSet, io::Write};

fn table_name(layer: &str) -> String {
    let mut slug = String::new();
    let mut separator = false;
    for c in ascii_fold(layer).trim().to_lowercase().chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            slug.push(c);
            separator = false
        } else if !separator {
            slug.push('_');
            separator = true
        }
    }
    let bare = slug.trim_matches('_');
    let mut table = if bare.is_empty() {
        "layer_export".into()
    } else if bare.as_bytes()[0].is_ascii_digit() {
        format!("layer_{bare}")
    } else {
        bare.to_owned()
    };
    table.truncate(60);
    table
}
fn ident(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}
fn literal(s: &str) -> String {
    let clean = s.replace('\0', "").replace('\'', "''");
    if clean.contains('\\') {
        format!("E'{}'", clean.replace('\\', "\\\\"))
    } else {
        format!("'{clean}'")
    }
}
fn value(v: &Value, kind: &str) -> Result<String, WorkerError> {
    if v.is_null() {
        return Ok("NULL".into());
    }
    match kind {
        "decimal" => {
            let mut number = String::new();
            match v {
                Value::String(s) => number.push_str(s.trim()),
                Value::Number(n) if n.is_f64() => push_float(&mut number, n.as_f64().unwrap()),
                Value::Number(n) => number = n.to_string(),
                _ => return Err(invalid("Invalid decimal attribute value.")),
            }
            if number.is_empty()
                || !number
                    .bytes()
                    .all(|c| matches!(c, b'0'..=b'9' | b'+' | b'-' | b'.' | b'E' | b'e'))
                || number.parse::<bigdecimal::BigDecimal>().is_err()
            {
                return Err(invalid("Invalid decimal attribute value."));
            }
            Ok(number)
        }
        "boolean" => v
            .as_bool()
            .map(|b| if b { "TRUE".into() } else { "FALSE".into() })
            .ok_or_else(|| invalid("Expected boolean attribute value.")),
        "integer" => v
            .as_i64()
            .map(|n| n.to_string())
            .ok_or_else(|| invalid("Expected integer attribute value.")),
        "timestamp" | "text" => match v {
            Value::String(s) => Ok(literal(s)),
            Value::Bool(b) => Ok(if *b { "TRUE".into() } else { "FALSE".into() }),
            Value::Number(n) if n.is_i64() || n.is_u64() => Ok(n.to_string()),
            _ => Err(invalid("Expected text attribute value.")),
        },
        _ => Err(invalid("Unknown field type.")),
    }
}
fn xy(p: &[f64; 2]) -> String {
    let mut text = String::new();
    for (i, n) in p.iter().enumerate() {
        if i != 0 {
            text.push(' ')
        }
        push_float(&mut text, if *n == 0.0 { 0.0 } else { *n })
    }
    text
}
fn positions(pts: &[[f64; 2]]) -> String {
    pts.iter().map(xy).collect::<Vec<_>>().join(", ")
}
fn wkt(geom: &Geom) -> Result<String, WorkerError> {
    Ok(match geom {
        Geom::Point(p) => format!("POINT({})", xy(p)),
        Geom::Line(p) if p.len() >= 2 => format!("LINESTRING({})", positions(p)),
        Geom::Polygon(rings) if !rings.is_empty() && rings.iter().all(|r| r.len() >= 4) => {
            format!(
                "POLYGON({})",
                rings
                    .iter()
                    .map(|r| format!("({})", positions(r)))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        }
        _ => return Err(invalid("Invalid geometry for PostGIS export.")),
    })
}
pub(super) fn write(layer: &Export, out: &mut impl Write) -> Result<(), WorkerError> {
    let table = table_name(&layer.layer_name);
    let mut used: HashSet<String> = ["fid", "ovg_feature_id", "geom"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    let mut columns = vec!["ovg_feature_id".to_owned()];
    let mut defs = vec![
        "fid BIGSERIAL PRIMARY KEY".to_owned(),
        "ovg_feature_id TEXT NOT NULL".to_owned(),
    ];
    for m in &layer.field_mappings {
        let base = m.output_name.replace('\0', "");
        if base.is_empty() {
            return Err(invalid("Export column output_name must be non-empty."));
        }
        let mut name = base.clone();
        if !used.insert(name.to_lowercase()) {
            name = format!("attr_{base}");
            let mut suffix = 1;
            while !used.insert(name.to_lowercase()) {
                suffix += 1;
                name = format!("attr_{base}_{suffix}")
            }
        }
        let ty = match m.field_type.as_str() {
            "text" => "TEXT",
            "integer" => "BIGINT",
            "decimal" => "NUMERIC",
            "timestamp" => "TIMESTAMPTZ",
            "boolean" => "BOOLEAN",
            _ => return Err(invalid("Unknown SQL field type.")),
        };
        let col = ident(&name);
        defs.push(format!("{col} {ty}"));
        columns.push(col);
    }
    let srid = layer.crs_code;
    defs.push(format!(
        "geom geometry({}, {srid})",
        layer.geometry_family.to_uppercase()
    ));
    columns.push("geom".to_owned());
    let cols = columns.join(", ");
    let label = layer
        .layer_name
        .split(['\r', '\n', '\0'])
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let label = if label.trim().is_empty() {
        &table
    } else {
        label.trim()
    };
    writeln!(out,"-- OpenVietGIS Read-Only PostGIS SQL Export\n-- Layer: {label}\n-- CRS: EPSG:{srid}\n-- Read-only export for external PostGIS import; no internal database credentials are included.\nBEGIN;")?;
    writeln!(
        out,
        "CREATE TABLE IF NOT EXISTS \"{table}\" ({});",
        defs.join(", ")
    )?;
    for f in &layer.features {
        let id = f["feature_id"]
            .as_str()
            .ok_or_else(|| invalid("Missing feature ID."))?;
        write!(
            out,
            "INSERT INTO \"{table}\" ({cols}) VALUES ({}",
            literal(id)
        )?;
        for m in &layer.field_mappings {
            write!(
                out,
                ", {}",
                value(&f["attributes"][&m.field_id], &m.field_type)?
            )?
        }
        writeln!(
            out,
            ", ST_GeomFromText('{}', {srid}));",
            wkt(&layer.geometry(f)?)?
        )?;
    }
    writeln!(
        out,
        "CREATE INDEX IF NOT EXISTS \"idx_{}_geom\" ON \"{table}\" USING GIST (geom);\nCOMMIT;",
        &table[..50.min(table.len())]
    )?;
    Ok(())
}
