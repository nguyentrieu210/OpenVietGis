//! Explicit portable CRS capability; a datum change always uses the national EPSG:6960 route.
use serde_json::Value;
pub fn transform(source:u32,target:u32,xy:&[[f64;2]])->Result<Value,&'static str>{
  use ovg_spatial::{Coord2D,PortableTransformKernel,TransformBackend};
  if xy.is_empty()||xy.len()>4096{return Err("RESOURCE_LIMIT")}
  let native=source==4756||ovg_spatial::transform::NATIVE_VN2000_ZONES.iter().any(|z|z.code==source);
  let target_native=target==4756||ovg_spatial::transform::NATIVE_VN2000_ZONES.iter().any(|z|z.code==target);
  // SPEC 086: VN-2000 <-> WGS 84 (incl. UTM 48N/49N) through EPSG:6960, accuracy 1 m;
  // WGS 84 UTM <-> 4326/3857/UTM is a projection only, without a datum change.
  let datum=native!=target_native;
  let utm=!datum&&(matches!(source,32648|32649)||matches!(target,32648|32649));
  let kernel=PortableTransformKernel::new();let mut out=Vec::with_capacity(xy.len());
  for &[x,y] in xy{
   let p=Coord2D::new(x,y);
   let q=if datum||utm{ovg_spatial::transform_national(source,target,p)}else if native{ovg_spatial::transform::project_native_vn2000(source,target,p)}else{kernel.transform_point(source,target,p)}.map_err(|_|"CRS_OPERATION_NOT_APPROVED")?;
   out.push([q.x,q.y]);
  }
  let operation=if datum{"epsg-6960-national"}else if utm{"wgs84-utm-transverse-mercator"}else if native{"vn2000-same-datum"}else{"portable-reference"};
  let mut result=serde_json::json!({"coordinates":out,"operation":operation,"source":source,"target":target});
  if datum{result["accuracy_metre"]=serde_json::json!(1.0)}
  Ok(result)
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
  assert!(transform(4756,4326,&[[96.7,11.]]).is_err());
  assert!(transform(4326,9212,&[[106.7,30.]]).is_err());
  assert!(transform(4326,32650,&[[106.7,11.]]).is_err());
  assert!(transform(4326,3857,&[]).is_err());
  assert!(transform(4326,3857,&[[f64::NAN,0.]]).is_err());
  assert!(transform(4326,3857,&[[106.7,11.]]).is_ok());
 }
 #[test]fn datum_change_uses_national_epsg_6960_postgis_golden(){
  let fixture:Value=serde_json::from_str(include_str!("../../../../../crates/ovg-spatial/tests/fixtures/vn2000_postgis_differential.json")).unwrap();
  let points=fixture["points"].as_array().unwrap();let mut count=0;
  for p in points{
   let xy=|k:&str|[p[k][0].as_f64().unwrap(),p[k][1].as_f64().unwrap()];
   let forward=(4756,4326,xy("vn2000_lonlat"),xy("wgs84_pipeline_6960"));
   let inverse=(4326,4756,xy("wgs84_input"),xy("wgs84_input_to_vn2000_pipeline_6960"));
   for (source,target,input,expected) in [forward,inverse]{
    let r=transform(source,target,&[input]).unwrap();
    assert_eq!(r["operation"],"epsg-6960-national");assert_eq!(r["accuracy_metre"],1.0);
    let out=&r["coordinates"][0];
    let metres=((out[0].as_f64().unwrap()-expected[0])*111_320.0*expected[1].to_radians().cos()).hypot((out[1].as_f64().unwrap()-expected[1])*110_574.0);
    assert!(metres<=0.01,"{} {source}->{target}: {metres}",p["id"]);
   }
   count+=1;
  }
  assert_eq!(count,points.len());
  let utm=transform(9212,32648,&[[500000.,1200000.]]).unwrap();assert_eq!(utm["operation"],"epsg-6960-national");
 }
 #[test]fn wgs84_utm_without_datum_change_is_projection_only(){
  // 101.9E lies west of the EPSG:6960 area but inside the widened UTM 48N area.
  let r=transform(4326,32648,&[[101.9,14.]]).unwrap();
  assert_eq!(r["operation"],"wgs84-utm-transverse-mercator");assert!(r.get("accuracy_metre").is_none());
  let out=&r["coordinates"][0];let p=[out[0].as_f64().unwrap(),out[1].as_f64().unwrap()];
  assert_eq!(transform(32648,32649,&[p]).unwrap()["operation"],"wgs84-utm-transverse-mercator");
  let back=transform(32648,4326,&[p]).unwrap();let back=&back["coordinates"][0];
  assert!((back[0].as_f64().unwrap()-101.9).abs()<1e-9&&(back[1].as_f64().unwrap()-14.).abs()<1e-9);
  assert_eq!(transform(32648,9212,&[p]).unwrap_err(),"CRS_OPERATION_NOT_APPROVED");
 }
}
