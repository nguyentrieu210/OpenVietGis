//! Delimited text with a WKT column or X/Y columns. Other cells stay text; formula-like
//! cells are data, never evaluated.
use crate::{Dataset, Error, Feature, Geometry};
use serde_json::{json, Map, Value};

const INVALID: Error = Error::invalid("INVALID_CSV", "CSV needs a header and a WKT or X/Y column.");
const WKT: [&str; 6] = ["wkt", "geometry", "geom", "the_geom", "wkt_geom", "shape"];
const XY: [(&str, &str); 4] = [
    ("x", "y"),
    ("lon", "lat"),
    ("lng", "lat"),
    ("longitude", "latitude"),
];

fn delimiter(text: &str) -> u8 {
    let line = text.lines().next().unwrap_or("");
    [b',', b';', b'\t', b'|']
        .into_iter()
        .max_by_key(|d| line.bytes().filter(|b| b == d).count())
        .unwrap_or(b',')
}

pub(crate) fn read(bytes: &[u8]) -> Result<Dataset, Error> {
    let text = std::str::from_utf8(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
        .map_err(|_| Error::invalid("INVALID_UTF8", "CSV must be UTF-8."))?;
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(delimiter(text))
        .flexible(true)
        .from_reader(text.as_bytes());
    let headers = reader.headers().map_err(|_| INVALID)?.clone();
    if headers.len() > 1024 {
        return Err(Error::limit("FIELD_LIMIT", "CSV has too many columns."));
    }
    let find = |name: &str| {
        headers
            .iter()
            .position(|h| h.trim().eq_ignore_ascii_case(name))
    };
    let wkt = WKT.iter().find_map(|n| find(n));
    let xy = XY.iter().find_map(|(x, y)| Some((find(x)?, find(y)?)));
    if wkt.is_none() && xy.is_none() {
        return Err(INVALID);
    }
    let mut out = Dataset::default();
    for (index, row) in reader.records().enumerate() {
        let row = row.map_err(|_| INVALID.at(index))?;
        let cell = |i: usize| row.get(i).unwrap_or("").trim();
        // Empty geometry cells are skipped; anything else must parse.
        let geometry = match (wkt, xy) {
            (Some(i), _) if cell(i).is_empty() => None,
            (Some(i), _) => Some(
                Geometry::from_wkt(cell(i)).ok_or(
                    Error::invalid(
                        "INVALID_WKT",
                        "A WKT cell is not a valid 2D simple geometry.",
                    )
                    .at(index),
                )?,
            ),
            (None, Some((x, y))) if cell(x).is_empty() && cell(y).is_empty() => None,
            (None, Some((x, y))) => match (cell(x).parse::<f64>(), cell(y).parse::<f64>()) {
                (Ok(x), Ok(y)) if x.is_finite() && y.is_finite() => Some(Geometry::Point([x, y])),
                _ => {
                    return Err(Error::invalid(
                        "INVALID_COORDINATE",
                        "An X/Y cell is not a finite number.",
                    )
                    .at(index))
                }
            },
            (None, None) => None,
        };
        let Some(geometry) = geometry else {
            out.skipped += 1;
            continue;
        };
        let properties: Map<String, Value> = headers
            .iter()
            .enumerate()
            .filter(|(i, _)| Some(*i) != wkt)
            .map(|(i, h)| (h.to_owned(), json!(row.get(i).unwrap_or(""))))
            .collect();
        out.push(Feature {
            geometry,
            properties,
        })?;
    }
    Ok(out)
}

/// Excel evaluates a cell starting with `=`, `+`, `-` or `@`; a leading `'` keeps it text.
fn inert(text: &str) -> String {
    if text.starts_with(['=', '+', '-', '@']) {
        format!("'{text}")
    } else {
        text.to_owned()
    }
}

/// UTF-8 with BOM (Excel), attribute columns in first-seen order, then `WKT`. Text cells
/// and headers that Excel would read as a formula are prefixed with `'`; numbers are not.
pub(crate) fn write(features: &[Feature]) -> Result<Vec<u8>, Error> {
    let mut keys: Vec<&str> = Vec::new();
    for f in features {
        for k in f.properties.keys() {
            if !keys.contains(&k.as_str()) {
                keys.push(k);
            }
        }
    }
    let failed = Error::invalid("WRITE_FAILED", "CSV could not be written.");
    let mut w = csv::WriterBuilder::new()
        .terminator(csv::Terminator::CRLF)
        .from_writer(b"\xef\xbb\xbf".to_vec());
    w.write_record(keys.iter().copied().map(inert).chain(["WKT".into()]))
        .map_err(|_| failed)?;
    for f in features {
        let cells = keys.iter().map(|k| match f.properties.get(*k) {
            None | Some(Value::Null) => String::new(),
            Some(Value::String(s)) => inert(s),
            Some(v) => v.to_string(),
        });
        w.write_record(cells.chain([f.geometry.to_wkt()]))
            .map_err(|_| failed)?;
    }
    w.into_inner().map_err(|_| failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wkt_and_xy_columns_with_detected_delimiter() {
        let d = read("\u{feff}ten;WKT\nA;\"POINT (1 2)\"\nB;\n".as_bytes()).unwrap();
        assert_eq!((d.features.len(), d.skipped), (1, 1));
        assert_eq!(
            d.features[0].properties,
            json!({"ten":"A"}).as_object().unwrap().clone()
        );
        let d = read(b"Lon,Lat,=cmd\n106.5,10.7,=1+1\n").unwrap();
        assert_eq!(d.features[0].geometry, Geometry::Point([106.5, 10.7]));
        assert_eq!(d.features[0].properties["=cmd"], "=1+1");
        assert_eq!(read(b"a,b\n1,2\n").unwrap_err().code, "INVALID_CSV");
        assert_eq!(read(b"wkt\nPOINT (1)\n").unwrap_err().code, "INVALID_WKT");
        // Empty X/Y cells are skipped; a value that is not a number fails with its row.
        assert_eq!(read(b"x,y\n1,2\n,\n").unwrap().skipped, 1);
        let err = read(b"x,y\n1,2\n,\n1,abc\n").unwrap_err();
        assert_eq!((err.code, err.record), ("INVALID_COORDINATE", Some(2)));
    }

    #[test]
    fn formula_like_text_is_written_inert() {
        let f = Feature {
            geometry: Geometry::Point([1.0, 2.0]),
            properties: json!({"=h": "=1+1", "n": -3, "t": "-3", "ok": "a=b"})
                .as_object()
                .unwrap()
                .clone(),
        };
        let csv = String::from_utf8(write(&[f]).unwrap()).unwrap();
        assert!(
            csv.contains("'=h,n,ok,t,WKT\r\n'=1+1,-3,a=b,'-3,POINT (1 2)"),
            "{csv}"
        );
    }
}
