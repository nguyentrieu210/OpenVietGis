//! Local LAZ/COPC provider. Opens immutable private staging files per bounded read.
use std::{fs,io::{Read,Seek,SeekFrom,Cursor},path::Path};
type Result<T>=std::result::Result<T,&'static str>;
const MAX:u64=512*1024*1024;
const POINTS:u64=2048;
const MAX_CHUNK_POINTS:u64=1_000_000;
const MAX_CHUNK_BYTES:u64=32*1024*1024;
const MAX_CHUNKS:u32=1_000_000;
#[derive(Debug)]
struct Chunk{first:u64,count:u64,offset:u64,bytes:u64}
struct Indexed{header:las::Header,vlr:laz::LazVlr,chunks:Vec<Chunk>}
pub struct Cloud{file:tempfile::NamedTempFile,count:u64,copc:bool,index:Option<Indexed>}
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
  if copc{copc_rs::CopcReader::from_path(file.path()).map_err(|_|"INVALID_COPC")?;}
  Ok(Self{file,count,copc,index})
 }
 pub fn count(&self)->u64{self.count}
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
  if !self.copc{return Err("UNSUPPORTED_SPATIAL_QUERY")}
  if !(0..=16).contains(&level)||b.iter().any(|v|!v.is_finite())||(0..3).any(|i|b[i]>b[i+3]){return Err("INVALID_QUERY")}
  use copc_rs::{Bounds,BoundsSelection,CopcReader,LodSelection,Vector};
  let mut r=CopcReader::from_path(self.file.path()).map_err(|_|"INVALID_COPC")?;
  let bounds=Bounds{min:Vector{x:b[0],y:b[1],z:b[2]},max:Vector{x:b[3],y:b[4],z:b[5]}};
  let points=r.points(LodSelection::Level(level),BoundsSelection::Within(bounds)).map_err(|_|"INVALID_COPC")?;
  let mut out=Vec::new();
  for p in points.take(POINTS as usize+1){
    if out.len()>=POINTS as usize*24{return Err("POINT_DENSITY_LIMIT")}
    append(&mut out,[p.x,p.y,p.z])?;
  }
  Ok(out)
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
 #[test]fn invalid_chunk_table_count_refused_before_allocation(){
  let d=tempfile::tempdir().unwrap();let p=d.path().join("bad.laz");let mut w=las::Writer::from_path(&p,las::Header::default()).unwrap();
  w.write_point(las::Point{x:1.,y:2.,z:3.,..Default::default()}).unwrap();w.close().unwrap();drop(w);
  let mut f=fs::OpenOptions::new().read(true).write(true).open(&p).unwrap();let h=las::raw::Header::read_from(&mut f).unwrap();f.seek(SeekFrom::Start(u64::from(h.offset_to_point_data))).unwrap();let mut b=[0;8];f.read_exact(&mut b).unwrap();f.seek(SeekFrom::Start(u64::from_le_bytes(b)+4)).unwrap();std::io::Write::write_all(&mut f,&u32::MAX.to_le_bytes()).unwrap();drop(f);
  assert!(matches!(Cloud::open(&p,false),Err("LAZ_CHUNK_TABLE_LIMIT")));
 }

}
