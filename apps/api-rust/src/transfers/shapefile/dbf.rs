use super::super::codec::{push_float, sanitize_field_id, Field, MAX_TRANSFER_FIELDS};
use bigdecimal::BigDecimal;
use ovg_formats::dbf::{cell, decode_text, trim_pad, Cell, RawColumn};
use serde_json::{json, Value};
use std::ops::Range;

/// Original DBF column names and record positions, before GIS transfer fields
/// are normalized and their internal feature-ID column is separated.
pub(crate) use ovg_formats::dbf::RawTable;

pub(super) struct Table {
    pub(super) count: usize,
    pub(super) fields: Vec<Field>,
    pub(super) excess: bool,
    pub(super) start: usize,
    raw: RawTable,
    fid: Option<Range<usize>>,
}
impl Table {
    pub(super) fn open(data: &[u8], enc: &str) -> Option<Self> {
        let RawTable {
            count,
            columns,
            start,
            stride,
        } = RawTable::open(data, enc)?;
        let mut table = Self {
            count,
            start,
            fields: vec![],
            fid: None,
            excess: false,
            raw: RawTable {
                count,
                columns: vec![],
                start,
                stride,
            },
        };
        let mut used = Vec::new();
        for column in columns {
            if column.name.eq_ignore_ascii_case("OVG_FID") {
                table.fid = Some(column.span);
                continue;
            }
            let ordinal = table.fields.len();
            if ordinal == MAX_TRANSFER_FIELDS {
                table.excess = true;
                continue;
            }
            let field_type = match column.kind {
                b'L' => "boolean",
                b'N' if column.scale == 0 => "integer",
                b'N' | b'F' => "decimal",
                _ => "text",
            };
            let name = column.name.clone();
            let field_id = sanitize_field_id(&name, &mut used, ordinal);
            table.fields.push(Field {
                field_id,
                name: name.clone(),
                field_type,
                nullable: true,
                ordinal,
                source_name: name,
            });
            table.raw.columns.push(column);
        }
        Some(table)
    }
    pub(super) fn row<'a>(&self, data: &'a [u8], i: usize) -> &'a [u8] {
        self.raw.row(data, i)
    }
    pub(super) fn id(&self, row: &[u8], enc: &str) -> Result<Option<String>, ()> {
        self.fid
            .as_ref()
            .map(|span| {
                decode_text(trim_pad(&row[span.clone()]), enc)
                    .map(|id| id.trim().to_string())
                    .ok_or(())
            })
            .transpose()
    }
    pub(super) fn value(&self, row: &[u8], idx: usize, enc: &str) -> Result<Value, &'static str> {
        let col: &RawColumn = &self.raw.columns[idx];
        Ok(match cell(col, row, enc)? {
            Cell::Null => Value::Null,
            Cell::Bool(b) => json!(b),
            Cell::Int(v) if col.kind == b'N' => json!(v),
            Cell::Int(v) => json!(v.to_string()),
            Cell::Num(num) => {
                let mut repr = String::new();
                push_float(&mut repr, num);
                json!(if repr.contains('e') {
                    repr.parse::<BigDecimal>()
                        .map_err(|_| "Invalid decimal.")?
                        .to_plain_string()
                } else {
                    repr
                })
            }
            Cell::Text(s) => json!(s),
        })
    }
}
