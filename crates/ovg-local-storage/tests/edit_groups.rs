use ovg_local_storage::{LocalStore,editing::Edit};
use ovg_mobile_engine::edit;
use serde_json::{Value,json};
use uuid::Uuid;
#[test]
fn split_merge_atomic_and_recover_history(){
 let d=std::env::temp_dir().join(format!("ovg-split-{}",Uuid::new_v4()));std::fs::create_dir(&d).unwrap();
 let p=d.join("work.gpkg");let s=LocalStore::open(&p,64*1024*1024).unwrap();
 let a=Uuid::new_v4();s.commit_edit(Uuid::new_v4(),&[Edit{feature_id:a,expected_revision:0,wkb:Some(edit::draft("line",&[106.,10.,106.01,10.01,106.02,10.02]).unwrap()),attributes:json!({"name":"line"})}]).unwrap();
 let b=s.split_feature(a,1,1).unwrap();assert!(s.split_feature(a,1,1).is_err());
 s.merge_features(a,2,b,1).unwrap();assert!(s.feature_json(b).is_err());
 assert!(s.history_step(false).unwrap());assert!(s.feature_json(b).is_ok());
 let f:Value=serde_json::from_str(&s.feature_json(a).unwrap()).unwrap();let rev=f["revision"].as_u64().unwrap();
 s.update_attributes(a,rev,json!({"name":"new"})).unwrap();assert!(s.update_attributes(a,rev,json!({"name":"stale"})).is_err());
 assert!(!s.history_step(true).unwrap());drop(s);std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn multipart_replace_preserves_holes_attributes_and_revision(){
 let d=std::env::temp_dir().join(format!("ovg-multipart-{}",Uuid::new_v4()));
 std::fs::create_dir(&d).unwrap();
 let s=LocalStore::open(&d.join("work.gpkg"),64*1024*1024).unwrap();
 let id=Uuid::new_v4();
 let original=json!({"type":"MultiPolygon","coordinates":[
  [[[106.0,10.0],[106.1,10.0],[106.1,10.1],[106.0,10.1],[106.0,10.0]],
   [[106.02,10.02],[106.02,10.04],[106.04,10.04],[106.04,10.02],[106.02,10.02]]],
  [[[106.2,10.0],[106.3,10.0],[106.3,10.1],[106.2,10.1],[106.2,10.0]]]
 ]});
 let fixture=json!({"type":"FeatureCollection","features":[{"type":"Feature","id":id,"geometry":original.clone(),"properties":{"name":"parcel"}}]});
 s.import_geojson(fixture.to_string().as_bytes()).unwrap();
 let read=||serde_json::from_str::<Value>(&s.feature_json(id).unwrap()).unwrap();
 let before=read();let rev=before["revision"].as_u64().unwrap();
 let mut changed=before["geometry"].clone();changed["coordinates"][1][0][1][0]=json!(106.31);
 s.replace_geometry_json(id,rev,&changed).unwrap();
 let after=read();assert_eq!(after["geometry"],changed);assert_eq!(after["attributes"],before["attributes"]);
 assert!(s.replace_geometry_json(id,rev,&original).is_err());
 let current=after["revision"].as_u64().unwrap();
 assert!(s.replace_geometry_json(id,current,&json!({"type":"Point","coordinates":[106,10]})).is_err());
 assert_eq!(read(),after);
 assert!(s.history_step(false).unwrap());assert_eq!(read()["geometry"],before["geometry"]);
 assert!(s.history_step(true).unwrap());assert_eq!(read()["geometry"],changed);
 drop(s);std::fs::remove_dir_all(d).unwrap();
}
