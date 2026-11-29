//! Reuse the canonical CRS registry and portable kernel. Regional provenance is
//! never asserted by caller input. Native same-datum projection is a separate operation.
use ovg_core::crs::{reference_profile_wire,reference_transformation,CRS_REGISTRY_VERSION};
use ovg_spatial::{Coord2D,PortableTransformKernel,TransformBackend,transform::project_native_vn2000};
use crate::Error;
pub fn registry_version()->&'static str{CRS_REGISTRY_VERSION}
pub fn profile(epsg:u32)->Result<serde_json::Value,Error>{reference_profile_wire(epsg).ok_or_else(||Error::Spatial("UNSUPPORTED_CRS".into()))}
pub fn operation(source:u32,target:u32)->Result<serde_json::Value,Error>{reference_transformation(source,target).map(|x|x.to_wire()).ok_or_else(||Error::Spatial("UNSUPPORTED_TRANSFORMATION".into()))}
pub fn transform(source:u32,target:u32,x:f64,y:f64)->Result<[f64;2],Error>{
 let p=PortableTransformKernel::new().transform_point(source,target,Coord2D::new(x,y)).map_err(|e|Error::Spatial(e.to_string()))?;Ok([p.x,p.y])
}
pub fn vn2000_native(source:u32,target:u32,x:f64,y:f64)->Result<[f64;2],Error>{
 let p=project_native_vn2000(source,target,Coord2D::new(x,y)).map_err(|e|Error::Spatial(e.to_string()))?;Ok([p.x,p.y])
}

/// Same-datum catalog: registered projected definitions, not permission to
/// apply a WGS84 datum transformation or proof of cadastral suitability.
pub fn native_vn2000_catalog()->serde_json::Value{
 let geographic=ovg_core::crs::native_storage_profile_wire(4756);
 let zones:Vec<_>=ovg_core::crs::NATIVE_VN2000_ZONES.iter().map(|z|{
  serde_json::json!({"code":z.code,"central_meridian":z.central_meridian,"scale_factor":z.scale_factor,
   "bounds":z.bounds,"profile":ovg_core::crs::native_storage_profile_wire(z.code)})
 }).collect();
 serde_json::json!({"registry_version":registry_version(),"geographic":geographic,"zones":zones})
}

#[cfg(test)]
mod native_catalog_tests{
 use super::*;
 #[test]
 fn catalog_preserves_registry_and_separates_datums(){
  let catalog=native_vn2000_catalog();
  let zones=catalog["zones"].as_array().unwrap();
  assert_eq!(zones.len(),ovg_core::crs::NATIVE_VN2000_ZONES.len());
  assert_eq!(catalog["geographic"]["code"],4756);
  assert!(zones.iter().all(|z|z["profile"]["datum"]=="Vietnam 2000"));
  let xy=vn2000_native(4756,9212,106.92,14.26).unwrap();
  let back=vn2000_native(9212,4756,xy[0],xy[1]).unwrap();
  assert!((back[0]-106.92).abs()<1e-8&&(back[1]-14.26).abs()<1e-8);
  assert!(vn2000_native(4326,9212,106.92,14.26).is_err());
  assert!(vn2000_native(4756,9212,105.,11.5).is_err());
 }
}
