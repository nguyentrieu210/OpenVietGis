//! Explicit portable CRS capability; no implicit datum conversion.
use serde_json::Value;
pub fn transform(source:u32,target:u32,xy:&[[f64;2]])->Result<Value,&'static str>{
  use ovg_spatial::{Coord2D,PortableTransformKernel,TransformBackend};
  if xy.is_empty()||xy.len()>4096{return Err("RESOURCE_LIMIT")}
  let native=source==4756||ovg_spatial::transform::NATIVE_VN2000_ZONES.iter().any(|z|z.code==source);
  let target_native=target==4756||ovg_spatial::transform::NATIVE_VN2000_ZONES.iter().any(|z|z.code==target);
  if native!=target_native{return Err("CAD_CRS_OPERATION_NOT_APPROVED")}
  let kernel=PortableTransformKernel::new();let mut out=Vec::with_capacity(xy.len());
  for &[x,y] in xy{
   let p=Coord2D::new(x,y);
   let q=if native{ovg_spatial::transform::project_native_vn2000(source,target,p)}else{kernel.transform_point(source,target,p)}.map_err(|_|"CRS_OPERATION_NOT_APPROVED")?;
   out.push([q.x,q.y]);
  }
  Ok(serde_json::json!({"coordinates":out,"operation":if native{"vn2000-same-datum"}else{"portable-reference"},"source":source,"target":target}))
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn same_datum_postgis_golden(){
  let fixture:Value=serde_json::from_str(include_str!("../../../../../crates/ovg-spatial/tests/fixtures/vn2000_postgis_differential.json")).unwrap();
  let points=fixture["points"].as_array().unwrap();let mut count=0;let mut worst=0f64;
  for p in points{
   let epsg=p["epsg"].as_u64().unwrap() as u32;let xy=|k:&str|[p[k][0].as_f64().unwrap(),p[k][1].as_f64().unwrap()];
   let input=xy("vn2000_lonlat");let expected=xy("projected");
   let Ok(actual)=transform(4756,epsg,&[input])else{continue};
   let out=actual["coordinates"][0].as_array().unwrap();let residual=(out[0].as_f64().unwrap()-expected[0]).hypot(out[1].as_f64().unwrap()-expected[1]);
   assert!(residual<=0.01,"{}: {}",p["id"],residual);worst=worst.max(residual);count+=1;
   let back=transform(epsg,4756,&[expected]).unwrap();let back=&back["coordinates"][0];
   assert!((back[0].as_f64().unwrap()-input[0]).abs()<1e-7&&(back[1].as_f64().unwrap()-input[1]).abs()<1e-7);
  }
  println!("qualified in-zone points={count}/{}, worst metres={worst}",points.len());assert_eq!(count,33); // Six fixture points fall outside the explicitly qualified zone bounds.
 }
 #[test]fn no_datum_guess_or_invalid_batch(){
  assert!(transform(4756,4326,&[[106.7,11.]]).is_err());
  assert!(transform(4326,9212,&[[106.7,11.]]).is_err());
  assert!(transform(4326,3857,&[]).is_err());
  assert!(transform(4326,3857,&[[f64::NAN,0.]]).is_err());
  assert!(transform(4326,3857,&[[106.7,11.]]).is_ok());
 }
}
