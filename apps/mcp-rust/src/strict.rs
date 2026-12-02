//! Strict JSON object parsing shared by the HTTP boundaries (first-party server and paired relay).
//! UNVERIFIED: moved verbatim from `main.rs` in this pass; not compiled or run.
use serde::{Deserialize, Deserializer, de::{self, Visitor, MapAccess, SeqAccess}};
use serde_json::{json, Map, Value};
use std::fmt;

pub const MAX_BODY: usize = 128_000;
// Deserialize strict JSON and reject repeated members rather than accepting
// last-member wins semantics at the authorization/command boundary.
pub struct Strict(pub Value);
impl<'de> Deserialize<'de> for Strict{
    fn deserialize<D:Deserializer<'de>>(d:D)->Result<Self,D::Error>{
        struct V;
        impl<'de> Visitor<'de> for V{
            type Value=Strict;
            fn expecting(&self,f:&mut fmt::Formatter)->fmt::Result{write!(f,"strict JSON value")}
            fn visit_bool<E:de::Error>(self,v:bool)->Result<Strict,E>{Ok(Strict(json!(v)))}
            fn visit_i64<E:de::Error>(self,v:i64)->Result<Strict,E>{Ok(Strict(json!(v)))}
            fn visit_u64<E:de::Error>(self,v:u64)->Result<Strict,E>{Ok(Strict(json!(v)))}
            fn visit_f64<E:de::Error>(self,v:f64)->Result<Strict,E>{if v.is_finite(){Ok(Strict(json!(v)))}else{Err(E::custom("non-finite"))}}
            fn visit_str<E:de::Error>(self,v:&str)->Result<Strict,E>{Ok(Strict(json!(v)))}
            fn visit_string<E:de::Error>(self,v:String)->Result<Strict,E>{Ok(Strict(json!(v)))}
            fn visit_unit<E:de::Error>(self)->Result<Strict,E>{Ok(Strict(Value::Null))}
            fn visit_none<E:de::Error>(self)->Result<Strict,E>{Ok(Strict(Value::Null))}
            fn visit_seq<A:SeqAccess<'de>>(self,mut a:A)->Result<Strict,A::Error>{let mut out=Vec::new();while let Some(v)=a.next_element::<Strict>()?{out.push(v.0);}Ok(Strict(Value::Array(out)))}
            fn visit_map<A:MapAccess<'de>>(self,mut a:A)->Result<Strict,A::Error>{let mut out=Map::new();while let Some((k,v))=a.next_entry::<String,Strict>()?{if out.insert(k,v.0).is_some(){return Err(de::Error::custom("duplicate member"))}}Ok(Strict(Value::Object(out)))}
        }
        d.deserialize_any(V)
    }
}
/// A bounded JSON object with no repeated members and nesting depth <= 64.
/// Errors are `(http status, message)` so each transport can map them to its own failure type.
pub fn object(body: &[u8]) -> Result<Value, (u16, &'static str)> {
    if body.len() > MAX_BODY { return Err((413, "Request too large")) }
    let v = serde_json::from_slice::<Strict>(body).map_err(|_| (422, "Invalid JSON"))?.0;
    if !v.is_object() { return Err((422, "JSON object required")) }
    let mut stack = vec![(&v, 0)];
    while let Some((v, d)) = stack.pop() {
        if d > 64 { return Err((422, "JSON nesting too deep")) }
        match v { Value::Array(a) => stack.extend(a.iter().map(|v| (v, d + 1))), Value::Object(m) => stack.extend(m.values().map(|v| (v, d + 1))), _ => {} }
    }
    Ok(v)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_duplicates_non_objects_and_deep_nesting() {
        assert!(object(br#"{"x":1,"x":2}"#).is_err());
        assert!(object(br#"{"x":{"a":1,"a":2}}"#).is_err());
        assert!(object(b"[1]").is_err());
        assert!(object(br#"{"x":1}"#).is_ok());
        let deep = format!("{}1{}", r#"{"a":"#.repeat(70), "}".repeat(70));
        assert_eq!(object(deep.as_bytes()).unwrap_err().0, 422);
        assert_eq!(object(&vec![b' '; MAX_BODY + 1]).unwrap_err().0, 413);
    }
    // Ported from the retired Python test_invalid_bridge_json (oracle: backup/085-before-python-retirement-20261202).
    #[test]
    fn rejects_non_finite_overflowing_and_pathologically_nested_numbers() {
        let nested = format!(r#"{{"x":{}0{}}}"#, "[".repeat(1100), "]".repeat(1100));
        for payload in [r#"{"x":NaN}"#, r#"{"x":1e999}"#, r#"{"x":1,"x":2}"#, nested.as_str()] {
            assert_eq!(object(payload.as_bytes()).unwrap_err().0, 422, "{payload:.40}");
        }
    }
}
