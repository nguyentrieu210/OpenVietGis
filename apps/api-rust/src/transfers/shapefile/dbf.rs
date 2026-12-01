use super::super::codec::{push_float, sanitize_field_id, Field, MAX_TRANSFER_FIELDS};
use bigdecimal::BigDecimal;
use chrono::NaiveDate;
use serde_json::{json, Value};
use std::ops::Range;

pub(super) use super::super::codec::decode_text as decode;
fn trim_pad(data: &[u8]) -> &[u8] {
    &data[..data
        .iter()
        .rposition(|b| !matches!(b, b' ' | 0))
        .map_or(0, |i| i + 1)]
}
struct Column {
    span: Range<usize>,
    kind: u8,
    scale: u8,
}
pub(crate) struct RawColumn {
    pub name: String,
    pub span: Range<usize>,
    pub kind: u8,
    pub scale: u8,
}

/// Original DBF column names and record positions, before GIS transfer fields
/// are normalized and their internal feature-ID column is separated.
pub(crate) struct RawTable {
    pub count: usize,
    pub columns: Vec<RawColumn>,
    start: usize,
    stride: usize,
}
pub(super) struct Table {
    pub(super) count: usize,
    pub(super) fields: Vec<Field>,
    pub(super) excess: bool,
    pub(super) start: usize,
    stride: usize,
    columns: Vec<Column>,
    fid: Option<Range<usize>>,
}
impl RawTable {
    pub(crate) fn open(data: &[u8], enc: &str) -> Option<Self> {
        let h = data.get(..32)?;
        let count = u32::from_le_bytes(h[4..8].try_into().ok()?) as usize;
        let start = u16::from_le_bytes(h[8..10].try_into().ok()?) as usize;
        let stride = u16::from_le_bytes(h[10..12].try_into().ok()?) as usize;
        if start < 33
            || (start - 33) % 32 != 0
            || data.get(start - 1) != Some(&13)
            || start.checked_add(stride.checked_mul(count)?)? > data.len()
        {
            return None;
        }
        let mut pos = 1;
        let mut columns = Vec::new();
        for desc in data[32..start - 1].chunks_exact(32) {
            let name = decode(trim_pad(&desc[..11]), enc)?;
            let kind = desc[11];
            let scale = desc[17];
            let end = pos + usize::from(desc[16]);
            let span = pos..end;
            pos = end;
            columns.push(RawColumn {
                name,
                span,
                kind,
                scale,
            });
        }
        (pos == stride).then_some(Self {
            count,
            start,
            stride,
            columns,
        })
    }
    pub(crate) fn records<'a>(&self, data: &'a [u8]) -> impl Iterator<Item = &'a [u8]> {
        data[self.start..]
            .chunks_exact(self.stride)
            .take(self.count)
    }
}
impl Table {
    pub(super) fn open(data: &[u8], enc: &str) -> Option<Self> {
        let raw = RawTable::open(data, enc)?;
        let mut table = Self {
            count: raw.count,
            start: raw.start,
            stride: raw.stride,
            fields: vec![],
            columns: vec![],
            fid: None,
            excess: false,
        };
        let mut used = Vec::new();
        for RawColumn {
            name,
            kind,
            scale,
            span,
        } in raw.columns
        {
            if name.eq_ignore_ascii_case("OVG_FID") {
                table.fid = Some(span);
                continue;
            }
            let ordinal = table.fields.len();
            if ordinal == MAX_TRANSFER_FIELDS {
                table.excess = true;
                continue;
            }
            let field_type = match kind {
                b'L' => "boolean",
                b'N' if scale == 0 => "integer",
                b'N' | b'F' => "decimal",
                _ => "text",
            };
            let field_id = sanitize_field_id(&name, &mut used, ordinal);
            table.fields.push(Field {
                field_id,
                name: name.clone(),
                field_type,
                nullable: true,
                ordinal,
                source_name: name,
            });
            table.columns.push(Column { span, kind, scale });
        }
        Some(table)
    }
    pub(super) fn row<'a>(&self, data: &'a [u8], i: usize) -> &'a [u8] {
        let start = self.start + self.stride * i;
        &data[start..start + self.stride]
    }
    pub(super) fn id(&self, row: &[u8], enc: &str) -> Result<Option<String>, ()> {
        self.fid
            .as_ref()
            .map(|span| {
                decode(trim_pad(&row[span.clone()]), enc)
                    .map(|id| id.trim().to_string())
                    .ok_or(())
            })
            .transpose()
    }
    pub(super) fn value(&self, row: &[u8], idx: usize, enc: &str) -> Result<Value, &'static str> {
        let col = &self.columns[idx];
        let bytes = &row[col.span.clone()];
        match col.kind {
            b'L' => Ok(match bytes {
                b"Y" | b"y" | b"T" | b"t" | b"1" => json!(true),
                b"N" | b"n" | b"F" | b"f" | b"0" => json!(false),
                _ => Value::Null,
            }),
            b'N' | b'F' => {
                let prefix = bytes.split(|&b| b == 0).next().unwrap_or_default();
                let raw = std::str::from_utf8(prefix)
                    .unwrap_or("")
                    .trim_matches('*')
                    .trim();
                if col.scale == 0 {
                    if let Ok(v) = raw.parse::<i64>() {
                        return Ok(if col.kind == b'N' {
                            json!(v)
                        } else {
                            json!(v.to_string())
                        });
                    }
                }
                let Ok(num) = raw.parse::<f64>() else {
                    return Ok(Value::Null);
                };
                if !num.is_finite() {
                    return Err("Non-finite or out-of-range numeric value.");
                }
                if col.scale == 0 {
                    if num < i64::MIN as f64 || num >= -(i64::MIN as f64) {
                        return Err("Integer is outside the supported range.");
                    }
                    let n = num as i64;
                    return Ok(if col.kind == b'N' {
                        json!(n)
                    } else {
                        json!(n.to_string())
                    });
                }
                let mut repr = String::new();
                push_float(&mut repr, num);
                let plain = if repr.contains('e') {
                    repr.parse::<BigDecimal>()
                        .map_err(|_| "Invalid decimal.")?
                        .to_plain_string()
                } else {
                    repr
                };
                Ok(json!(plain))
            }
            b'D' => {
                if bytes.iter().all(|b| matches!(b, 0 | b' ' | b'0')) {
                    return Ok(Value::Null);
                }
                let raw = std::str::from_utf8(bytes).map_err(|_| "Invalid DBF date.")?;
                Ok(json!(NaiveDate::parse_from_str(raw, "%Y%m%d")
                    .map(|v| v.to_string())
                    .unwrap_or_else(|_| raw.to_string())))
            }
            _ => decode(trim_pad(bytes), enc)
                .map(Value::String)
                .ok_or("Invalid DBF text encoding."),
        }
    }
}
