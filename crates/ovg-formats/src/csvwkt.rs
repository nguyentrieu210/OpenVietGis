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
    for row in reader.records() {
        let row = row.map_err(|_| INVALID)?;
        let cell = |i: usize| row.get(i).unwrap_or("").trim();
        let geometry = match (wkt, xy) {
            (Some(i), _) if cell(i).is_empty() => None,
            (Some(i), _) => Some(Geometry::from_wkt(cell(i)).ok_or(Error::invalid(
                "INVALID_WKT",
                "A WKT cell is not a valid 2D simple geometry.",
            ))?),
            (None, Some((x, y))) => match (cell(x).parse::<f64>(), cell(y).parse::<f64>()) {
                (Ok(x), Ok(y)) if x.is_finite() && y.is_finite() => Some(Geometry::Point([x, y])),
                _ => None,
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

/// UTF-8 with BOM (Excel), attribute columns in first-seen order, then `WKT`.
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
    w.write_record(keys.iter().copied().chain(["WKT"]))
        .map_err(|_| failed)?;
    for f in features {
        let cells = keys.iter().map(|k| match f.properties.get(*k) {
            None | Some(Value::Null) => String::new(),
            Some(Value::String(s)) => s.clone(),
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
    }
}
