use super::super::codec::{is_iso_ts, push_float, MAX_STRING_LEN};
use bigdecimal::{BigDecimal, RoundingMode};
use rusqlite::types::ValueRef;
use serde_json::Value;
use std::num::NonZeroU64;

pub(super) fn text(v: ValueRef<'_>) -> Option<String> {
    match v {
        ValueRef::Text(b) => std::str::from_utf8(b).ok().map(str::to_owned),
        ValueRef::Integer(i) => Some(i.to_string()),
        ValueRef::Real(f) if f.is_finite() => {
            let mut s = String::new();
            push_float(&mut s, f);
            Some(s)
        }
        _ => None,
    }
}
fn decimal(raw: &str) -> Result<String, &'static str> {
    let n: BigDecimal = raw.trim().parse().map_err(|_| "expected decimal")?;
    if n == BigDecimal::from(0) {
        return Ok(if raw.trim_start().starts_with('-') {
            "-0"
        } else {
            "0"
        }
        .into());
    }
    // A decimal outside Python's decimal context cannot be represented in an E07 report.
    let (_, scale) = n.as_bigint_and_exponent();
    if scale.unsigned_abs() > 1_100_000 || n.digits() > 1_100_000 {
        return Err("expected decimal");
    }
    Ok(
        n.with_precision_round(NonZeroU64::new(38).unwrap(), RoundingMode::HalfEven)
            .normalized()
            .to_plain_string(),
    )
}
pub(super) fn attribute(kind: &str, v: ValueRef<'_>) -> Result<Value, &'static str> {
    if v == ValueRef::Null {
        return Ok(Value::Null);
    }
    match kind {
        "boolean" => match v {
            ValueRef::Integer(i @ (0 | 1)) => Ok(Value::Bool(i == 1)),
            _ => Err("expected boolean"),
        },
        "integer" => match v {
            ValueRef::Integer(i) => Ok(i.into()),
            _ => Err("expected integer"),
        },
        "decimal" => {
            if matches!(v,ValueRef::Real(f) if !f.is_finite()) {
                return Err("non-finite decimal");
            }
            decimal(&text(v).ok_or("expected decimal")?).map(Value::String)
        }
        "timestamp" => {
            let s = text(v)
                .filter(|s| is_iso_ts(s))
                .ok_or("expected ISO-8601 timestamp")?;
            let ts = chrono::DateTime::parse_from_rfc3339(&s)
                .map_err(|_| "expected ISO-8601 timestamp")?;
            Ok(ts.to_utc().format("%Y-%m-%dT%H:%M:%SZ").to_string().into())
        }
        _ => {
            let s = text(v).ok_or("binary attribute is not supported")?;
            if s.chars().take(MAX_STRING_LEN + 1).count() > MAX_STRING_LEN {
                return Err("text exceeds 4096 characters");
            }
            Ok(s.into())
        }
    }
}
