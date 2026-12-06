//! Opt-in local Windows CPU preview; not a production capability.
//! Both the complete provider manifest and its path are pinned at build time.
use ovg_processing::photogrammetry::local_worker::ApprovedPack;
use sha2::{Digest,Sha256};
use std::{collections::BTreeSet,fs,io::Read,path::{Path,PathBuf,Component},os::windows::fs::MetadataExt};
const ROOT:Option<&str>=option_env!("OVG_PREVIEW_PACK_ROOT");
const MANIFEST:Option<&str>=option_env!("OVG_PREVIEW_PACK_MANIFEST");
const MANIFEST_SHA:Option<&str>=option_env!("OVG_PREVIEW_PACK_MANIFEST_SHA256");
const EXE_SHA:&str="cca7acf7618703b5766e456f1b27940bd4a63ee904960bba78c8ea92a35121dd";
const PACK_ERROR:&str="PHOTO_PROVIDER_HASH_MISMATCH";
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry { path:String, bytes:u64, sha256:String }
fn plain(path:&Path,dir:bool)->Result<std::fs::Metadata,&'static str>{
 let m=fs::symlink_metadata(path).map_err(|_|PACK_ERROR)?;
 if m.file_attributes()&0x400!=0 || if dir{!m.is_dir()}else{!m.is_file()}{return Err(PACK_ERROR)}
 Ok(m)
}
fn sha(path:&Path,size:u64)->Result<String,&'static str>{
 let mut f=fs::File::open(path).map_err(|_|PACK_ERROR)?;
 let mut hasher=Sha256::new();let mut read=0u64;let mut buf=[0u8;65536];
 loop{let n=f.read(&mut buf).map_err(|_|PACK_ERROR)?;if n==0{break}
  read=read.checked_add(n as u64).ok_or(PACK_ERROR)?;if read>size{return Err(PACK_ERROR)}hasher.update(&buf[..n]);
 }
 if read!=size{return Err(PACK_ERROR)}Ok(format!("{:x}",hasher.finalize()))
}
pub(super) fn configured()->bool{
 ROOT.is_some_and(|p|Path::new(p).join("bin/colmap.exe").is_file())&&MANIFEST.is_some_and(|p|Path::new(p).is_file())&&MANIFEST_SHA.is_some_and(|v|v.len()==64)
}
pub(super) fn verify_pack()->Result<ApprovedPack,&'static str>{
 if !configured(){return Err("PHOTO_PROVIDER_NOT_CONFIGURED")}
 let root=PathBuf::from(ROOT.ok_or(PACK_ERROR)?);let manifest=Path::new(MANIFEST.ok_or(PACK_ERROR)?);
 if !root.is_absolute()||!manifest.is_absolute(){return Err(PACK_ERROR)}
 plain(&root,true)?;let root=root.canonicalize().map_err(|_|PACK_ERROR)?;
 let mm=plain(manifest,false)?;if mm.len()>512*1024{return Err(PACK_ERROR)}
 let bytes=fs::read(manifest).map_err(|_|PACK_ERROR)?;
 if format!("{:x}",Sha256::digest(&bytes))!=MANIFEST_SHA.ok_or(PACK_ERROR)?{return Err(PACK_ERROR)}
 let entries:Vec<Entry>=serde_json::from_slice(&bytes).map_err(|_|PACK_ERROR)?;
 if entries.is_empty()||entries.len()>2000{return Err(PACK_ERROR)}
 let mut expected=BTreeSet::new();let mut total=0u64;
 for e in entries{
  let relative=Path::new(&e.path);
  if !relative.components().all(|c|matches!(c,Component::Normal(_)))||e.bytes>256<<20||!expected.insert(relative.to_path_buf()){return Err(PACK_ERROR)}
  total=total.checked_add(e.bytes).ok_or(PACK_ERROR)?;if total>512<<20{return Err(PACK_ERROR)}
  let p=root.join(relative);let m=plain(&p,false)?;
  if !p.canonicalize().map_err(|_|PACK_ERROR)?.starts_with(&root)||m.len()!=e.bytes||sha(&p,e.bytes)?!=e.sha256{return Err(PACK_ERROR)}
 }
 let mut dirs=vec![root.clone()];let mut count=0usize;
 while let Some(d)=dirs.pop(){for i in fs::read_dir(d).map_err(|_|PACK_ERROR)?{
  let p=i.map_err(|_|PACK_ERROR)?.path();let m=fs::symlink_metadata(&p).map_err(|_|PACK_ERROR)?;
  count+=1;if count>3000||m.file_attributes()&0x400!=0{return Err(PACK_ERROR)}
  if m.is_dir(){dirs.push(p)}else if !m.is_file()||!expected.remove(p.strip_prefix(&root).map_err(|_|PACK_ERROR)?){return Err(PACK_ERROR)}
 }}
 if !expected.is_empty(){return Err(PACK_ERROR)}
 let binary=root.join("bin/colmap.exe");let m=plain(&binary,false)?;
 if sha(&binary,m.len())?!=EXE_SHA{return Err(PACK_ERROR)}
 Ok(ApprovedPack{binary,sha256:EXE_SHA.to_owned()})
}
