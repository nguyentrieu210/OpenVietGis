//! Local LAZ/COPC provider. Opens immutable private staging files per bounded read.
use std::{fs,io::{Read,Seek,SeekFrom,Cursor},path::Path,sync::atomic::{AtomicBool,Ordering},collections::{HashSet,BTreeSet}};
#[path="copc_scene.rs"]
pub mod copc_scene;
type Result<T>=std::result::Result<T,&'static str>;
const MAX:u64=512*1024*1024;
const POINTS:u64=2048;
const MAX_CHUNK_POINTS:u64=1_000_000;
const MAX_CHUNK_BYTES:u64=32*1024*1024;
const MAX_CHUNKS:u32=1_000_000;
#[derive(Debug)]
struct Chunk{first:u64,count:u64,offset:u64,bytes:u64}
struct Indexed{header:las::Header,vlr:laz::LazVlr,chunks:Vec<Chunk>}
pub struct Cloud{scene:Option<copc_scene::Scene>,file:tempfile::NamedTempFile,count:u64,copc:Option<CopcIndex>,index:Option<Indexed>}
impl Indexed{
 fn open(path:&Path,header:las::Header,size:u64)->Result<Self>{
  let vlr=header.laz_vlr().map_err(|_|"INVALID_LAZ")?;
  if vlr.items_size()!=u64::from(header.point_format().len())||vlr.items_size()==0{return Err("INVALID_LAZ")}
  let mut f=fs::File::open(path).map_err(|_|"INVALID_LAZ")?;
  let raw=las::raw::Header::read_from(&mut f).map_err(|_|"INVALID_LAZ")?;
  let start=u64::from(raw.offset_to_point_data);if start.checked_add(8).is_none_or(|n|n>=size){return Err("INVALID_LAZ")}
  f.seek(SeekFrom::Start(start)).map_err(|_|"INVALID_LAZ")?;
  let mut buf=[0u8;8];f.read_exact(&mut buf).map_err(|_|"INVALID_LAZ")?;
  let mut table=i64::from_le_bytes(buf);
  if table<=start as i64{f.seek(SeekFrom::End(-8)).map_err(|_|"INVALID_LAZ")?;f.read_exact(&mut buf).map_err(|_|"INVALID_LAZ")?;table=i64::from_le_bytes(buf);}
  let table=u64::try_from(table).map_err(|_|"INVALID_LAZ")?;
  if table<=start+8||table.checked_add(8).is_none_or(|n|n>size){return Err("LAZ_CHUNK_TABLE_REQUIRED")}
  // Inspect table header before library allocation; hostile chunk count is not trusted.
  f.seek(SeekFrom::Start(table)).map_err(|_|"INVALID_LAZ")?;f.read_exact(&mut buf).map_err(|_|"INVALID_LAZ")?;
  let version=u32::from_le_bytes(buf[..4].try_into().unwrap());let n=u32::from_le_bytes(buf[4..].try_into().unwrap());
  if version!=0||n==0||n>MAX_CHUNKS||u64::from(n)>header.number_of_points(){return Err("LAZ_CHUNK_TABLE_LIMIT")}
  f.seek(SeekFrom::Start(start)).map_err(|_|"INVALID_LAZ")?;
  let entries=laz::laszip::ChunkTable::read_from(&mut f,&vlr).map_err(|_|"INVALID_LAZ")?;
  if entries.len()!=n as usize{return Err("INVALID_LAZ")}
  let total=header.number_of_points();let mut first=0u64;let mut offset=start+8;let mut chunks=Vec::with_capacity(entries.len());
  for (i,e) in entries.as_ref().iter().enumerate(){
   let remaining=total.checked_sub(first).ok_or("INVALID_LAZ")?;
   let count=if !vlr.uses_variable_size_chunks()&&i+1==entries.len(){remaining.min(e.point_count)}else{e.point_count};
   if count==0||count>remaining||count>MAX_CHUNK_POINTS||e.byte_count==0||e.byte_count>MAX_CHUNK_BYTES{return Err("LAZ_CHUNK_LIMIT")}
   let end=offset.checked_add(e.byte_count).filter(|v|*v<=table).ok_or("INVALID_LAZ")?;
   chunks.push(Chunk{first,count,offset,bytes:e.byte_count});first+=count;offset=end;
  }
  if first!=total||offset!=table{return Err("INVALID_LAZ")}
  Ok(Self{header,vlr,chunks})
 }
 fn range(&self,path:&Path,offset:u64,count:u64)->Result<Vec<u8>>{
  let end=offset.checked_add(count).ok_or("INVALID_CHUNK")?;
  let mut result=Vec::with_capacity((count*24)as usize);
  let mut f=fs::File::open(path).map_err(|_|"INVALID_LAZ")?;
  let first=self.chunks.partition_point(|c|c.first+c.count<=offset);
  for c in self.chunks[first..].iter().take_while(|c|c.first<end){
   // Use the real compressed chunk and decode from its start. Upstream seek
   // on the final arithmetic-coded chunk can stop before its final points;
   // variable-size chunks also require cumulative offsets, not modulo.
   let mut data=Vec::with_capacity(c.bytes as usize+128);
   data.extend_from_slice(&(8+c.bytes).to_le_bytes());f.seek(SeekFrom::Start(c.offset)).map_err(|_|"INVALID_LAZ")?;
   let copied=std::io::copy(&mut (&mut f).take(c.bytes),&mut data).map_err(|_|"INVALID_LAZ")?;
   if copied!=c.bytes{return Err("TRUNCATED_LAZ")}
   let mut table=laz::laszip::ChunkTable::with_capacity(1);
   table.push(laz::laszip::ChunkTableEntry{point_count:c.count,byte_count:c.bytes});
   table.write_to(&mut data,&self.vlr).map_err(|_|"INVALID_LAZ")?;
   let mut decoder=laz::LasZipDecompressor::new(Cursor::new(data),self.vlr.clone()).map_err(|_|"INVALID_LAZ")?;
   let mut raw=vec![0u8;self.vlr.items_size()as usize];
   for i in c.first..end.min(c.first+c.count){
    decoder.decompress_one(&mut raw).map_err(|_|"INVALID_LAZ")?;
    if i>=offset{
     let p=las::raw::Point::read_from(Cursor::new(&raw),self.header.point_format()).map_err(|_|"INVALID_LAZ")?;
     let p=las::Point::new(p,self.header.transforms());append(&mut result,[p.x,p.y,p.z])?;
    }
   }
  }
  if result.len()!=count as usize*24{return Err("TRUNCATED_LAZ")}Ok(result)
 }
}
// Read only COPC hierarchy pages inside the immutable staged file. Cross-check
// every data node with the already validated LAZ chunk table. No recursion,
// unbounded page traversal, or upstream COPC seek is used for local queries.
struct CopcNode{key:[i32;4],chunk:usize,bounds:[f64;6]}
struct CopcIndex{nodes:Vec<CopcNode>}
fn u64_at(b:&[u8],i:usize)->u64{u64::from_le_bytes(b[i..i+8].try_into().unwrap())}
fn i32_at(b:&[u8],i:usize)->i32{i32::from_le_bytes(b[i..i+4].try_into().unwrap())}
fn overlap(a:[f64;6],b:[f64;6])->bool{(0..3).all(|i|a[i]<=b[i+3]&&a[i+3]>=b[i])}
impl CopcIndex{
 fn open(path:&Path,index:&Indexed,size:u64)->Result<Self>{
  let mut info=index.header.all_vlrs().filter(|v|v.user_id.eq_ignore_ascii_case("copc")&&v.record_id==1);
  let raw=&info.next().ok_or("INVALID_COPC")?.data;
  if raw.len()!=160||info.next().is_some()||!index.vlr.uses_variable_size_chunks(){return Err("INVALID_COPC")}
  let center=[f64::from_bits(u64_at(raw,0)),f64::from_bits(u64_at(raw,8)),f64::from_bits(u64_at(raw,16))];
  let half=f64::from_bits(u64_at(raw,24));let spacing=f64::from_bits(u64_at(raw,32));
  if center.iter().any(|v|!v.is_finite()||v.abs()>1e12)||!half.is_finite()||half<=0.||half>1e12||!spacing.is_finite()||spacing<=0.{return Err("INVALID_COPC")}
  let root=(u64_at(raw,40),u64_at(raw,48));
  let last=index.chunks.last().ok_or("INVALID_COPC")?;let data_end=last.offset+last.bytes;
  let mut f=fs::File::open(path).map_err(|_|"INVALID_COPC")?;
  let mut pages=vec![(root.0,root.1,None::<[i32;4]>)];let mut ranges=BTreeSet::new();let mut keys=HashSet::new();let mut used=HashSet::new();let mut nodes=Vec::new();let mut entries=0usize;
  while let Some((offset,length,parent))=pages.pop(){
   let end=offset.checked_add(length).filter(|n|*n<=size).ok_or("INVALID_COPC")?;
   if offset<data_end||length==0||length%32!=0||length>2*1024*1024||ranges.len()>=4096||ranges.range(..=(offset,u64::MAX)).next_back().is_some_and(|(_,b)|*b>offset)||ranges.range((offset,0)..).next().is_some_and(|(a,_)|*a<end){return Err("COPC_HIERARCHY_LIMIT")}
   ranges.insert((offset,end));entries+=length as usize/32;if entries>65536{return Err("COPC_HIERARCHY_LIMIT")}
   let mut page=vec![0u8;length as usize];f.seek(SeekFrom::Start(offset)).and_then(|_|f.read_exact(&mut page)).map_err(|_|"INVALID_COPC")?;
   let mut found_parent=parent.is_none();
   for row in page.chunks_exact(32){
    let key=[i32_at(row,0),i32_at(row,4),i32_at(row,8),i32_at(row,12)];let depth=key[0];
    if !(0..=24).contains(&depth)||key[1..].iter().any(|v|*v<0||*v>=1i32<<depth){return Err("INVALID_COPC_KEY")}
    if let Some(p)=parent{if depth<p[0]||(1..4).any(|i|key[i]>>(depth-p[0])!=p[i]){return Err("INVALID_COPC_KEY")}if key==p{found_parent=true}}
    let pos=u64_at(row,16);let bytes=i32_at(row,24);let points=i32_at(row,28);
    if points == -1{
     if bytes<=0||parent==Some(key)||pages.len()>=4096{return Err("COPC_HIERARCHY_LIMIT")}
     pages.push((pos,bytes as u64,Some(key)));continue
    }
    if points<0||!keys.insert(key){return Err("INVALID_COPC_KEY")}
    if points==0{if pos!=0||bytes!=0{return Err("INVALID_COPC")}continue}
    let ci=index.chunks.binary_search_by_key(&pos,|c|c.offset).map_err(|_|"COPC_CHUNK_MISMATCH")?;
    let c=&index.chunks[ci];
    if bytes<=0||c.bytes!=bytes as u64||c.count!=points as u64||!used.insert(ci){return Err("COPC_CHUNK_MISMATCH")}
    let width=2.*half/(1u32<<depth)as f64;let mut bounds=[0.;6];
    for i in 0..3{bounds[i]=center[i]-half+width*key[i+1]as f64;bounds[i+3]=bounds[i]+width}
    nodes.push(CopcNode{key,chunk:ci,bounds});
   }
   if !found_parent{return Err("INVALID_COPC_KEY")}
  }
  if used.len()!=index.chunks.len()||!keys.contains(&[0;4]){return Err("COPC_CHUNK_MISMATCH")}
  for k in &keys{if k[0]>0&&!keys.contains(&[k[0]-1,k[1]>>1,k[2]>>1,k[3]>>1]){return Err("INVALID_COPC_KEY")}}
  nodes.sort_by_key(|n|(n.key,n.chunk));Ok(Self{nodes})
 }
 fn query(&self,index:&Indexed,path:&Path,b:[f64;6],min:i32,max:i32,cancel:&AtomicBool)->Result<Vec<u8>>{
  if !(0..=16).contains(&min)||!(min..=16).contains(&max)||b.iter().any(|v|!v.is_finite()||v.abs()>1e12)||(0..3).any(|i|b[i]>b[i+3]){return Err("INVALID_QUERY")}
  let mut out=Vec::new();let mut decoded=0u64;let mut read=0u64;
  for node in self.nodes.iter().filter(|n|(min..=max).contains(&n.key[0])&&overlap(n.bounds,b)){
   if cancel.load(Ordering::Acquire){return Err("CANCELLED")}
   let c=&index.chunks[node.chunk];decoded+=c.count;read+=c.bytes;
   if decoded>131072||read>32*1024*1024{return Err("POINT_DENSITY_LIMIT")}
   let data=index.range(path,c.first,c.count)?;
   for p in data.chunks_exact(24){
    let xyz=[f64::from_bits(u64_at(p,0)),f64::from_bits(u64_at(p,8)),f64::from_bits(u64_at(p,16))];
    if (0..3).all(|i|xyz[i]>=b[i]&&xyz[i]<=b[i+3]){
     if out.len()>=POINTS as usize*24{return Err("POINT_DENSITY_LIMIT")}out.extend_from_slice(p)
    }
   }
  }
  if cancel.load(Ordering::Acquire){return Err("CANCELLED")}Ok(out)
 }
}
impl Cloud{
 pub fn open(path:&Path,copc:bool)->Result<Self>{
  let m=fs::symlink_metadata(path).map_err(|_|"STORAGE_UNAVAILABLE")?;
  if !m.file_type().is_file()||m.len()>MAX{return Err("RESOURCE_LIMIT")}
  let mut file=tempfile::NamedTempFile::new().map_err(|_|"STORAGE_UNAVAILABLE")?;
  let mut src=fs::File::open(path).map_err(|_|"STORAGE_UNAVAILABLE")?.take(MAX+1);
  let size=std::io::copy(&mut src,file.as_file_mut()).map_err(|_|"STORAGE_UNAVAILABLE")?;
  if size!=m.len(){return Err("SOURCE_CHANGED")}
  file.as_file().sync_all().map_err(|_|"STORAGE_UNAVAILABLE")?;
  let header=las::Header::new(fs::File::open(file.path()).map_err(|_|"INVALID_LAZ")?).map_err(|_|"INVALID_LAZ")?;let count=header.number_of_points();
  if count==0||count>100_000_000{return Err("RESOURCE_LIMIT")}
  let index=if header.point_format().is_compressed{Some(Indexed::open(file.path(),header,size)?)}else{None};
  let copc=if copc{Some(CopcIndex::open(file.path(),index.as_ref().ok_or("INVALID_COPC")?,size)?)}else{None};
  let scene=if copc.is_some(){index.as_ref().and_then(|i|copc_scene::Scene::open(file.path(),size,&i.header).ok())}else{None};
  Ok(Self{scene,file,count,copc,index})
 }
 pub fn reader(&self)->Result<las::Reader>{las::Reader::from_path(self.file.path()).map_err(|_|"INVALID_LAZ")}
 pub fn count(&self)->u64{self.count}
 pub fn scene_metadata(&self,epsg:u32)->Option<copc_scene::Metadata>{
  self.scene.as_ref()?.metadata(epsg).ok()
 }
 pub fn scene_view(&mut self,epsg:u32,request:copc_scene::Request,cancel:&AtomicBool)->Result<Vec<u8>>{
  self.scene.as_mut().ok_or("COPC_STREAM_PROFILE_UNSUPPORTED")?.run(epsg,request,cancel)
 }
 pub fn chunk(&self,n:u32)->Result<Vec<u8>>{
  let offset=u64::from(n)*POINTS;if offset>=self.count{return Err("INVALID_CHUNK")}
  if let Some(index)=&self.index{return index.range(self.file.path(),offset,(self.count-offset).min(POINTS))}
  let mut r=las::Reader::from_path(self.file.path()).map_err(|_|"INVALID_LAZ")?;
  r.seek(offset).map_err(|_|"INVALID_LAZ")?;
  let mut out=Vec::with_capacity((POINTS*24)as usize);
  for _ in 0..(self.count-offset).min(POINTS){
    let p=r.read_point().map_err(|_|"INVALID_LAZ")?.ok_or("TRUNCATED_LAZ")?;
    append(&mut out,[p.x,p.y,p.z])?;
  }
  Ok(out)
 }
 pub fn query(&self,b:[f64;6],level:i32)->Result<Vec<u8>>{
  self.query_range(b,level,level,&AtomicBool::new(false))
 }
 pub fn query_lod(&self,b:[f64;6],level:i32,cancel:&AtomicBool)->Result<Vec<u8>>{
  self.query_range(b,0,level,cancel)
 }
 fn query_range(&self,b:[f64;6],min:i32,max:i32,cancel:&AtomicBool)->Result<Vec<u8>>{
  self.copc.as_ref().ok_or("UNSUPPORTED_SPATIAL_QUERY")?.query(self.index.as_ref().ok_or("INVALID_COPC")?,self.file.path(),b,min,max,cancel)
 }
}
fn append(out:&mut Vec<u8>,p:[f64;3])->Result<()>{
 if p.iter().any(|v|!v.is_finite()){return Err("INVALID_POINT")}
 for n in p{out.extend(n.to_le_bytes())}Ok(())
}

#[cfg(test)]
mod tests{
 use super::*;
 #[test] fn laz_roundtrip_bounded_seek(){
   let dir=tempfile::tempdir().unwrap();let p=dir.path().join("fixture.laz");
   let mut writer=las::Writer::from_path(&p,las::Header::default()).unwrap();
   for i in 0..2050{writer.write_point(las::Point{x:i as f64,y:11.,z:5.,..Default::default()}).unwrap();}
   writer.close().unwrap();drop(writer);
   let cloud=Cloud::open(&p,false).unwrap();assert_eq!(cloud.count(),2050);
   let a=cloud.chunk(0).unwrap();assert_eq!(a.len(),2048*24);
   let b=cloud.chunk(1).unwrap();assert_eq!(b.len(),2*24);
   let x=f64::from_le_bytes(b[..8].try_into().unwrap());assert!((x-2048.).abs()<0.01);
   assert_eq!(f64::from_le_bytes(b[24..32].try_into().unwrap()),2049.);
   assert_eq!(cloud.chunk(1).unwrap(),b);
   assert!(cloud.chunk(2).is_err());assert!(cloud.query([0.;6],0).is_err());
 }
 #[test]fn laz_multi_chunk_random_reads(){
  let d=tempfile::tempdir().unwrap();let p=d.path().join("multi.laz");let mut w=las::Writer::from_path(&p,las::Header::default()).unwrap();
  for i in 0..52050{w.write_point(las::Point{x:i as f64,y:11.,z:5.,..Default::default()}).unwrap();}w.close().unwrap();drop(w);
  let cloud=Cloud::open(&p,false).unwrap();
  for n in [25u32,24,0,1,25]{let b=cloud.chunk(n).unwrap();for(i,point)in b.chunks_exact(24).enumerate(){assert_eq!(f64::from_le_bytes(point[..8].try_into().unwrap()),(u64::from(n)*POINTS+i as u64)as f64);}}
 }

 #[test]fn variable_laz_chunks_match_sequential(){
  let d=tempfile::tempdir().unwrap();let p=d.path().join("fixture.laz");let dest=d.path().join("variable.laz");
  let points:Vec<_>=(0..4097).map(|i|las::Point{x:i as f64,y:11.,z:5.,..Default::default()}).collect();
  let mut w=las::Writer::from_path(&p,las::Header::default()).unwrap();for p in &points{w.write_point(p.clone()).unwrap()}w.close().unwrap();drop(w);
  let header=las::Header::new(fs::File::open(&p).unwrap()).unwrap();
  let vlr=laz::LazVlrBuilder::new(header.laz_vlr().unwrap().items().clone()).with_variable_chunk_size().build();
  let mut f=fs::File::open(&p).unwrap();let raw=las::raw::Header::read_from(&mut f).unwrap();let start=u64::from(raw.offset_to_point_data);
  // Keep the LAS header and replace the single writer-generated LASzip VLR.
  assert_eq!(raw.number_of_variable_length_records,1);f.seek(SeekFrom::Start(u64::from(raw.header_size))).unwrap();
  let mut v=las::raw::Vlr::read_from(&mut f,false).unwrap();let mut data=Vec::new();vlr.write_to(&mut data).unwrap();assert_eq!(v.data.len(),data.len());v.data=data;
  let mut f=fs::File::open(&p).unwrap();let mut prefix=vec![0;raw.header_size as usize];f.read_exact(&mut prefix).unwrap();
  let mut out=fs::File::create(&dest).unwrap();std::io::Write::write_all(&mut out,&prefix).unwrap();v.write_to(&mut out).unwrap();assert_eq!(out.stream_position().unwrap(),start);
  let mut c=laz::LasZipCompressor::new(out,vlr).unwrap();
  // Irregular chunk sizes deliberately defeat index % chunk_size.
  for (i,p) in points.into_iter().enumerate(){
   let raw=p.into_raw(header.transforms()).unwrap();let mut bytes=Vec::new();raw.write_to(&mut bytes,header.point_format()).unwrap();c.compress_one(&bytes).unwrap();
   if [716,2000,3002].contains(&i){c.finish_current_chunk().unwrap();}
  }c.done().unwrap();drop(c);
  let cloud=Cloud::open(&dest,false).unwrap();assert!(cloud.index.as_ref().unwrap().vlr.uses_variable_size_chunks());
  for n in [2u32,0,1,2]{let b=cloud.chunk(n).unwrap();for(i,p)in b.chunks_exact(24).enumerate(){assert_eq!(f64::from_le_bytes(p[..8].try_into().unwrap()),(u64::from(n)*POINTS+i as u64)as f64);}}
 }
 fn copc_fixture_path()->std::path::PathBuf{
  let path=Path::new(env!("CARGO_MANIFEST_DIR")).join("../../frontend/src/fixtures/point-cloud/ellipsoid.copc.laz");
  if path.exists(){path}else{Path::new(env!("CARGO_MANIFEST_DIR")).join("apps/frontend/src/fixtures/point-cloud/ellipsoid.copc.laz")}
 }
 #[test]fn malformed_copc_page_cycle_and_chunk_mismatch_refused(){
  let path=copc_fixture_path();let original=fs::read(&path).unwrap();
  let h=las::Header::new(fs::File::open(&path).unwrap()).unwrap();let info=h.all_vlrs().find(|v|v.user_id=="copc"&&v.record_id==1).unwrap();
  let offset=u64_at(&info.data,40)as usize;let length=u64_at(&info.data,48)as i32;
  let d=tempfile::tempdir().unwrap();let bad=d.path().join("bad.laz");
  let mut cyclic=original.clone();cyclic[offset+16..offset+24].copy_from_slice(&(offset as u64).to_le_bytes());cyclic[offset+24..offset+28].copy_from_slice(&length.to_le_bytes());cyclic[offset+28..offset+32].copy_from_slice(&(-1i32).to_le_bytes());
  fs::write(&bad,cyclic).unwrap();assert!(matches!(Cloud::open(&bad,true),Err("COPC_HIERARCHY_LIMIT")));
  let mut mismatch=original;let count=i32_at(&mismatch,offset+28);mismatch[offset+28..offset+32].copy_from_slice(&(count+1).to_le_bytes());fs::write(&bad,mismatch).unwrap();
  assert!(matches!(Cloud::open(&bad,true),Err("COPC_CHUNK_MISMATCH")));
 }
 #[test]fn actual_copc_fixture_matches_sequential_and_cancellation(){
  let path=copc_fixture_path();
  let cloud=Cloud::open(&path,true).unwrap();let idx=cloud.copc.as_ref().unwrap();assert_eq!(idx.nodes.len(),5);
  let first=cloud.chunk(0).unwrap();let p=[f64::from_bits(u64_at(&first,0)),f64::from_bits(u64_at(&first,8)),f64::from_bits(u64_at(&first,16))];
  let b=[p[0]-0.01,p[1]-0.01,p[2]-0.01,p[0]+0.01,p[1]+0.01,p[2]+0.01];
  let actual=cloud.query_lod(b,1,&AtomicBool::new(false)).unwrap();
  let mut expected=Vec::new();let mut reader=las::Reader::from_path(&path).unwrap();
  while let Some(q)=reader.read_point().unwrap(){let xyz=[q.x,q.y,q.z];if (0..3).all(|i|xyz[i]>=b[i]&&xyz[i]<=b[i+3]){let mut bytes=Vec::new();append(&mut bytes,xyz).unwrap();expected.push(bytes)}}
  let mut actual:Vec<_>=actual.chunks_exact(24).map(|q|q.to_vec()).collect();actual.sort();expected.sort();assert!(!actual.is_empty());assert_eq!(actual,expected);
  assert_eq!(cloud.query_lod(b,1,&AtomicBool::new(true)),Err("CANCELLED"));assert_eq!(cloud.query_lod([-1e8,-1e8,-1e8,1e8,1e8,1e8],1,&AtomicBool::new(false)),Err("POINT_DENSITY_LIMIT"));
 }
 #[test]fn invalid_chunk_table_count_refused_before_allocation(){
  let d=tempfile::tempdir().unwrap();let p=d.path().join("bad.laz");let mut w=las::Writer::from_path(&p,las::Header::default()).unwrap();
  w.write_point(las::Point{x:1.,y:2.,z:3.,..Default::default()}).unwrap();w.close().unwrap();drop(w);
  let mut f=fs::OpenOptions::new().read(true).write(true).open(&p).unwrap();let h=las::raw::Header::read_from(&mut f).unwrap();f.seek(SeekFrom::Start(u64::from(h.offset_to_point_data))).unwrap();let mut b=[0;8];f.read_exact(&mut b).unwrap();f.seek(SeekFrom::Start(u64::from_le_bytes(b)+4)).unwrap();std::io::Write::write_all(&mut f,&u32::MAX.to_le_bytes()).unwrap();drop(f);
  assert!(matches!(Cloud::open(&p,false),Err("LAZ_CHUNK_TABLE_LIMIT")));
 }

 #[test]
 #[ignore = "requires immutable local PDAL RGB UTM fixture from photogrammetry_windows_compression"]
 fn spec081_native_copc_scene_rgb_utm(){
  use copc_scene::Request;
  let path=std::env::var_os("OVG_SPEC081_COPC_FIXTURE").expect("set fixture path");
  let mut cloud=Cloud::open(Path::new(&path),true).expect("open private COPC snapshot");
  assert!(cloud.count()>100000);
  let meta=cloud.scene_metadata(32648).expect("qualified UTM RGB scene");
  assert!(meta.has_rgb);assert!(cloud.scene_metadata(32649).is_none());
  let [x,y]=meta.center;
  let session=uuid::Uuid::new_v4();let cancel=AtomicBool::new(false);
  let bounds=[x-0.0002,y-0.0002,-12000.,x+0.0002,y+0.0002,100000.];
  let read=|id,generation,bounds,assert_ellipsoid|Request::Read{session:id,generation,bounds,width:1024,height:768,assert_ellipsoid};
  let get_u32=|bytes:&[u8],i:usize|u32::from_le_bytes(bytes[i..i+4].try_into().unwrap());
  let get_u64=|bytes:&[u8],i:usize|u64::from_le_bytes(bytes[i..i+8].try_into().unwrap());
  assert!(cloud.scene_view(32648,read(session,1,bounds,false),&cancel).is_err());
  let first=cloud.scene_view(32648,read(session,1,bounds,true),&cancel).unwrap();
  assert_eq!(&first[..4],b"OVGC");
  let count=get_u32(&first,12);assert!(count>0&&count<=16384);
  assert_eq!(first.len(),56+count as usize*36);
  assert_eq!(get_u32(&first,8)&2,2);
  assert!(get_u64(&first,40)>0);assert!(get_u64(&first,48)<=8<<20);
  for row in first[56..].chunks_exact(36){
   let p:[f64;3]=std::array::from_fn(|k|f64::from_le_bytes(row[k*8..k*8+8].try_into().unwrap()));
   assert!((0..3).all(|k|p[k]>=bounds[k]&&p[k]<=bounds[k+3]));
  }
  let again=cloud.scene_view(32648,read(session,2,bounds,true),&cancel).unwrap();
  assert_eq!(first[56..],again[56..]);assert!(get_u32(&again,32)>0);
  assert!(cloud.scene_view(32648,read(session,1,bounds,true),&cancel).is_err());
  cancel.store(true,Ordering::Release);
  assert_eq!(cloud.scene_view(32648,read(session,3,bounds,true),&cancel),Err("CANCELLED"));
  cancel.store(false,Ordering::Release);
  let outside=[20.,10.,-12000.,20.01,10.01,100000.];
  let empty=cloud.scene_view(32648,read(session,4,outside,true),&cancel).unwrap();
  assert_eq!(empty.len(),56);assert_eq!(get_u32(&empty,12),0);
  assert!(cloud.scene_view(32648,Request::Release{session},&cancel).unwrap().is_empty());
  assert_eq!(cloud.scene_view(32648,read(session,5,bounds,true),&cancel),Err("STALE_COPC_VIEW"));
  let id=uuid::Uuid::new_v4();
  assert!(cloud.scene_view(32648,Request::Release{session:id},&cancel).is_ok());
  assert_eq!(cloud.scene_view(32648,read(id,1,bounds,true),&cancel),Err("STALE_COPC_VIEW"));
  println!("SPEC081 native private COPC snapshot: {count} projected RGB points, {} cache hits, bounded packet {} bytes",get_u32(&again,32),first.len());
 }

}