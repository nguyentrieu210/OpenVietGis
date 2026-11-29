//! Bounded preview of native-coordinate survey assets. No CRS guess or export.
use ovg_processing::photogrammetry::fused_ply;
use serde_json::{json,Value};
pub fn point_cloud(bytes:&[u8])->Result<Value,&'static str>{
 if bytes.is_empty()||bytes.len()>16*1024*1024{return Err("POINT_CLOUD_LIMIT");}
 let mut points=Vec::new();
 let summary=fused_ply::visit_rgb(bytes,fused_ply::Policy{max_points:100_000,max_bytes:16*1024*1024,max_abs_coordinate:1e12},||false,|xyz,rgb|{
  points.push((xyz,rgb));Ok(())
 }).map_err(|_|"UNSUPPORTED_PLY_PROFILE")?;
 let stride=points.len().div_ceil(20_000).max(1);
 let sample:Vec<_>=points.iter().step_by(stride).map(|(xyz,rgb)|json!([xyz[0],xyz[1],xyz[2],rgb[0],rgb[1],rgb[2]])).collect();
 Ok(json!({"count":summary.count,"min":summary.min,"max":summary.max,"sample":sample,"sampled":sample.len()!=points.len()}))
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn bounded_fused_ply(){
  let mut b=b"ply\nformat binary_little_endian 1.0\nelement vertex 1\nproperty float x\nproperty float y\nproperty float z\nproperty uchar red\nproperty uchar green\nproperty uchar blue\nend_header\n".to_vec();
  for x in [1f32,2.,3.]{b.extend(x.to_le_bytes());}b.extend([10,20,30]);
  let v=point_cloud(&b).unwrap();assert_eq!(v["count"],1);assert_eq!(v["sample"][0],json!([1.0,2.0,3.0,10,20,30]));
  b.pop();assert!(point_cloud(&b).is_err());
 }
}
