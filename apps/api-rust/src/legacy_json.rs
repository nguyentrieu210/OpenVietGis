//! Compact JSON number formatting shared by legacy-compatible artifacts.
use serde_json::ser::Formatter;
use std::io::{self, Write};

pub(crate) struct PythonNumbers;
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

use unicode_general_category::{get_general_category, GeneralCategory};

// Legacy CSV values and invalid feature ID diagnostics use Python string repr.
pub(crate) fn quoted<E>(
    text: &str,
    mut append: impl FnMut(&[u8]) -> Result<(), E>,
) -> Result<(), E> {
    let quote = if text.contains('\'') && !text.contains('"') {
        b'"'
    } else {
        b'\''
    };
    append(&[quote])?;
    for ch in text.chars() {
        match ch {
            '\n' => append(br"\n")?,
            '\t' => append(br"\t")?,
            '\r' => append(br"\r")?,
            '\\' => append(br"\\")?,
            c if c == char::from(quote) => append(&[b'\\', quote])?,
            c if c != ' '
                && matches!(
                    get_general_category(c),
                    GeneralCategory::Control
                        | GeneralCategory::Format
                        | GeneralCategory::LineSeparator
                        | GeneralCategory::ParagraphSeparator
                        | GeneralCategory::PrivateUse
                        | GeneralCategory::SpaceSeparator
                        | GeneralCategory::Unassigned
                ) =>
            {
                let code = u32::from(c);
                let escaped = match code {
                    0..=255 => format!("\\x{code:02x}"),
                    256..=65535 => format!("\\u{code:04x}"),
                    _ => format!("\\U{code:08x}"),
                };
                append(escaped.as_bytes())?;
            }
            c => append(c.encode_utf8(&mut [0; 4]).as_bytes())?,
        }
    }
    append(&[quote])
}

#[cfg(test)]
mod tests {
    use super::*;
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
}
