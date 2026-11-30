use ovg_core::AppError;
use serde::Serialize;
use serde_json::{ser::Formatter, Value};
use std::io::{self, Write};

fn too_large() -> AppError {
    AppError::validation("REPORT_SIZE_EXCEEDED", "Format payload exceeds byte limit")
}

pub(super) fn invalid_record() -> AppError {
    AppError::validation("FORMAT_ENGINE_FAILED", "Invalid export record")
}

struct Budget(usize);
impl Write for Budget {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0 = self
            .0
            .checked_sub(bytes.len())
            .ok_or(io::ErrorKind::FileTooLarge)?;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(super) fn checked_columns(
    request: &Value,
    limit: usize,
) -> Result<(Vec<&str>, &[Value]), AppError> {
    serde_json::to_writer(Budget(limit), request).map_err(|_| too_large())?;
    let fields = request["fields"].as_array().ok_or_else(invalid_record)?;
    let columns = fields
        .iter()
        .map(|v| v.as_str().ok_or_else(invalid_record))
        .collect::<Result<_, _>>()?;
    let rows = request["rows"].as_array().ok_or_else(invalid_record)?;
    Ok((columns, rows))
}

pub(super) struct Output {
    pub(super) bytes: Vec<u8>,
    pub(super) limit: usize,
}
impl Output {
    pub(super) fn new(limit: usize) -> Self {
        Self {
            bytes: Vec::new(),
            limit,
        }
    }
    pub(super) fn append(&mut self, bytes: &[u8]) -> Result<(), AppError> {
        self.write_all(bytes).map_err(|_| too_large())
    }
    pub(super) fn json(&mut self, value: impl Serialize) -> Result<(), AppError> {
        value
            .serialize(&mut serde_json::Serializer::with_formatter(
                self,
                PythonNumbers,
            ))
            .map_err(|_| too_large())
    }
}
impl Write for Output {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > self.limit - self.bytes.len() {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct PythonNumbers;
impl Formatter for PythonNumbers {
    fn write_f64<W: Write + ?Sized>(&mut self, writer: &mut W, value: f64) -> io::Result<()> {
        // The legacy worker first parsed serde_json's wire number. Preserve its
        // nearest-even shortest decimal before applying Python's exponent rules.
        let wire = serde_json::to_string(&value)?;
        let (magnitude, sign) = wire
            .strip_prefix('-')
            .map_or((wire.as_str(), ""), |s| (s, "-"));
        writer.write_all(sign.as_bytes())?;
        if value == 0.0 {
            return writer.write_all(b"0.0");
        }
        let (mantissa, shift) = match magnitude.split_once('e') {
            Some((m, exp)) => (m, exp.parse::<i32>().map_err(io::Error::other)?),
            None => (magnitude, 0),
        };
        let point = mantissa.find('.').unwrap_or(mantissa.len());
        let raw_digits = mantissa.replace('.', "");
        let digits = raw_digits.trim_start_matches('0');
        let exponent = shift + point as i32 - (raw_digits.len() - digits.len()) as i32 - 1;
        let digits = digits.trim_end_matches('0');
        if !(-4..16).contains(&exponent) {
            writer.write_all(&digits.as_bytes()[..1])?;
            if digits.len() > 1 {
                write!(writer, ".{}", &digits[1..])?;
            }
            return write!(writer, "e{exponent:+03}");
        }
        if exponent < 0 {
            return write!(writer, "0.{}{digits}", "0".repeat((-exponent - 1) as usize));
        }
        let whole = (exponent + 1) as usize;
        if whole >= digits.len() {
            write!(writer, "{digits}{}.0", "0".repeat(whole - digits.len()))
        } else {
            write!(writer, "{}.{}", &digits[..whole], &digits[whole..])
        }
    }
}

pub(super) fn geojson(request: &Value, limit: usize) -> Result<Vec<u8>, AppError> {
    let (fields, rows) = checked_columns(request, limit)?;
    let columns: Vec<_> = fields.into_iter().filter(|k| !k.starts_with('_')).collect();
    let mut out = Output::new(limit);
    out.append(br#"{"type":"FeatureCollection","features":["#)?;
    for (i, row) in rows.iter().enumerate() {
        if i > 0 {
            out.append(b",")?;
        }
        out.append(br#"{"type":"Feature","geometry":"#)?;
        out.json(&row["_geometry"])?;
        out.append(br#","properties":{"#)?;
        for (index, key) in columns.iter().enumerate() {
            if index > 0 {
                out.append(b",")?;
            }
            out.json(key)?;
            out.append(b":")?;
            out.json(&row[*key])?;
        }
        out.append(b"}}")?;
    }
    out.append(b"]}")?;
    Ok(out.bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use sha2::{Digest, Sha256};

    #[test]
    fn numbers_match_python_across_exponents_and_rounding_ties() {
        // CPython 3.13 json.dumps of each finite value followed by a newline.
        let mut digest = Sha256::new();
        let mut sample = |number: f64| {
            let mut buf = Vec::new();
            PythonNumbers.write_f64(&mut buf, number).unwrap();
            digest.update(buf);
            digest.update(b"\n");
        };
        for value in [
            0.,
            -0.,
            f64::from_bits(1),
            1e-4,
            1e-5,
            1e15,
            1e16,
            1000000000000000.2,
        ] {
            sample(value);
        }
        let mut state = 0x7f1ac991cdef1234_u64;
        for _ in 0..4096 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let n = f64::from_bits(state);
            if n.is_finite() {
                sample(n);
            }
        }
        assert_eq!(
            format!("{:x}", digest.finalize()),
            "7add0d07db279cfaa1977c77701bc4fa1f059ce43ed9306e60445cf1724d995c"
        );
    }

    #[test]
    fn geojson_matches_python_artifact_bytes() {
        let request =
            serde_json::from_slice(include_bytes!("fixtures/geojson-request.json")).unwrap();
        assert_eq!(
            geojson(&request, 4096).unwrap(),
            include_bytes!("fixtures/geojson-expected.json")
        );
    }

    #[test]
    fn geojson_checks_output_size_as_it_writes() {
        let request = json!({"fields":[],"rows":[]});
        let expected = br#"{"type":"FeatureCollection","features":[]}"#;
        assert_eq!(geojson(&request, expected.len()).unwrap(), expected);
        assert!(matches!(
            geojson(&request, expected.len() - 1),
            Err(AppError::Validation {
                code: "REPORT_SIZE_EXCEEDED",
                ..
            })
        ));
    }
}
