//! Explicit 3D Tiles 1.1 region / static GLB / REPLACE / ENU subset.
//! Private immutable ZIP, numeric content grants only; no extraction or URI I/O.
use std::{fs,io::{Read,Write,Seek,SeekFrom},path::Path,collections::{BTreeMap,BTreeSet},sync::atomic::{AtomicBool,Ordering}};
use serde::Serialize;
use serde_json::Value;
type R<T>=Result<T,&'static str>;
const ZIP_MAX:u64=128*1024*1024;
const CONTENT_MAX:u64=4*1024*1024;
const TOTAL_MAX:u64=128*1024*1024;
const MAX_TILES:usize=256;
const I:[f64;16]=[1.,0.,0.,0.,0.,1.,0.,0.,0.,0.,1.,0.,0.,0.,0.,1.];
#[derive(Clone,Debug,Serialize)]
pub struct Tile{pub id:u32,pub region:[f64;6],pub error:f64,pub offset:[f64;3],pub bytes:u64,pub children:Vec<u32>}
#[derive(Clone,Debug,Serialize)]
pub struct Manifest{pub anchor:[f64;3],pub tiles:Vec<Tile>}
pub struct LocalTiles{file:tempfile::NamedTempFile,manifest:Manifest,paths:Vec<String>}
fn numbers<const N:usize>(v:&Value)->R<[f64;N]>{
 let a=v.as_array().filter(|v|v.len()==N).ok_or("INVALID_TILESET")?;
 let mut out=[0.;N];for(i,x)in a.iter().enumerate(){out[i]=x.as_f64().filter(|v|v.is_finite()).ok_or("INVALID_TILESET")?}Ok(out)
}
fn name(s:&str)->bool{
 !s.is_empty()&&s.len()<=240&&s.split('/').all(|p|!p.is_empty()&&p!="."&&p!=".."&&p.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'_'|b'-'|b'.')))&&s.ends_with(".glb")
}
// Refuse oversized central-directory entry counts before ZipArchive allocates.
// This local profile does not support ZIP64, split archives or archive comments.
fn checked_zip(mut f:fs::File)->R<zip::ZipArchive<fs::File>>{
 let size=f.metadata().map_err(|_|"INVALID_TILE_ZIP")?.len();if size<22||size>ZIP_MAX{return Err("TILE_ZIP_LIMIT")}
 f.seek(SeekFrom::End(-22)).map_err(|_|"INVALID_TILE_ZIP")?;
 let mut e=[0u8;22];f.read_exact(&mut e).map_err(|_|"INVALID_TILE_ZIP")?;
 let a=|i:usize|u16::from_le_bytes(e[i..i+2].try_into().unwrap());
 let b=|i:usize|u32::from_le_bytes(e[i..i+4].try_into().unwrap())as u64;
 let n=a(10)as usize;
 if e[..4]!=[0x50,0x4b,0x05,0x06]||a(4)!=0||a(6)!=0||a(8)!=a(10)||a(20)!=0||n<2||n>MAX_TILES+1||b(12)>2*1024*1024||b(16).checked_add(b(12))!=Some(size-22){return Err("INVALID_TILE_ZIP_DIRECTORY")}
 f.seek(SeekFrom::Start(0)).map_err(|_|"INVALID_TILE_ZIP")?;
 let zip=zip::ZipArchive::new(f).map_err(|_|"INVALID_TILE_ZIP")?;
 if zip.len()!=n{return Err("INVALID_TILE_ZIP_DIRECTORY")}Ok(zip)
}
fn read_zip<Rd:Read+Seek>(zip:&mut zip::ZipArchive<Rd>,path:&str,limit:u64)->R<Vec<u8>>{
 let mut f=zip.by_name(path).map_err(|_|"TILE_CONTENT_MISSING")?;
 let n=f.size();if n==0||n>limit{return Err("TILE_CONTENT_LIMIT")}
 let mut b=Vec::with_capacity(n as usize);(&mut f).take(limit+1).read_to_end(&mut b).map_err(|_|"INVALID_TILE_ZIP")?;
 if b.len()as u64!=n{return Err("INVALID_TILE_ZIP")}Ok(b)
}
fn anchor(m:[f64;16])->R<[f64;3]>{
 // Standard east-north-up local coordinates -> WGS84 Earth-centred frame.
 let lon=m[9].atan2(m[8]);let lat=m[10].asin();
 let (sl,cl)=lon.sin_cos();let (sp,cp)=lat.sin_cos();
 let axes=[-sl,cl,0.,0.,-sp*cl,-sp*sl,cp,0.,cp*cl,cp*sl,sp,0.];
 if !lat.is_finite()||lat.to_degrees().abs()>85.||m[15]!=1.||(0..12).any(|i|(m[i]-axes[i]).abs()>1e-7){return Err("TILESET_ENU_REQUIRED")}
 let n=6378137./(1.-0.0066943799901413165*sp*sp).sqrt();
 let ground=[n*cp*cl,n*cp*sl,n*(1.-0.0066943799901413165)*sp];
 let up=[cp*cl,cp*sl,sp];let h=(0..3).map(|i|(m[12+i]-ground[i])*up[i]).sum::<f64>();
 if !(-12000.0..=22000.0).contains(&h)||(0..3).any(|i|(m[12+i]-ground[i]-h*up[i]).abs()>0.05){return Err("TILESET_ENU_REQUIRED")}
 Ok([lon.to_degrees(),lat.to_degrees(),h])
}
fn region(v:&Value)->R<[f64;6]>{
 let mut b=numbers::<6>(&v["region"])?;
 if v.as_object().is_none_or(|o|o.len()!=1)||b[0]< -std::f64::consts::PI||b[2]>std::f64::consts::PI||b[1]< -85f64.to_radians()||b[3]>85f64.to_radians()||b[0]>=b[2]||b[1]>=b[3]||b[4]< -12000.||b[5]>100000.||b[4]>b[5]{return Err("TILESET_REGION_REQUIRED")}
 for x in &mut b[..4]{*x=x.to_degrees()}
 if b[2]-b[0]>2.||b[3]-b[1]>2.{return Err("TILESET_REGION_LIMIT")}Ok(b)
}
fn error(v:&Value)->R<f64>{v.as_f64().filter(|n|n.is_finite()&&(0.0..=1e6).contains(n)).ok_or("INVALID_TILESET")}
fn fields(v:&Value,allowed:&[&str])->R<()>{
 if v.as_object().is_none_or(|o|o.keys().any(|k|!allowed.contains(&k.as_str()))){return Err("TILESET_UNSUPPORTED_FIELD")}Ok(())
}
fn walk(v:&Value,depth:usize,parent:Option<([f64;6],f64)>,offset:[f64;3],sizes:&BTreeMap<String,u64>,used:&mut BTreeSet<String>,tiles:&mut Vec<Tile>,paths:&mut Vec<String>)->R<u32>{
 if depth>12||tiles.len()>=MAX_TILES{return Err("TILESET_HIERARCHY_LIMIT")}
 fields(v,&["boundingVolume","geometricError","refine","transform","content","children"])?;
 if depth==0&&v["refine"]!="REPLACE"||v.get("refine").is_some_and(|x|x!="REPLACE"){return Err("TILESET_REPLACE_REQUIRED")}
 let b=region(&v["boundingVolume"])?;let e=error(&v["geometricError"])?;
 if let Some((p,pe))=parent{if e>pe||(0..2).any(|i|b[i]<p[i]-1e-9||b[i+2]>p[i+2]+1e-9)||b[4]<p[4]||b[5]>p[5]{return Err("TILESET_CHILD_OUTSIDE_PARENT")}}
 let mut offset=offset;
 if depth>0{if let Some(t)=v.get("transform"){let m=numbers::<16>(t)?;if (0..16).filter(|i|!(12..15).contains(i)).any(|i|(m[i]-I[i]).abs()>1e-12){return Err("TILESET_TRANSLATION_ONLY")}for i in 0..3{offset[i]+=m[12+i];if offset[i].abs()>10000.{return Err("TILESET_TRANSLATION_LIMIT")}}}}
 fields(&v["content"],&["uri"])?;
 let uri=v["content"]["uri"].as_str().filter(|s|name(s)).ok_or("TILESET_LOCAL_GLB_REQUIRED")?;
 let bytes=*sizes.get(uri).ok_or("TILE_CONTENT_MISSING")?;
 if !used.insert(uri.to_owned()){return Err("TILE_CONTENT_REUSED")}
 let id=tiles.len()as u32;tiles.push(Tile{id,region:b,error:e,offset,bytes,children:vec![]});paths.push(uri.into());
 if let Some(ch)=v.get("children"){let arr=ch.as_array().filter(|v|!v.is_empty()&&v.len()<=8).ok_or("TILESET_HIERARCHY_LIMIT")?;
  for c in arr{let child=walk(c,depth+1,Some((b,e)),offset,sizes,used,tiles,paths)?;tiles[id as usize].children.push(child)}
 }
 Ok(id)
}
impl LocalTiles{
 pub fn open(path:&Path)->R<Self>{
  let meta=fs::symlink_metadata(path).map_err(|_|"INVALID_TILE_ZIP")?;
  if !meta.file_type().is_file()||meta.len()==0||meta.len()>ZIP_MAX{return Err("TILE_ZIP_LIMIT")}
  let mut file=tempfile::NamedTempFile::new().map_err(|_|"STORAGE_UNAVAILABLE")?;
  let n=std::io::copy(&mut fs::File::open(path).map_err(|_|"INVALID_TILE_ZIP")?.take(ZIP_MAX+1),file.as_file_mut()).map_err(|_|"STORAGE_UNAVAILABLE")?;
  if n!=meta.len(){return Err("SOURCE_CHANGED")}file.as_file_mut().flush().map_err(|_|"STORAGE_UNAVAILABLE")?;
  let mut zip=checked_zip(file.reopen().map_err(|_|"INVALID_TILE_ZIP")?)?;
  if zip.len()<2||zip.len()>MAX_TILES+1{return Err("TILESET_HIERARCHY_LIMIT")}
  let mut sizes=BTreeMap::new();let mut total=0;
  for i in 0..zip.len() {
   let entry = zip.by_index(i).map_err(|_| "INVALID_TILE_ZIP")?;
   let path = entry.name().map_err(|_| "INVALID_TILE_ZIP_ENTRY")?;
   let size = entry.size();
   let manifest = path == "tileset.json";
   let limit = if manifest { 256 * 1024 } else { CONTENT_MAX };
   if entry.is_dir()
       || entry.is_symlink()
       || !matches!(entry.compression(), zip::CompressionMethod::Stored | zip::CompressionMethod::Deflated)
       || (!manifest && !name(path.as_ref()))
       || size == 0
       || size > limit
       || size > entry.compressed_size().max(1).saturating_mul(200)
       || sizes.insert(path.into_owned(), size).is_some()
   {
       return Err("INVALID_TILE_ZIP_ENTRY");
   }
   total+=size;if total>TOTAL_MAX{return Err("TILE_ZIP_LIMIT")}
  }
  let raw=read_zip(&mut zip,"tileset.json",256*1024)?;
  let doc:Value=serde_json::from_slice(&raw).map_err(|_|"INVALID_TILESET")?;
  fields(&doc,&["asset","geometricError","root"])?;fields(&doc["asset"],&["version","tilesetVersion"])?;
  if doc["asset"]["version"]!="1.1"{return Err("TILESET_VERSION_REQUIRED")}
  let a=anchor(numbers::<16>(&doc["root"]["transform"])?)?;
  let mut tiles=Vec::new();let mut paths=Vec::new();let mut used=BTreeSet::new();
  walk(&doc["root"],0,None,[0.;3],&sizes,&mut used,&mut tiles,&mut paths)?;
  let r=&tiles[0].region;if error(&doc["geometricError"])?<tiles[0].error||a[0]<r[0]||a[0]>r[2]||a[1]<r[1]||a[1]>r[3]{return Err("TILESET_ROOT_REGION")}
  if used.len()+1!=sizes.len(){return Err("TILESET_UNUSED_ENTRY")}
  // Validate containers before granting any content; decode triangle buffers
  // only for selected tiles via the existing shared static mesh parser.
  for p in &paths{crate::resource_files::Glb::from_bytes(read_zip(&mut zip,p,CONTENT_MAX)?)?;}
  Ok(Self{file,manifest:Manifest{anchor:a,tiles},paths})
 }
 pub fn count(&self)->u64{self.paths.len()as u64}
 pub fn manifest(&self)->&Manifest{&self.manifest}
 pub fn read(&self,id:u32,cancel:&AtomicBool)->R<Vec<u8>>{
  if cancel.load(Ordering::Acquire){return Err("CANCELLED")}
  let p=self.paths.get(id as usize).ok_or("INVALID_TILE_ID")?;
  let mut zip=checked_zip(self.file.reopen().map_err(|_|"INVALID_TILE_ZIP")?)?;
  let b=read_zip(&mut zip,p,CONTENT_MAX)?;
  if cancel.load(Ordering::Acquire){return Err("CANCELLED")}Ok(b)
 }
}
#[cfg(test)]mod tests{
 use super::*;
 use serde_json::json;
 fn fixture_doc()->Value{
  // At longitude/latitude zero: east=(0,1,0), north=(0,0,1), up=(1,0,0).
  json!({"asset":{"version":"1.1"},"geometricError":100,"root":{"boundingVolume":{"region":[-0.001,-0.001,0.001,0.001,-10,100]},"geometricError":50,"refine":"REPLACE","transform":[0,1,0,0,0,0,1,0,1,0,0,0,6378137,0,0,1],"content":{"uri":"root.glb"},"children":[{"boundingVolume":{"region":[-0.0005,-0.0005,0.0005,0.0005,-10,100]},"geometricError":0,"transform":[1,0,0,0,0,1,0,0,0,0,1,0,2,3,4,1],"content":{"uri":"detail/child.glb"}}]}})
 }
 fn triangle()->Vec<u8>{
  let doc=json!({"asset":{"version":"2.0"},"buffers":[{"byteLength":36}],"bufferViews":[{"buffer":0,"byteLength":36}],"accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}],"meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],"nodes":[{"mesh":0}],"scenes":[{"nodes":[0]}],"scene":0});
  let mut j=serde_json::to_vec(&doc).unwrap();while j.len()%4!=0{j.push(b' ')}
  let mut b=b"glTF".to_vec();for x in [2u32,(28+j.len()+36)as u32,j.len()as u32,0x4e4f534a]{b.extend(x.to_le_bytes())}b.extend(j);
  b.extend(36u32.to_le_bytes());b.extend(0x004e4942u32.to_le_bytes());for x in [0f32,0.,0.,1.,0.,0.,0.,1.,0.]{b.extend(x.to_le_bytes())}b
 }
 fn archive(path:&Path,doc:&Value,extra:Option<&str>){
  archive_with_compression(path, doc, extra, zip::CompressionMethod::Stored);
 }
 fn archive_with_compression(
  path: &Path,
  doc: &Value,
  extra: Option<&str>,
  compression: zip::CompressionMethod,
 ) {
  let mut w=zip::ZipWriter::new(fs::File::create(path).unwrap());
  let opt=zip::write::SimpleFileOptions::default().compression_method(compression);
  w.start_file("tileset.json",opt).unwrap();w.write_all(&serde_json::to_vec(doc).unwrap()).unwrap();
  for name in ["root.glb","detail/child.glb"]{w.start_file(name,opt).unwrap();w.write_all(&triangle()).unwrap();}
  if let Some(name)=extra{w.start_file(name,opt).unwrap();w.write_all(&triangle()).unwrap();}
  w.finish().unwrap();
 }
 #[test]fn enu_anchor_at_nonzero_geographic_location(){
  let lon=106.7f64.to_radians();let lat=11.0f64.to_radians();let (sl,cl)=lon.sin_cos();let (sp,cp)=lat.sin_cos();let h=125.;
  let n=6378137./(1.-0.0066943799901413165*sp*sp).sqrt();
  let m=[-sl,cl,0.,0.,-sp*cl,-sp*sl,cp,0.,cp*cl,cp*sl,sp,0.,(n+h)*cp*cl,(n+h)*cp*sl,(n*(1.-0.0066943799901413165)+h)*sp,1.];
  let a=anchor(m).unwrap();assert!((a[0]-106.7).abs()<1e-9);assert!((a[1]-11.).abs()<1e-9);assert!((a[2]-h).abs()<1e-6);
  let mut bad=m;bad[12]+=1000.;assert!(anchor(bad).is_err());
 }
 #[test]fn explicit_tileset_roundtrip_and_grants(){
  let d=tempfile::tempdir().unwrap();let p=d.path().join("tiles.zip");archive(&p,&fixture_doc(),None);
  let t=LocalTiles::open(&p).unwrap();fs::remove_file(&p).unwrap();assert_eq!(t.count(),2);
  assert_eq!(t.manifest.anchor,[0.,0.,0.]);assert_eq!(t.manifest.tiles[0].children,vec![1]);assert_eq!(t.manifest.tiles[1].offset,[2.,3.,4.]);
  assert_eq!(t.read(1,&AtomicBool::new(false)).unwrap(),triangle());assert!(t.read(2,&AtomicBool::new(false)).is_err());assert!(t.read(0,&AtomicBool::new(true)).is_err());
 }
 #[test]
 fn deflated_tileset_roundtrip() {
  let directory = tempfile::tempdir().unwrap();
  let path = directory.path().join("tiles.zip");
  archive_with_compression(&path, &fixture_doc(), None, zip::CompressionMethod::Deflated);
  let tiles = LocalTiles::open(&path).unwrap();
  assert_eq!(tiles.count(), 2);
  assert_eq!(tiles.read(1, &AtomicBool::new(false)).unwrap(), triangle());
 }
 #[test]fn real_tiles_backup_and_reopen(){
  use ovg_project_store::Store;use uuid::Uuid;
  let d=tempfile::tempdir().unwrap();let p=d.path().join("tiles.zip");archive(&p,&fixture_doc(),None);
  let t=LocalTiles::open(&p).unwrap();let expected=t.read(1,&AtomicBool::new(false)).unwrap();drop(t);
  let s=Store::create(&d.path().join("project.sqlite")).unwrap();let id=Uuid::new_v4();let c=AtomicBool::new(false);
  s.attach_asset(id,"tiles3d",None,&p,0,&c).unwrap();let backup=d.path().join("backup.sqlite");s.backup_copy(&backup,1,&c).unwrap();drop(s);fs::remove_file(&p).unwrap();
  let restored=d.path().join("restored.sqlite");Store::restore_copy(&backup,&restored,&c).unwrap();let s=Store::reopen(&restored).unwrap();
  let q=d.path().join("copy.zip");s.materialize_asset(id,&q,&c).unwrap();let t=LocalTiles::open(&q).unwrap();assert_eq!(t.read(1,&c).unwrap(),expected);assert_eq!(t.count(),2);
 }
 #[test]fn central_directory_count_preflight(){
  let d=tempfile::tempdir().unwrap();let p=d.path().join("tiles.zip");archive(&p,&fixture_doc(),None);
  let mut b=fs::read(&p).unwrap();let n=b.len();b[n-14..n-12].copy_from_slice(&u16::MAX.to_le_bytes());b[n-12..n-10].copy_from_slice(&u16::MAX.to_le_bytes());fs::write(&p,b).unwrap();
  assert!(matches!(LocalTiles::open(&p),Err("INVALID_TILE_ZIP_DIRECTORY")));
 }
 #[test]fn reject_external_and_unsupported_hierarchy(){
  let d=tempfile::tempdir().unwrap();let p=d.path().join("tiles.zip");let mut doc=fixture_doc();doc["root"]["children"][0]["content"]["uri"]=json!("https://example.org/a.glb");archive(&p,&doc,None);assert!(LocalTiles::open(&p).is_err());
  archive(&p,&fixture_doc(),Some("../escape.glb"));assert!(LocalTiles::open(&p).is_err());
  archive(&p,&fixture_doc(),Some("unused.glb"));assert!(LocalTiles::open(&p).is_err());
  let mut doc=fixture_doc();doc["root"]["children"][0]["transform"][0]=json!(2);archive(&p,&doc,None);assert!(LocalTiles::open(&p).is_err());
  let mut doc=fixture_doc();doc["root"]["children"][0]["boundingVolume"]["region"][0]=json!(-0.002);archive(&p,&doc,None);assert!(LocalTiles::open(&p).is_err());
 }
}
