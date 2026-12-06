//! Read-only, bounded standard GeoPackage XY single-feature-table import into the layer CRS
//! (EPSG:4326 unless the layer was reprojected, SPEC 101): VN-2000 through the national
//! EPSG:6960 route, UTM 48N/49N and Web Mercator by projection only.
use rusqlite::{Connection,OpenFlags,OptionalExtension,types::ValueRef};
use ovg_local_storage::{LocalStore,Mutation};
use ovg_mobile_engine::attributes::{Field, Kind};
use ovg_spatial::{parse_xy_wkb,encode_wkb,ValidationLimits,to_geojson,parse_geojson,transform_national,Coord2D};
use serde::Serialize;
use serde_json::{Value,Map,json};
use uuid::Uuid;
use std::{fs,io::{Read,Write},path::{Path,PathBuf}};
type Result<T>=std::result::Result<T,&'static str>;
fn sql<T>(v:rusqlite::Result<T>)->Result<T>{v.map_err(|_|"INVALID_GEOPACKAGE")}
fn ident(s:&str)->Result<String>{
 if s.is_empty()||s.len()>128||s.contains('\0'){return Err("INVALID_IDENTIFIER")}
 Ok(format!("\"{}\"",s.replace('"',"\"\"")))
}
fn wkb(b:&[u8],expected:i32,target:u32)->Result<Vec<u8>>{
 if b.len()<9||b.len()>4*1024*1024||&b[..2]!=b"GP"||b[2]!=0{return Err("INVALID_GEOMETRY")}
 let f=b[3];if f&0xf0!=0{return Err("UNSUPPORTED_GEOMETRY")}
 let srid=if f&1==1{i32::from_le_bytes(b[4..8].try_into().unwrap())}else{i32::from_be_bytes(b[4..8].try_into().unwrap())};
 if srid!=expected||srid<=0{return Err("UNSUPPORTED_CRS")}
 let envelope=match (f>>1)&7{0=>0,1=>32,_=>return Err("UNSUPPORTED_GEOMETRY")};
 let body=b.get(8+envelope..).ok_or("INVALID_GEOMETRY")?;
 let g=parse_xy_wkb(body,&ValidationLimits::default()).map_err(|_|"INVALID_GEOMETRY")?;
 if g.srid.is_some_and(|s|s!=expected as u32){return Err("INVALID_GEOMETRY")}
 if u32::try_from(srid)==Ok(target){return encode_wkb(&g.geometry,None).map_err(|_|"INVALID_GEOMETRY")}
 fn transform(v:&mut Value,source:u32,target:u32,depth:usize)->Result<()>{
   if depth>6{return Err("INVALID_GEOMETRY")}
   let a=v.as_array_mut().ok_or("INVALID_GEOMETRY")?;
   if a.first().is_some_and(Value::is_number){
     if a.len()!=2{return Err("UNSUPPORTED_GEOMETRY")}
     let p=transform_national(source,target,Coord2D::new(a[0].as_f64().ok_or("INVALID_GEOMETRY")?,a[1].as_f64().ok_or("INVALID_GEOMETRY")?)).map_err(|e|if e.code()=="TRANSFORMATION_OUT_OF_AREA"{"TRANSFORMATION_OUT_OF_AREA"}else{"UNSUPPORTED_CRS"})?;
     a[0]=json!(p.x);a[1]=json!(p.y);
   }else{for c in a{transform(c,source,target,depth+1)?}}
   Ok(())
 }
 let mut v=to_geojson(&g.geometry);
 transform(&mut v["coordinates"],srid as u32,target,0)?;
 let g=parse_geojson(&v,&ValidationLimits::default()).map_err(|_|"INVALID_GEOMETRY")?;
 encode_wkb(&g,None).map_err(|_|"INVALID_GEOMETRY")
}
#[derive(Clone,Serialize)]
pub struct Layer {pub table:String,pub column:String,pub epsg:i32,pub z:i32,pub m:i32}
fn layers(c:&Connection)->Result<Vec<Layer>>{
 let app:i32=sql(c.pragma_query_value(None,"application_id",|r|r.get(0)))?;
 if app!=0x47504b47{return Err("INVALID_GEOPACKAGE")}
 let protected:i64=sql(c.query_row("SELECT count(*) FROM sqlite_master WHERE lower(name) LIKE '%managed%' OR lower(name) LIKE '%lease%'",[],|r|r.get(0)))?;
 if protected!=0{return Err("MANAGED_DATA_UNSUPPORTED")}
 let mut q=sql(c.prepare("SELECT g.table_name,g.column_name,g.srs_id,g.z,g.m FROM gpkg_geometry_columns g JOIN gpkg_contents c ON g.table_name=c.table_name WHERE c.data_type='features' ORDER BY g.table_name LIMIT 65"))?;
 let rows=sql(q.query_map([],|r|Ok(Layer{table:r.get(0)?,column:r.get(1)?,epsg:r.get(2)?,z:r.get(3)?,m:r.get(4)?})))?;
 let rows=sql(rows.collect::<rusqlite::Result<Vec<_>>>())?;
 if rows.is_empty()||rows.len()>64{return Err("RESOURCE_LIMIT")}
 Ok(rows)
}
pub struct Catalog {file:tempfile::NamedTempFile,pub layers:Vec<Layer>}
fn require_checkpointed(path:&Path)->Result<()>{
 for suffix in ["-wal","-shm","-journal"]{
  let mut sidecar=path.as_os_str().to_os_string();sidecar.push(suffix);
  match fs::symlink_metadata(PathBuf::from(sidecar)){
   Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{},
   _=>return Err("CHECKPOINTED_GPKG_REQUIRED"),
  }
 }
 Ok(())
}
/// Copy only a checkpointed main database into a private directory. SQLite must
/// never open an attacker-controlled sibling WAL/journal from the source path.
fn checkpointed_copy(path:&Path,max:u64)->Result<tempfile::NamedTempFile>{
 let before=fs::symlink_metadata(path).map_err(|_|"STORAGE_UNAVAILABLE")?;
 if !before.file_type().is_file()||before.len()>max{return Err("RESOURCE_LIMIT")}
 require_checkpointed(path)?;
 let mut input=fs::File::open(path).map_err(|_|"STORAGE_UNAVAILABLE")?.take(max.saturating_add(1));
 let mut copy=tempfile::NamedTempFile::new().map_err(|_|"STORAGE_UNAVAILABLE")?;
 let bytes=std::io::copy(&mut input,copy.as_file_mut()).map_err(|_|"STORAGE_UNAVAILABLE")?;
 if bytes!=before.len()||bytes>max{return Err("SOURCE_CHANGED")}
 copy.as_file_mut().flush().map_err(|_|"STORAGE_UNAVAILABLE")?;
 copy.as_file().sync_all().map_err(|_|"STORAGE_UNAVAILABLE")?;
 let after=fs::symlink_metadata(path).map_err(|_|"SOURCE_CHANGED")?;
 if !after.file_type().is_file()||after.len()!=before.len()||after.modified().ok()!=before.modified().ok(){return Err("SOURCE_CHANGED")}
 require_checkpointed(path).map_err(|_|"SOURCE_CHANGED")?;
 Ok(copy)
}
pub fn sqlite_snapshot(path:&Path,max:u64)->Result<tempfile::NamedTempFile>{
   let input=checkpointed_copy(path,max)?;
   let src=sql(Connection::open_with_flags(input.path(),OpenFlags::SQLITE_OPEN_READ_ONLY|OpenFlags::SQLITE_OPEN_NO_MUTEX))?;
   sql(src.pragma_update(None,"trusted_schema","OFF"))?;sql(src.pragma_update(None,"query_only","ON"))?;
   sql(src.busy_timeout(std::time::Duration::from_secs(2)))?;
   let file=tempfile::NamedTempFile::new().map_err(|_|"STORAGE_UNAVAILABLE")?;
   let pages:i64=sql(src.pragma_query_value(None,"page_count",|r|r.get(0)))?;
   let size:i64=sql(src.pragma_query_value(None,"page_size",|r|r.get(0)))?;
   if pages<=0||size<=0||(pages.saturating_mul(size) as u64)>max{return Err("RESOURCE_LIMIT")}
   let mut dst=sql(Connection::open(file.path()))?;
   {let backup=sql(rusqlite::backup::Backup::new(&src,&mut dst))?;
    let until=std::time::Instant::now()+std::time::Duration::from_secs(10);
    loop{if std::time::Instant::now()>until{return Err("IMPORT_TIMEOUT")}
      match sql(backup.step(128))?{rusqlite::backup::StepResult::Done=>break,_=>std::thread::sleep(std::time::Duration::from_millis(2))}
    }
   }
   sql(dst.pragma_update(None,"trusted_schema","OFF"))?;
   let actual:i64=sql(dst.pragma_query_value(None,"page_count",|r|r.get(0)))?;
   if actual<=0||(actual.saturating_mul(size) as u64)>max{return Err("RESOURCE_LIMIT")}
   drop(dst);Ok(file)
}
impl Catalog{
 pub fn open(path:&Path)->Result<Self>{
   let file=sqlite_snapshot(path,256*1024*1024)?;
   let db=sql(Connection::open_with_flags(file.path(),OpenFlags::SQLITE_OPEN_READ_ONLY|OpenFlags::SQLITE_OPEN_NO_MUTEX))?;
   sql(db.pragma_update(None,"trusted_schema","OFF"))?;
   let layers=layers(&db)?;drop(db);Ok(Self{file,layers})
 }
 pub fn import(&self,store:&LocalStore,table:&str)->Result<u32>{import_layer(store,self.file.path(),Some(table),false)}
 /// The caller creates a private staged layer and publishes it only after success.
 pub fn import_with_schema(&self,store:&LocalStore,table:&str)->Result<u32>{import_layer(store,self.file.path(),Some(table),true)}
}
pub fn import(store:&LocalStore,path:&Path)->Result<u32>{
 let snapshot=sqlite_snapshot(path,256*1024*1024)?;
 import_layer(store,snapshot.path(),None,false)
}
fn source_fields(tx:&rusqlite::Transaction<'_>,table:&str,geometry:&str)->Result<Vec<Field>> {
 let mut query=sql(tx.prepare("SELECT name,type,\"notnull\",pk FROM pragma_table_info(?1) ORDER BY cid"))?;
 let mut rows=sql(query.query([table]))?;
 let mut fields=Vec::new();
 while let Some(row)=sql(rows.next())? {
  let name:String=sql(row.get(0))?;
  if name==geometry{continue}
  let declared:String=sql(row.get(1))?;
  let normalized=declared.trim().to_ascii_uppercase();
  let mut max_length=None;
  let kind=match normalized.as_str(){
   "INT"|"INTEGER"|"TINYINT"|"SMALLINT"|"MEDIUMINT"=>Kind::Integer,
   "REAL"|"DOUBLE"|"FLOAT"=>Kind::Number,
   "BOOLEAN"=>Kind::Boolean,
   "TEXT"=>Kind::Text,
   text if text.starts_with("TEXT(")&&text.ends_with(')')=>{
    max_length=Some(text[5..text.len()-1].trim().parse().map_err(|_|"UNSUPPORTED_SOURCE_FIELD_TYPE")?);
    Kind::Text
   }
   _=>return Err("UNSUPPORTED_SOURCE_FIELD_TYPE"),
  };
  let required=sql(row.get::<_,bool>(2))? || sql(row.get::<_,i32>(3))?>0;
  fields.push(Field{name,kind,required,max_length,min:None,max:None});
 }
 ovg_mobile_engine::attributes::validate_schema(&fields).map_err(|_|"UNSUPPORTED_SOURCE_SCHEMA")?;
 Ok(fields)
}
fn import_layer(store:&LocalStore,path:&Path,selected:Option<&str>,preserve_schema:bool)->Result<u32>{
 let meta=std::fs::symlink_metadata(path).map_err(|_|"STORAGE_UNAVAILABLE")?;
 if !meta.file_type().is_file()||meta.len()>256*1024*1024{return Err("RESOURCE_LIMIT")}
 let mut db=sql(Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY|OpenFlags::SQLITE_OPEN_NO_MUTEX))?;
 sql(db.pragma_update(None,"trusted_schema","OFF"))?;sql(db.pragma_update(None,"query_only","ON"))?;
 sql(db.busy_timeout(std::time::Duration::from_secs(2)))?;
 let tx=sql(db.transaction())?;
 let app:i32=sql(tx.pragma_query_value(None,"application_id",|r|r.get(0)))?;
 if app!=0x47504b47{return Err("INVALID_GEOPACKAGE")}
 // Refuse known managed/private data. This is data import, never a protected-store reader.
 let protected:i64=sql(tx.query_row("SELECT count(*) FROM sqlite_master WHERE lower(name) LIKE '%managed%' OR lower(name) LIKE '%lease%'",[],|r|r.get(0)))?;
 if protected!=0{return Err("MANAGED_DATA_UNSUPPORTED")}
 let available=layers(&tx)?;
 let l=match selected{Some(name)=>available.into_iter().find(|l|l.table==name).ok_or("LAYER_NOT_FOUND")?,None if available.len()==1=>available.into_iter().next().unwrap(),_=>return Err("SELECT_LAYER_REQUIRED")};
 let Layer{table,column,epsg:srid,z,m}=l;
 if srid<=0||z!=0||m!=0{return Err("UNSUPPORTED_CRS_OR_DIMENSIONS")}
 let registered:i64=sql(tx.query_row("SELECT count(*) FROM gpkg_spatial_ref_sys WHERE srs_id=?1 AND upper(organization)='EPSG' AND organization_coordsys_id=?1",[srid],|r|r.get(0)))?;
 if registered!=1{return Err("UNSUPPORTED_CRS_METADATA")}
 let genuine:i64=sql(tx.query_row("SELECT count(*) FROM sqlite_master WHERE name=?1 AND type='table' AND upper(ltrim(sql)) LIKE 'CREATE TABLE%'",[&table],|r|r.get(0)))?;
 if genuine!=1{return Err("UNSUPPORTED_TABLE")}
 let own:i64=sql(tx.query_row("SELECT count(*) FROM sqlite_master WHERE name='ovg_local_metadata' AND type='table'",[],|r|r.get(0)))?;
 let fields=if preserve_schema {
   if own==1&&table=="features" {
     let has_schema:bool=sql(tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='ovg_attribute_schema')",[],|r|r.get(0)))?;
     let raw:Option<String>=if has_schema{sql(tx.query_row("SELECT fields_json FROM ovg_attribute_schema WHERE singleton=1",[],|r|r.get(0)).optional())?}else{None};
     raw.map(|s|serde_json::from_str::<Vec<Field>>(&s).map_err(|_|"INVALID_SOURCE_SCHEMA")).transpose()?
   }else{Some(source_fields(&tx,&table,&column)?)}
 }else{None};
 let booleans:std::collections::HashSet<&str>=fields.iter().flatten().filter(|f|matches!(f.kind,Kind::Boolean)).map(|f|f.name.as_str()).collect();
 let mut q=sql(tx.prepare(&format!("SELECT * FROM {} LIMIT 4097",ident(&table)?)))?;
 let names:Vec<String>=q.column_names().map(|s|s.to_string()).collect();
 if names.len()>256{return Err("RESOURCE_LIMIT")}
 let gi=names.iter().position(|n|n==&column).ok_or("INVALID_GEOPACKAGE")?;
 let mut rows=sql(q.query([]))?;let mut mutations=Vec::new();let mut total=0usize;
 while let Some(row)=sql(rows.next())?{
   if mutations.len()>=4096{return Err("RESOURCE_LIMIT")}
   let geom=match sql(row.get_ref(gi))?{ValueRef::Blob(b)=>wkb(b,srid,store.srid())?,_=>return Err("INVALID_GEOMETRY")};
   let mut attrs=Map::new();let mut id=Uuid::new_v4();
   for (i,name) in names.iter().enumerate(){
     if i==gi{continue}
     let v=sql(row.get_ref(i))?;
     if own==1&&table=="features"{
       if name=="stable_id"{if let ValueRef::Text(b)=v{id=Uuid::parse_str(std::str::from_utf8(b).map_err(|_|"INVALID_ATTRIBUTES")?).map_err(|_|"INVALID_ATTRIBUTES")?;}else{return Err("INVALID_ATTRIBUTES")}continue}
       if name=="attributes"{if let ValueRef::Text(b)=v{if b.len()>256*1024{return Err("RESOURCE_LIMIT")}attrs=serde_json::from_slice::<Map<String,Value>>(b).map_err(|_|"INVALID_ATTRIBUTES")?;}else{return Err("INVALID_ATTRIBUTES")}continue}
       if matches!(name.as_str(),"fid"|"revision"){continue}
     }
     let val=match v{ValueRef::Null=>Value::Null,ValueRef::Integer(n @ (0|1)) if booleans.contains(name.as_str())=>json!(n==1),ValueRef::Integer(n)=>json!(n),ValueRef::Real(n) if n.is_finite()=>json!(n),ValueRef::Text(b) if b.len()<=256*1024=>json!(std::str::from_utf8(b).map_err(|_|"INVALID_ATTRIBUTES")?),_=>return Err("UNSUPPORTED_ATTRIBUTE")};
     attrs.insert(name.clone(),val);
   }
   let attributes=Value::Object(attrs);
   total=total.checked_add(geom.len()+attributes.to_string().len()).ok_or("RESOURCE_LIMIT")?;
   if total>16*1024*1024{return Err("RESOURCE_LIMIT")}
   mutations.push(Mutation{operation_id:Uuid::new_v4(),feature_id:id,expected_revision:0,wkb:Some(geom),attributes});
 }
 drop(rows);drop(q);sql(tx.commit())?;
 if let Some(fields)=fields{store.set_attribute_schema(&fields).map_err(|_|"UNSUPPORTED_SOURCE_SCHEMA")?;}
 if mutations.is_empty(){return Ok(0)}
 let count=mutations.len() as u32;
 store.apply_batch(&mutations).map_err(|_|"IMPORT_TRANSACTION_FAILED")?;Ok(count)
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn header_rejects_extended_or_wrong_srid(){let mut b=vec![b'G',b'P',0,1,0,0,0,0,1];assert!(wkb(&b,4326,4326).is_err());b[3]=0x21;assert!(wkb(&b,4326,4326).is_err());}
 #[test]fn quote_identifier(){assert_eq!(ident("a\"b").unwrap(),"\"a\"\"b\"");}
 #[test]fn route_errors_keep_out_of_area_apart_from_unsupported_crs(){
  // GeoPackage header (little-endian SRID, no envelope) and a little-endian WKB point.
  let gp=|srid:i32,x:f64,y:f64|{let mut b=vec![b'G',b'P',0,1];b.extend(srid.to_le_bytes());b.push(1);b.extend(1u32.to_le_bytes());b.extend(x.to_le_bytes());b.extend(y.to_le_bytes());b};
  assert!(wkb(&gp(9212,491651.494,2258639.31),9212,4326).is_ok());
  assert_eq!(wkb(&gp(9212,500000.,9000000.),9212,4326),Err("TRANSFORMATION_OUT_OF_AREA"));
  assert_eq!(wkb(&gp(32650,500000.,1200000.),32650,4326),Err("UNSUPPORTED_CRS"));
  // SPEC 101: rows land in the layer CRS; a table already in it is kept as stored.
  let xy=|w:Vec<u8>|(f64::from_le_bytes(w[5..13].try_into().unwrap()),f64::from_le_bytes(w[13..21].try_into().unwrap()));
  let want=transform_national(4326,5897,Coord2D::new(105.86,21.04)).unwrap();
  let (x,y)=xy(wkb(&gp(4326,105.86,21.04),4326,5897).unwrap());
  assert!((x-want.x).abs()<1e-6&&(y-want.y).abs()<1e-6);
  assert_eq!(xy(wkb(&gp(5897,want.x,want.y),5897,5897).unwrap()),(want.x,want.y));
 }
 #[test]fn checkpointed_copy_rejects_sqlite_sidecars(){
  let dir=tempfile::tempdir().unwrap();let source=dir.path().join("input.gpkg");
  let contents=b"bounded checkpointed main database";fs::write(&source,contents).unwrap();
  let copy=checkpointed_copy(&source,1024).unwrap();assert_eq!(fs::read(copy.path()).unwrap(),contents);
  for suffix in ["-wal","-shm","-journal"]{
   let mut name=source.as_os_str().to_os_string();name.push(suffix);let sidecar=PathBuf::from(name);
   fs::write(&sidecar,b"untrusted sidecar").unwrap();
   assert!(matches!(checkpointed_copy(&source,1024),Err("CHECKPOINTED_GPKG_REQUIRED")),"{suffix}");
   fs::remove_file(sidecar).unwrap();
  }
 }
}

#[derive(Serialize)]
pub struct DirectPage{pub data:Value,pub next:Option<String>}
/// Explicitly granted read-only source. No import, snapshot or writeback.
/// The initial profile is indexed EPSG:4326 XY feature tables only.
pub struct Direct {
 db:Connection,_snapshot:tempfile::NamedTempFile,path:std::path::PathBuf,stamp:(u64,std::time::SystemTime),version:i64,
 pub layers:Vec<Layer>,
}
fn stamp(p:&Path)->Result<(u64,std::time::SystemTime)>{
 let m=std::fs::symlink_metadata(p).map_err(|_|"SOURCE_CHANGED")?;
 if !m.file_type().is_file(){return Err("SOURCE_CHANGED")}
 Ok((m.len(),m.modified().map_err(|_|"SOURCE_CHANGED")?))
}
impl Direct{
 pub fn open(p:&Path)->Result<Self>{
  let before=stamp(p)?;
  let snapshot=checkpointed_copy(p,256*1024*1024)?;
  let db=sql(Connection::open_with_flags(snapshot.path(),OpenFlags::SQLITE_OPEN_READ_ONLY|OpenFlags::SQLITE_OPEN_NO_MUTEX))?;
  sql(db.pragma_update(None,"trusted_schema","OFF"))?;
  sql(db.pragma_update(None,"query_only","ON"))?;
  sql(db.busy_timeout(std::time::Duration::from_secs(1)))?;
  let version=sql(db.pragma_query_value(None,"data_version",|r|r.get(0)))?;
  let layers=layers(&db)?;
  if before!=stamp(p)?||require_checkpointed(p).is_err(){return Err("SOURCE_CHANGED")}
  Ok(Self{db,_snapshot:snapshot,path:p.to_path_buf(),stamp:before,version,layers})
 }
 fn unchanged(&self)->Result<()>{
  let version:i64=sql(self.db.pragma_query_value(None,"data_version",|r|r.get(0)))?;
  if self.stamp!=stamp(&self.path)?||self.version!=version||require_checkpointed(&self.path).is_err(){return Err("SOURCE_CHANGED_REOPEN")}
  Ok(())
 }
 pub fn page(&self,table:&str,b:[f64;4],after:&str)->Result<DirectPage>{
  self.unchanged()?;
  if b.iter().any(|x|!x.is_finite())||b[0]>b[2]||b[1]>b[3]||b[0]< -180.||b[2]>180.||b[1]< -90.||b[3]>90.{return Err("INVALID_BBOX")}
  let layer=self.layers.iter().find(|l|l.table==table).ok_or("LAYER_NOT_FOUND")?;
  if layer.epsg!=4326||layer.z!=0||layer.m!=0{return Err("DIRECT_REQUIRES_WGS84_XY")}
  let registered:i64=sql(self.db.query_row("SELECT count(*) FROM gpkg_spatial_ref_sys WHERE srs_id=4326 AND upper(organization)='EPSG' AND organization_coordsys_id=4326",[],|r|r.get(0)))?;
  if registered!=1{return Err("UNSUPPORTED_CRS_METADATA")}
  let genuine:i64=sql(self.db.query_row("SELECT count(*) FROM sqlite_master WHERE name=?1 AND type='table' AND upper(ltrim(sql)) LIKE 'CREATE TABLE%'",[table],|r|r.get(0)))?;
  if genuine!=1{return Err("UNSUPPORTED_TABLE")}
  let idx=format!("rtree_{}_{}",layer.table,layer.column);
  let idx_sql:Option<String>=sql(self.db.query_row("SELECT sql FROM sqlite_master WHERE name=?1 AND type='table'",[&idx],|r|r.get(0)).optional())?;
  if !idx_sql.is_some_and(|s|s.to_ascii_lowercase().contains("using rtree(")){return Err("DIRECT_REQUIRES_RTREE")}
  let mut pk=sql(self.db.prepare("SELECT name,type FROM pragma_table_info(?1) WHERE pk>0 ORDER BY pk"))?;
  let keys=sql(pk.query_map([table],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))))?;
  let keys=sql(keys.collect::<rusqlite::Result<Vec<_>>>())?;
  if keys.len()!=1||!keys[0].1.eq_ignore_ascii_case("INTEGER"){return Err("UNSUPPORTED_PRIMARY_KEY")}
  let id=ident(&keys[0].0)?;let g=ident(&layer.column)?;
  let last=if after.is_empty(){i64::MIN}else{after.parse::<i64>().map_err(|_|"INVALID_CURSOR")?};
  let statement=format!("SELECT f.{id},length(f.{g}),CASE WHEN length(f.{g})<=1048576 THEN f.{g} ELSE NULL END FROM {} i JOIN {} f ON f.{id}=i.id WHERE f.{id}>?1 AND i.maxx>=?2 AND i.maxy>=?3 AND i.minx<=?4 AND i.miny<=?5 ORDER BY f.{id} LIMIT 513",ident(&idx)?,ident(table)?);
  let mut q=sql(self.db.prepare(&statement))?;let mut rows=sql(q.query(rusqlite::params![last,b[0],b[1],b[2],b[3]]))?;
  let mut features=Vec::new();let mut next=None;let mut bytes=0usize;
  let mut final_id=last;let mut scanned=0usize;
  while let Some(row)=sql(rows.next())?{
   let fid:i64=sql(row.get(0))?;
   if scanned==512{next=Some(final_id.to_string());break}scanned+=1;
   let raw:Option<Vec<u8>>=sql(row.get(2))?;
   let raw=raw.ok_or("GEOMETRY_TOO_LARGE_OR_NULL")?;
   let g=ovg_spatial::parse_xy_wkb(&wkb(&raw,4326,4326)?,&ValidationLimits::default()).map_err(|_|"INVALID_GEOMETRY")?;
   let bb=ovg_spatial::compute_bbox(&g.geometry).ok_or("INVALID_GEOMETRY")?;
   if bb.min_x<=b[2]&&bb.max_x>=b[0]&&bb.min_y<=b[3]&&bb.max_y>=b[1]{
    let f=json!({"type":"Feature","id":fid.to_string(),"geometry":to_geojson(&g.geometry),"properties":{"source_fid":fid.to_string()}});
    let size=f.to_string().len();
    if bytes+size>1024*1024{if features.is_empty(){return Err("RESOURCE_LIMIT")}next=Some(final_id.to_string());break}
    bytes+=size;features.push(f);
   }
   final_id=fid;
  }
  // A corrupt index can omit rows, so this profile requires separate index qualification.
  drop(rows);drop(q);self.unchanged()?;
  Ok(DirectPage{data:json!({"type":"FeatureCollection","features":features}),next})
 }
}
