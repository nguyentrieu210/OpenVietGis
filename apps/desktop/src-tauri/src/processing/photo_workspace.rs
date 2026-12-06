//! Local photo preflight via the existing trusted desktop IPC and native file picker.
//! No raw paths or GPS coordinates returned to frontend. Engine activation is provider-gated.
#[cfg(all(windows,feature="photo-windows-cpu-preview"))]
#[path="windows_cpu_preview.rs"]
mod windows_cpu_preview;
use crate::{host::Host,Reply};
use ovg_processing::photogrammetry::{images,exif};
use serde::Serialize;
use std::{collections::BTreeSet,fs::{self,File},io::Read,path::PathBuf};
use tauri::{Manager,State,WebviewWindow};
use tauri_plugin_dialog::DialogExt;
use uuid::Uuid;
#[path="photo_products.rs"] pub mod photo_products;

#[derive(Debug,Serialize,serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Inventory{
 pub count:u32,pub bytes:u64,pub pixels:u64,pub gps_count:u32,pub metadata_errors:u32,
 pub non_default_orientation:u32,pub min_width:u32,pub max_width:u32,pub min_height:u32,pub max_height:u32,
}
fn inspect(paths:&[PathBuf])->Result<Inventory,&'static str>{
 inspect_controlled(paths,||false,|_|{})
}
fn inspect_controlled(paths:&[PathBuf],mut cancelled:impl FnMut()->bool,mut progress:impl FnMut(u32))->Result<Inventory,&'static str>{
 if paths.len()<2||paths.len()>4096{return Err("PHOTO_COUNT_LIMIT");}
 let mut out=Inventory{count:0,bytes:0,pixels:0,gps_count:0,metadata_errors:0,non_default_orientation:0,
 min_width:u32::MAX,max_width:0,min_height:u32::MAX,max_height:0};
 let limits=images::Limits{max_header_bytes:1024*1024,max_side:32768,max_pixels:80_000_000};
 let mut seen=BTreeSet::new();
 for p in paths{
 if cancelled(){return Err("CANCELLED");}
 let m=fs::symlink_metadata(p).map_err(|_|"INVALID_PHOTO")?;
 if !m.is_file()||m.file_type().is_symlink()||m.len()==0||m.len()>256*1024*1024{return Err("INVALID_PHOTO");}
 let p=p.canonicalize().map_err(|_|"INVALID_PHOTO")?;
 if !seen.insert(p.clone()){return Err("DUPLICATE_PHOTO");}
 out.bytes=out.bytes.checked_add(m.len()).ok_or("RESOURCE_LIMIT")?;
 if out.bytes>1u64<<40{return Err("RESOURCE_LIMIT");}
 let mut data=Vec::new();File::open(&p).map_err(|_|"INVALID_PHOTO")?
 .take(limits.max_header_bytes as u64).read_to_end(&mut data).map_err(|_|"INVALID_PHOTO")?;
 let d=images::jpeg_dimensions(&data,limits).map_err(|_|"INVALID_PHOTO_HEADER")?;
 out.pixels=out.pixels.checked_add(u64::from(d.width)*u64::from(d.height)).ok_or("RESOURCE_LIMIT")?;
 out.count+=1;out.min_width=out.min_width.min(d.width);out.max_width=out.max_width.max(d.width);
 out.min_height=out.min_height.min(d.height);out.max_height=out.max_height.max(d.height);
 match exif::jpeg(&data,limits.max_header_bytes){
 Ok(Some(m))=>{if m.gps.is_some(){out.gps_count+=1;}if m.orientation.is_some_and(|v|v!=1){out.non_default_orientation+=1;}}
 Ok(None)=>{},Err(_)=>out.metadata_errors+=1,
 }
 progress(out.count);
 }
 if cancelled(){return Err("CANCELLED");}
 Ok(out)
}
#[tauri::command]
pub async fn desktop_photo_inspect(window:WebviewWindow,host:State<'_,Host>,handle:Uuid)->Reply<Option<Inventory>>{
 let app=window.app_handle().clone();
 crate::run(window,host.inner().clone(),move|h|{
 h.generation(handle)?;
 let Some(files)=app.dialog().file().add_filter("JPEG flight images",&["jpg","jpeg","JPG","JPEG"]).blocking_pick_files() else{return Ok(None);};
 if files.len()>4096{return Err("PHOTO_COUNT_LIMIT");}
 let paths=files.into_iter().map(|f|f.into_path().map_err(|_|"INVALID_PHOTO")).collect::<Result<Vec<_>,_>>()?;
 let inventory=inspect(&paths)?;h.generation(handle)?;Ok(Some(inventory))
 }).await
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]
 fn alignment_receipts_reopen_with_and_without_per_point_errors(){
  let legacy=serde_json::json!({"job_id":Uuid::new_v4(),"sparse_id":Uuid::new_v4(),
   "model_sha256":"0".repeat(64),"epsg":32648,"vertical_datum":"survey","control_count":3,
   "check_count":509,"xy_rmse":0.03,"z_rmse":0.04,"max_3d":0.05,"rejected_controls":[]});
  let mut receipt:AlignmentReceipt=serde_json::from_value(legacy.clone()).unwrap();
  assert_eq!(serde_json::to_value(&receipt).unwrap(),legacy);
  receipt.checkpoint_residuals=Some((0..509).map(|i|ovg_processing::photogrammetry::control_network::CheckpointResidual{
   id:format!("{i:0128}"),delta_m:[0.03,0.,-0.04],distance_m:0.05
  }).collect());
  let dir=tempfile::tempdir().unwrap();
  let file=dir.path().join("receipt.json");
  let encoded=serde_json::to_vec(&receipt).unwrap();
  assert!(encoded.len()>65536);
  write_new(&file,&encoded).unwrap();
  let reopened:AlignmentReceipt=read_json(&file,ALIGNMENT_RECEIPT_LIMIT).unwrap();
  assert_eq!(serde_json::to_value(reopened).unwrap(),serde_json::to_value(receipt).unwrap());
 }
 #[test]fn inventory_and_duplicate(){
 let t=tempfile::tempdir().unwrap();let a=t.path().join("a.jpg");let b=t.path().join("b.jpg");
 let bytes=[0xffu8,0xd8,0xff,0xc0,0,11,8,0,7,0,9,1,1,0x11,0,0xff,0xda];
 fs::write(&a,bytes).unwrap();fs::write(&b,bytes).unwrap();
 let x=inspect(&[a.clone(),b]).unwrap();assert_eq!(x.count,2);assert_eq!(x.pixels,126);
 assert!(matches!(inspect(&[a.clone(),a]),Err("DUPLICATE_PHOTO")));
 }
}

use std::sync::{Arc,Mutex,OnceLock,atomic::{AtomicBool,AtomicU64,Ordering}};
use ovg_processing::photogrammetry::ingest;
const MAX_DATASET:u64=8*1024*1024*1024;
#[derive(Debug,Clone,serde::Deserialize,Serialize)]
#[serde(deny_unknown_fields)]
pub struct Dataset{pub count:u32,pub bytes:u64,pub manifest_sha256:String}
// Additive response fields only; the immutable dataset.json contract is unchanged.
#[derive(Serialize)]
pub struct DatasetView{
 #[serde(flatten)]pub dataset:Dataset,
 pub referenced:bool,
 #[serde(skip_serializing_if="Option::is_none")]pub inventory:Option<Inventory>,
}
#[derive(Serialize,serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct InventoryReceipt{manifest_sha256:String,inventory:Inventory}
#[derive(Serialize)]pub struct Progress{pub phase:u64,pub completed:u64,pub copied:u64,pub total_files:u64,pub total_bytes:u64}
#[derive(Serialize)]
pub struct PhotoReadiness{
 pub available_memory_bytes:u64,pub free_disk_bytes:u64,
 pub required_memory_bytes:u64,pub required_disk_bytes:Option<u64>,
 pub can_align:bool,pub reason:Option<&'static str>,
 pub quality:&'static str,pub max_image_side:u32,pub keypoints:u32,pub threads:u16,pub gps_neighbors:usize,
}
struct Active{handle:Uuid,id:Uuid,kind:JobKind,cancel:AtomicBool,completed:AtomicU64,copied:AtomicU64,total_files:AtomicU64,total_bytes:AtomicU64,phase:AtomicU64}
static ACTIVE:OnceLock<Mutex<Option<Arc<Active>>>>=OnceLock::new();
fn active()->&'static Mutex<Option<Arc<Active>>>{ACTIVE.get_or_init(||Mutex::new(None))}
#[derive(Clone,Copy,PartialEq,Eq)]enum JobKind{Import,Render,Sparse,Alignment,Dense,Product,Report,Quick}
#[path="photo_report.rs"]pub(crate) mod photo_report;
struct Guard(Arc<Active>);
impl Drop for Guard{fn drop(&mut self){if let Ok(mut s)=active().lock(){if s.as_ref().is_some_and(|v|Arc::ptr_eq(v,&self.0)){*s=None;}}}}
fn acquire(handle:Uuid,id:Uuid,kind:JobKind)->Result<Guard,&'static str>{
 let mut s=active().lock().map_err(|_|"SESSION_FAILED")?;
 if s.is_some(){return Err("PHOTO_JOB_BUSY");}
 let job=Arc::new(Active{handle,id,kind,cancel:AtomicBool::new(false),completed:AtomicU64::new(0),copied:AtomicU64::new(0),total_files:AtomicU64::new(0),total_bytes:AtomicU64::new(0),phase:AtomicU64::new(0)});
 *s=Some(job.clone());drop(s);let guard=Guard(job);
 // A camera optimization holds its own slot and checks ours while holding it, so take ours first, then check.
 if georef::running(){return Err("PHOTO_JOB_BUSY");}
 Ok(guard)
}
fn read_dataset(project:&std::path::Path)->Result<Option<Dataset>,&'static str>{
 let dir=project.join("photogrammetry-input");
 match fs::symlink_metadata(&dir){Err(e)if e.kind()==std::io::ErrorKind::NotFound=>return Ok(None),
 Ok(m)if m.file_type().is_dir()=>{},_=>return Err("INVALID_PHOTO_DATASET")}
 let p=dir.join("dataset.json");let m=fs::symlink_metadata(&p).map_err(|_|"INVALID_PHOTO_DATASET")?;
 if !m.file_type().is_file()||m.len()>4096{return Err("INVALID_PHOTO_DATASET");}
 let mut b=Vec::new();File::open(p).map_err(|_|"INVALID_PHOTO_DATASET")?.take(4097).read_to_end(&mut b).map_err(|_|"INVALID_PHOTO_DATASET")?;
 let d:Dataset=serde_json::from_slice(&b).map_err(|_|"INVALID_PHOTO_DATASET")?;
 if d.count<2||d.count>4096||d.bytes==0||d.bytes>MAX_DATASET||d.manifest_sha256.len()!=64||
 !d.manifest_sha256.bytes().all(|b|b.is_ascii_hexdigit()&&!b.is_ascii_uppercase()){return Err("INVALID_PHOTO_DATASET");}
 Ok(Some(d))
}
fn dataset_view(project:&std::path::Path)->Result<Option<DatasetView>,&'static str>{
 let Some(dataset)=read_dataset(project)? else{return Ok(None)};
 // Old projects have no optional inventory; malformed or stale metadata never blocks opening.
 let inventory=read_json::<InventoryReceipt>(&project.join("photogrammetry-input").join("inventory.json"),4096).ok()
   .filter(|r|r.manifest_sha256==dataset.manifest_sha256&&r.inventory.count==dataset.count&&r.inventory.bytes==dataset.bytes)
   .map(|r|r.inventory);
 let referenced=fs::symlink_metadata(project.join("photogrammetry-input/source-paths.json")).is_ok();
 Ok(Some(DatasetView{dataset,referenced,inventory}))
}
#[tauri::command]
pub async fn desktop_photo_dataset(window:WebviewWindow,host:State<'_,Host>,handle:Uuid)->Reply<Option<DatasetView>>{
 crate::run(window,host.inner().clone(),move|h|dataset_view(&h.photo_project_dir(handle)?)).await
}
/// Memory left to Windows and the app while COLMAP runs.
#[cfg(all(windows,feature="photo-windows-cpu-preview"))]
const WINDOWS_HOST_RESERVE:u64=768<<20;
#[cfg(all(windows,feature="photo-windows-cpu-preview"))]
fn windows_quality(quality:Option<&str>)->Result<ovg_processing::photogrammetry::colmap::QualityProfile,&'static str>{
 ovg_processing::photogrammetry::colmap::quality_profile(quality.unwrap_or("quick")).ok_or("PHOTO_INVALID_QUALITY")
}
#[cfg(all(windows,feature="photo-windows-cpu-preview"))]
fn windows_resource_status(project:&std::path::Path,dataset:Option<&Dataset>,profile:&ovg_processing::photogrammetry::colmap::QualityProfile)->Result<PhotoReadiness,&'static str>{
 use ovg_processing::photogrammetry::windows_sandbox::{available_disk,available_memory,DISK_RESERVE};
 let free_disk_bytes=available_disk(project).map_err(|_|"PHOTO_TELEMETRY_FAILED")?;
 let available_memory_bytes=available_memory().map_err(|_|"PHOTO_TELEMETRY_FAILED")?;
 let required_disk_bytes=dataset.map(|_|profile.scratch_extra.saturating_add(DISK_RESERVE));
 // Conservative CPU concurrency: preserve OS headroom on low-memory hosts.
 let cpus=std::thread::available_parallelism().map(|n|n.get()).unwrap_or(1);
 let threads=cpus.saturating_sub(1).max(1).min(if available_memory_bytes>=6<<30{4}else if available_memory_bytes>=3<<30{3}else if available_memory_bytes>=1536<<20{2}else{1}) as u16;
 let reason=if !windows_cpu_preview::configured(){Some("PHOTO_PROVIDER_NOT_CONFIGURED")}
 else if dataset.is_none(){Some("PHOTO_DATASET_REQUIRED")}
 else if dataset.is_some_and(|d|d.count>250){Some("PHOTO_WINDOWS_PREVIEW_LIMIT")}
 else if dataset.is_some_and(|d|{
  let input=project.join("photogrammetry-input");
  match ingest::reference_paths(&input,d.count,d.bytes,&d.manifest_sha256) {
   Ok(Some(_))=>false,
   Ok(None)=>!input.join("images").is_dir(),
   Err(_)=>true,
  }
 }){Some("PHOTO_SOURCE_UNAVAILABLE")}
 else if required_disk_bytes.is_some_and(|n|free_disk_bytes<n){Some("PHOTO_INSUFFICIENT_DISK")}
 else if available_memory_bytes<profile.min_ram.saturating_add(WINDOWS_HOST_RESERVE){Some("PHOTO_INSUFFICIENT_MEMORY")}
 else{None};
 Ok(PhotoReadiness{available_memory_bytes,free_disk_bytes,required_memory_bytes:profile.min_ram.saturating_add(WINDOWS_HOST_RESERVE),required_disk_bytes,can_align:reason.is_none(),reason,quality:profile.id,max_image_side:profile.max_image_side,keypoints:profile.keypoints,threads,gps_neighbors:profile.gps_neighbors})
}
#[tauri::command]
pub async fn desktop_photo_readiness(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,quality:Option<String>)->Reply<Option<PhotoReadiness>>{
 crate::run(window,host.inner().clone(),move|h|{
  let project=h.photo_project_dir(handle)?;
  #[cfg(all(windows,feature="photo-windows-cpu-preview"))]{
   let dataset=read_dataset(&project)?;
   let profile=windows_quality(quality.as_deref())?;
   Ok(Some(windows_resource_status(&project,dataset.as_ref(),&profile)?))
  }
  #[cfg(not(all(windows,feature="photo-windows-cpu-preview")))]{
   let _=(project,quality);Ok(None)
  }
 }).await
}
#[tauri::command]
pub fn desktop_photo_status(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,id:Uuid)->Reply<Option<Progress>>{
 crate::trusted(&window)?;host.generation(handle).map_err(str::to_owned)?;
 let s=active().lock().map_err(|_|"SESSION_FAILED".to_owned())?;
 Ok(s.as_ref().filter(|v|v.handle==handle&&v.id==id&&v.kind==JobKind::Import).map(|v|Progress{phase:v.phase.load(Ordering::Acquire),completed:v.completed.load(Ordering::Acquire),copied:v.copied.load(Ordering::Acquire),total_files:v.total_files.load(Ordering::Acquire),total_bytes:v.total_bytes.load(Ordering::Acquire)}))
}
#[tauri::command]
pub fn desktop_photo_cancel(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,id:Uuid)->Reply<()>{
 crate::trusted(&window)?;host.generation(handle).map_err(str::to_owned)?;
 let s=active().lock().map_err(|_|"SESSION_FAILED".to_owned())?;
 if let Some(v)=s.as_ref().filter(|v|v.handle==handle&&v.id==id){v.cancel.store(true,Ordering::Release);}
 Ok(())
}
#[tauri::command]
pub async fn desktop_photo_stage(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,id:Uuid)->Reply<Option<DatasetView>>{
 let app=window.app_handle().clone();
 crate::run(window,host.inner().clone(),move|h|{
 let project=h.photo_project_dir(handle)?;
 let guard=acquire(handle,id,JobKind::Import)?;let job=&guard.0;
 if id.is_nil(){return Err("INVALID_PHOTO_JOB");}
 if read_dataset(&project)?.is_some(){return Err("PHOTO_DATASET_EXISTS");}
 let Some(files)=app.dialog().file().add_filter("JPEG flight images",&["jpg","jpeg","JPG","JPEG"]).blocking_pick_files() else{return Ok(None);};
 if files.len()>4096{return Err("PHOTO_COUNT_LIMIT");}
 let paths=files.into_iter().map(|f|f.into_path().map_err(|_|"INVALID_PHOTO")).collect::<Result<Vec<_>,_>>()?;
 let cancelled=||job.cancel.load(Ordering::Acquire)||h.generation(handle).is_err();
 job.total_files.store(paths.len() as u64,Ordering::Release);
 let inventory=inspect_controlled(&paths,cancelled,|n|{job.completed.store(u64::from(n),Ordering::Release);})?;
 if inventory.bytes>MAX_DATASET{return Err("PHOTO_DATASET_LIMIT");}
 #[cfg(all(windows,feature="photo-windows-cpu-preview"))]
 if inventory.count>250{return Err("PHOTO_WINDOWS_PREVIEW_LIMIT");}
 let temp=tempfile::Builder::new().prefix(".photo-stage-").tempdir_in(&project).map_err(|_|"STORAGE_UNAVAILABLE")?;
 // The no-copy view hard-links each photo into the project at alignment; photos on another
 // drive or a non-NTFS volume are copied instead, as on every other build.
 let referenced=cfg!(all(windows,feature="photo-windows-cpu-preview"))&&paths.iter().enumerate().all(|(i,p)|{
  let probe=temp.path().join(format!(".link-probe-{i}"));let ok=fs::hard_link(p,&probe).is_ok();let _=fs::remove_file(&probe);ok});
 #[cfg(windows)]{
  use ovg_processing::photogrammetry::windows_sandbox::{available_disk,DISK_RESERVE};
  let needed=if referenced{16<<20}else{inventory.bytes.saturating_add(DISK_RESERVE)};
  if available_disk(&project).map_err(|_|"PHOTO_TELEMETRY_FAILED")?<needed{return Err("PHOTO_INSUFFICIENT_DISK");}
 }
 job.completed.store(0,Ordering::Release);
 job.total_files.store(u64::from(inventory.count),Ordering::Release);
 job.total_bytes.store(inventory.bytes,Ordering::Release);
 job.phase.store(1,Ordering::Release);
 let stage=temp.path().join("input");
 let p=ingest::Policy{max_files:4096,max_file_bytes:256*1024*1024,max_total_bytes:MAX_DATASET,
 header:images::Limits{max_header_bytes:1024*1024,max_side:32768,max_pixels:80_000_000}};
 let report=|n:usize,b:u64|{job.completed.store(n as u64,Ordering::Release);job.copied.store(b,Ordering::Release);};
 let (entries,reference_hash)=if referenced {
  let (entries,hash)=ingest::reference_jpeg_controlled(&stage,&paths,p,cancelled,report)
   .map_err(|e|if matches!(e,ingest::Error::Cancelled){"CANCELLED"}else{"PHOTO_STAGE_FAILED"})?;
  (entries,Some(hash))
 }else{
  let entries=ingest::stage_jpeg_controlled(&stage,&paths,p,cancelled,report)
   .map_err(|e|if matches!(e,ingest::Error::Cancelled){"CANCELLED"}else{"PHOTO_STAGE_FAILED"})?;
  (entries,None)
 };
 let bytes=entries.iter().try_fold(0u64,|n,e|n.checked_add(e.bytes)).ok_or("RESOURCE_LIMIT")?;
 if bytes!=inventory.bytes||entries.len()!=inventory.count as usize{return Err("PHOTO_VERIFY_FAILED");}
 job.phase.store(2,Ordering::Release);
 let hash=if let Some(hash)=reference_hash {
  if ingest::reference_paths(&stage,entries.len() as u32,bytes,&hash).map_err(|_|"PHOTO_VERIFY_FAILED")?.is_none(){return Err("PHOTO_VERIFY_FAILED")}
  hash
 }else{
  ingest::verify_staged(&stage,entries.len() as u32,MAX_DATASET,cancelled).map_err(|_|if cancelled(){"CANCELLED"}else{"PHOTO_VERIFY_FAILED"})?
 };
 let d=Dataset{count:entries.len() as u32,bytes,manifest_sha256:hash};
 write_new(&stage.join("dataset.json"),&serde_json::to_vec(&d).map_err(|_|"INVALID_PHOTO_DATASET")?)?;
 let receipt=InventoryReceipt{manifest_sha256:d.manifest_sha256.clone(),inventory};
 write_new(&stage.join("inventory.json"),&serde_json::to_vec(&receipt).map_err(|_|"INVALID_PHOTO_DATASET")?)?;
 if cancelled(){return Err("CANCELLED");}
 // One dataset per project in this candidate. Never replace an existing dataset.
 let dest=project.join("photogrammetry-input");if fs::symlink_metadata(&dest).is_ok(){return Err("PHOTO_DATASET_EXISTS");}
 fs::rename(&stage,&dest).map_err(|_|"STORAGE_UNAVAILABLE")?;
 Ok(Some(DatasetView{dataset:d,referenced,inventory:Some(receipt.inventory)}))
 }).await
}

use ovg_processing::photogrammetry::prepared_render;
// Retention limits are distinct from the per-job resource envelope. Keep
// prior products immutable; count only committed UUID directories, not staging.
const MAX_PREVIEW_RESULTS:usize=256;
const MAX_PREVIEW_DIRECTORY_ENTRIES:usize=4096;
fn preview_directories(runs:&std::path::Path)->Result<Vec<(Uuid,PathBuf)>,&'static str>{
 match fs::symlink_metadata(runs){
  Err(e)if e.kind()==std::io::ErrorKind::NotFound=>return Ok(vec![]),
  Ok(m)if m.file_type().is_dir()=>{},
  _=>return Err("INVALID_PREVIEW_ROOT"),
 }
 let mut out=Vec::new();
 for (index,entry) in fs::read_dir(runs).map_err(|_|"STORAGE_UNAVAILABLE")?.enumerate(){
  if index>=MAX_PREVIEW_DIRECTORY_ENTRIES{return Err("PREVIEW_CATALOG_LIMIT")}
  let e=entry.map_err(|_|"STORAGE_UNAVAILABLE")?;
  let name=e.file_name();
  let Some(id)=name.to_str().and_then(|n|Uuid::parse_str(n).ok())else{continue};
  if name.to_str()!=Some(id.to_string().as_str())||!e.file_type().map_err(|_|"STORAGE_UNAVAILABLE")?.is_dir(){return Err("INVALID_PREVIEW_ROOT")}
  // Only published results occupy retention slots; orphan staging never does.
  let receipt=e.path().join("preview.json");
  let published=match fs::symlink_metadata(&receipt){
   Ok(m)if m.file_type().is_file()&&m.len()>0&&m.len()<=4096=>m.modified().ok(),
   _=>return Err("INVALID_PREVIEW"),
  };
  out.push((published,id,e.path()));
  if out.len()>MAX_PREVIEW_RESULTS{return Err("PREVIEW_CATALOG_LIMIT")}
 }
 // Publication order (receipts are written once), ties by id: stable for pagination.
 out.sort_by_key(|(t,id,_)|(*t,*id));
 Ok(out.into_iter().map(|(_,id,p)|(id,p)).collect())
}
fn ensure_preview_capacity(runs:&std::path::Path)->Result<(),&'static str>{
 if preview_directories(runs)?.len()>=MAX_PREVIEW_RESULTS{return Err("PREVIEW_LIMIT")}
 Ok(())
}
#[cfg(test)]
mod preview_capacity_tests{
 use super::*;
 #[test]fn more_than_four_previews_are_admitted_and_stages_not_counted(){
  let root=tempfile::tempdir().unwrap();
  for _ in 0..8{
   let id=Uuid::new_v4();
   let d=root.path().join(id.to_string());
   fs::create_dir(&d).unwrap();
   fs::write(d.join("preview.json"),serde_json::to_vec(&serde_json::json!({"job_id":id})).unwrap()).unwrap();
  }
  for n in 0..40{fs::create_dir(root.path().join(format!(".quick-ortho-{n}"))).unwrap();}
  assert_eq!(preview_directories(root.path()).unwrap().len(),8);
  assert!(ensure_preview_capacity(root.path()).is_ok());
 }
}
#[derive(Serialize)]pub struct RenderProgress{pub completed_tiles:u64,pub total_tiles:u64,pub cancelling:bool}
#[derive(Serialize)]pub struct RenderReceipt{pub job_id:Uuid,pub result:prepared_render::Receipt}
#[tauri::command]
pub fn desktop_photo_render_status(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,id:Uuid)->Reply<Option<RenderProgress>>{
 crate::trusted(&window)?;host.generation(handle).map_err(str::to_owned)?;
 let s=active().lock().map_err(|_|"SESSION_FAILED".to_owned())?;
 Ok(s.as_ref().filter(|v|v.handle==handle&&v.id==id&&v.kind==JobKind::Render).map(|v|RenderProgress{
 completed_tiles:v.completed.load(Ordering::Acquire),total_tiles:v.total_files.load(Ordering::Acquire),cancelling:v.cancel.load(Ordering::Acquire)}))
}
/// Only explicit native-picker input; no arbitrary path passed through IPC.
#[tauri::command]
pub async fn desktop_photo_render_prepared(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,id:Uuid)->Reply<Option<RenderReceipt>>{
 let app=window.app_handle().clone();
 crate::run(window,host.inner().clone(),move|h|{
 let project=h.photo_project_dir(handle)?;
 let guard=acquire(handle,id,JobKind::Render)?;let job=&guard.0;
 let Some(selected)=app.dialog().file().blocking_pick_folder()else{return Ok(None);};
 let selected=selected.into_path().map_err(|_|"INVALID_PREPARED_PACKAGE")?;
 let runs=project.join("photogrammetry-preview");
 fs::create_dir_all(&runs).map_err(|_|"STORAGE_UNAVAILABLE")?;
 if !fs::symlink_metadata(&runs).map_err(|_|"STORAGE_UNAVAILABLE")?.file_type().is_dir(){return Err("INVALID_PREVIEW_ROOT");}
 ensure_preview_capacity(&runs)?;
 #[cfg(windows)]
 if ovg_processing::photogrammetry::windows_sandbox::available_disk(&project).map_err(|_|"PHOTO_TELEMETRY_FAILED")?<5<<30{return Err("PHOTO_INSUFFICIENT_DISK")}
 let final_dir=runs.join(id.to_string());
 if final_dir.exists(){return Err("PHOTO_JOB_EXISTS");}
 let temp=tempfile::Builder::new().prefix(".preview-").tempdir_in(&runs).map_err(|_|"STORAGE_UNAVAILABLE")?;
 let cancelled=||job.cancel.load(Ordering::Acquire)||h.generation(handle).is_err();
 let q=prepared_render::render(&selected,&temp.path().join("snapshot"),&temp.path().join("result"),cancelled,
 |n,total|{job.total_files.store(total as u64,Ordering::Release);job.completed.store(n as u64,Ordering::Release);})
 .map_err(|e|if matches!(e,prepared_render::Error::Cancelled){"CANCELLED"}else{"PREPARED_RENDER_FAILED"})?;
 if cancelled(){return Err("CANCELLED");}
 let receipt=RenderReceipt{job_id:id,result:q};
 let result=temp.path().join("result");
 use std::io::Write;
 let mut f=File::options().write(true).create_new(true).open(result.join("preview.json")).map_err(|_|"STORAGE_UNAVAILABLE")?;
 f.write_all(&serde_json::to_vec(&receipt).map_err(|_|"STORAGE_UNAVAILABLE")?).map_err(|_|"STORAGE_UNAVAILABLE")?;
 f.sync_all().map_err(|_|"STORAGE_UNAVAILABLE")?;drop(f);
 if cancelled(){return Err("CANCELLED");}
 if final_dir.exists(){return Err("PHOTO_JOB_EXISTS");}
 fs::rename(result,final_dir).map_err(|_|"STORAGE_UNAVAILABLE")?;
 Ok(Some(receipt))
 }).await
}
#[cfg(all(windows,feature="photo-windows-cpu-preview"))]
#[derive(Serialize)]
pub struct QuickRenderReceipt{
 pub job_id:Uuid,pub result:prepared_render::Receipt,pub quick:ovg_processing::photogrammetry::quick_ortho::Receipt,
}
#[cfg(not(all(windows,feature="photo-windows-cpu-preview")))]
#[derive(Serialize)]
pub struct QuickRenderReceipt{pub job_id:Uuid,pub result:prepared_render::Receipt}

#[tauri::command]
pub async fn desktop_photo_quick_ortho(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,id:Uuid,sparse_id:Uuid,gsd:Option<f64>,original_resolution:Option<bool>)->Reply<QuickRenderReceipt>{
 crate::run(window,host.inner().clone(),move|h|{
 #[cfg(not(all(windows,feature="photo-windows-cpu-preview")))]{let _=(h,handle,id,sparse_id,gsd,original_resolution);return Err("PHOTO_QUICK_UNSUPPORTED_PLATFORM");}
 #[cfg(all(windows,feature="photo-windows-cpu-preview"))]{
 use ovg_processing::photogrammetry::{quick_ortho,windows_sandbox::{available_disk,available_memory}};
 let project=h.photo_project_dir(handle)?;
 let guard=acquire(handle,id,JobKind::Quick)?;let job=&guard.0;
 if id.is_nil()||sparse_id.is_nil(){return Err("INVALID_PHOTO_JOB")}
 let memory=available_memory().map_err(|_|"PHOTO_TELEMETRY_FAILED")?;
 let original_resolution=original_resolution.unwrap_or(false);
 // The high-resolution path keeps one decoded source plus bounded output buffers.
 let min_ram=if original_resolution{if gsd.unwrap_or(0.05)<0.05{1536<<20}else{1024<<20}}else{768<<20};
 if memory<min_ram{return Err("PHOTO_INSUFFICIENT_MEMORY")}
 if available_disk(&project).map_err(|_|"PHOTO_TELEMETRY_FAILED")?<3<<30{return Err("PHOTO_INSUFFICIENT_DISK")}
 let dataset=read_dataset(&project)?.ok_or("PHOTO_DATASET_REQUIRED")?;
 let sparse=sparse_receipt(&project,sparse_id)?;
 if dataset.manifest_sha256!=sparse.input_sha256||dataset.count as usize!=sparse.total{return Err("PHOTO_MODEL_MISMATCH")}
 let runs=project.join("photogrammetry-preview");fs::create_dir_all(&runs).map_err(|_|"STORAGE_UNAVAILABLE")?;
 if !fs::symlink_metadata(&runs).map_err(|_|"STORAGE_UNAVAILABLE")?.file_type().is_dir(){return Err("INVALID_PREVIEW_ROOT")}
 ensure_preview_capacity(&runs)?;
 let dest=runs.join(id.to_string());if dest.exists(){return Err("PHOTO_JOB_EXISTS")}
 let temp=tempfile::Builder::new().prefix(".quick-ortho-").tempdir_in(&runs).map_err(|_|"STORAGE_UNAVAILABLE")?;
 let output=temp.path().join("result");
 let source=project.join("photogrammetry-input");
 let model=project.join("photogrammetry-reconstruction").join(sparse_id.to_string());
 let q=quick_ortho::Request{source:&source,model:&model,output:&output,count:dataset.count,bytes:dataset.bytes,input_sha256:&dataset.manifest_sha256,model_sha256:&sparse.model_sha256,registered:sparse.registered,requested_gsd:gsd.unwrap_or(0.),original_resolution};
 let r=while_open(&h,handle,&job.cancel,||quick_ortho::build(q,&job.cancel,|phase,n,total|{
 if h.generation(handle).is_err(){job.cancel.store(true,Ordering::Release);}
 job.phase.store(phase,Ordering::Release);job.completed.store(n,Ordering::Release);job.total_files.store(total,Ordering::Release);
 })).map_err(|e|{eprintln!("quick orthomosaic failed: {e:?}");if job.cancel.load(Ordering::Acquire){"CANCELLED"}else{match e{
 quick_ortho::Error::Cancelled=>"CANCELLED",quick_ortho::Error::Source=>"PHOTO_SOURCE_UNAVAILABLE",quick_ortho::Error::Model=>"PHOTO_MODEL_REOPEN_FAILED",
 quick_ortho::Error::Gps=>"PHOTO_QUICK_GPS_REQUIRED",quick_ortho::Error::Fit=>"PHOTO_QUICK_GPS_FIT_FAILED",quick_ortho::Error::Surface=>"PHOTO_QUICK_SURFACE_FAILED",
 quick_ortho::Error::Coverage=>"PHOTO_QUICK_COVERAGE",quick_ortho::Error::Lens=>"PHOTO_ORIGINAL_LENS_UNSUPPORTED",quick_ortho::Error::Limit=>"RESOURCE_LIMIT",_=>"PHOTO_QUICK_FAILED"}}})?;
 if job.cancel.load(Ordering::Acquire)||h.generation(handle).is_err(){return Err("CANCELLED")}
 let receipt=QuickRenderReceipt{job_id:id,result:prepared_render::Receipt{revision:r.revision,tiles:r.tiles,pixels:r.pixels,covered:r.ortho_covered,written_bytes:r.written_bytes,epsg:r.epsg},quick:r};
 write_new(&output.join("preview.json"),&serde_json::to_vec(&receipt).map_err(|_|"INVALID_PREVIEW")?)?;
 if dest.exists(){return Err("PHOTO_JOB_EXISTS")}
 fs::rename(&output,&dest).map_err(|_|"STORAGE_UNAVAILABLE")?;
 Ok(receipt)
 }
 }).await
}
#[tauri::command]
pub fn desktop_photo_quick_status(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,id:Uuid)->Reply<Option<SparseProgress>>{
 crate::trusted(&window)?;host.generation(handle).map_err(str::to_owned)?;
 let s=active().lock().map_err(|_|"SESSION_FAILED".to_owned())?;
 Ok(s.as_ref().filter(|v|v.handle==handle&&v.id==id&&v.kind==JobKind::Quick).map(|v|SparseProgress{phase:v.phase.load(Ordering::Acquire),completed:v.completed.load(Ordering::Acquire),total:v.total_files.load(Ordering::Acquire)}))
}
#[tauri::command]
pub async fn desktop_photo_export_quick(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,id:Uuid,preview_id:Uuid)->Reply<Option<String>>{
 let app=window.app_handle().clone();
 crate::run(window,host.inner().clone(),move|h|{
 #[cfg(not(all(windows,feature="photo-windows-cpu-preview")))]{let _=(app,h,handle,id,preview_id);return Err("PHOTO_QUICK_UNSUPPORTED_PLATFORM")}
 #[cfg(all(windows,feature="photo-windows-cpu-preview"))]{
 use sha2::{Digest,Sha256};
 use ovg_processing::photogrammetry::quick_ortho;
 let project=h.photo_project_dir(handle)?;
 let guard=acquire(handle,id,JobKind::Product)?;let job=&guard.0;
 let runs=project.join("photogrammetry-preview");let root=runs.join(preview_id.to_string());
 for p in [&runs,&root]{if !fs::symlink_metadata(p).map_err(|_|"INVALID_PREVIEW")?.file_type().is_dir(){return Err("INVALID_PREVIEW")}}
 let r:quick_ortho::Receipt=read_json(&root.join("quick-receipt.json"),8192)?;
 if r.version!=1||r.pixels==0||r.pixels>16_000_000||r.pixels!=u64::from(r.width)*u64::from(r.height){return Err("INVALID_PREVIEW")}
 let Some(folder)=app.dialog().file().blocking_pick_folder()else{return Ok(None)};
 let parent=folder.into_path().map_err(|_|"INVALID_EXPORT")?.canonicalize().map_err(|_|"INVALID_EXPORT")?;
 let dest=parent.join(format!("OpenVietGIS-Quick-{}",preview_id));
 if parent.starts_with(project.canonicalize().map_err(|_|"INVALID_EXPORT")?)||dest.exists(){return Err("INVALID_EXPORT")}
 let tmp=tempfile::Builder::new().prefix(".quick-export-").tempdir_in(&parent).map_err(|_|"STORAGE_UNAVAILABLE")?;
 for (name,hash) in [("Quick-Orthomosaic.tif",&r.ortho_sha256),("Quick-DEM.tif",&r.dem_sha256)]{
 if job.cancel.load(Ordering::Acquire)||h.generation(handle).is_err(){return Err("CANCELLED")}
 let p=root.join(name);let m=fs::symlink_metadata(&p).map_err(|_|"INVALID_PREVIEW")?;
 if !m.file_type().is_file()||m.len()>128<<20{return Err("INVALID_PREVIEW")}
 let b=fs::read(&p).map_err(|_|"INVALID_PREVIEW")?;
 if b.len()as u64!=m.len()||format!("{:x}",Sha256::digest(&b))!=*hash{return Err("INVALID_PREVIEW")}
 write_new(&tmp.path().join(name),&b)?;
 }
 write_new(&tmp.path().join("metadata.json"),&serde_json::to_vec_pretty(&r).map_err(|_|"INVALID_PREVIEW")?)?;
 if job.cancel.load(Ordering::Acquire)||h.generation(handle).is_err(){return Err("CANCELLED")}
 if dest.exists(){return Err("INVALID_EXPORT")}
 fs::rename(tmp.path(),&dest).map_err(|_|"STORAGE_UNAVAILABLE")?;
 Ok(Some(dest.file_name().unwrap_or_default().to_string_lossy().into_owned()))
 }
 }).await
}

#[tauri::command]
pub async fn desktop_photo_previews(window:WebviewWindow,host:State<'_,Host>,handle:Uuid)->Reply<Vec<serde_json::Value>>{
 crate::run(window,host.inner().clone(),move|h|{
 let runs=h.photo_project_dir(handle)?.join("photogrammetry-preview");
 match fs::symlink_metadata(&runs){Err(e)if e.kind()==std::io::ErrorKind::NotFound=>return Ok(vec![]),Ok(m)if m.file_type().is_dir()=>{},_=>return Err("INVALID_PREVIEW_ROOT")}
 let mut out=Vec::new();
 for (id,dir) in preview_directories(&runs)?{
  let path=dir.join("preview.json");let m=fs::symlink_metadata(&path).map_err(|_|"INVALID_PREVIEW")?;
  let mut b=Vec::new();File::open(path).map_err(|_|"INVALID_PREVIEW")?.take(4097).read_to_end(&mut b).map_err(|_|"INVALID_PREVIEW")?;
  if b.len()as u64!=m.len(){return Err("INVALID_PREVIEW")}
  let v:serde_json::Value=serde_json::from_slice(&b).map_err(|_|"INVALID_PREVIEW")?;
  if v.get("job_id").and_then(|x|x.as_str()).and_then(|s|Uuid::parse_str(s).ok())!=Some(id){return Err("INVALID_PREVIEW");}
  out.push(v);
 }
 Ok(out)
 }).await
}

#[tauri::command]
pub async fn desktop_photo_overview(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,id:Uuid,request_id:Uuid)->Reply<tauri::ipc::Response>{
 crate::trusted(&window)?;
 let read=crate::ReadPermit::acquire(request_id)?;
 let bytes=crate::run(window,host.inner().clone(),move|h|{
 let runs=h.photo_project_dir(handle)?.join("photogrammetry-preview");let root=runs.join(id.to_string());
 for p in [&runs,&root, &root.join("objects"),&root.join("revisions"),&root.join("checkpoints")]{
 if !fs::symlink_metadata(p).map_err(|_|"INVALID_PREVIEW")?.file_type().is_dir(){return Err("INVALID_PREVIEW");}
 }
 let stop=||read.token.flag.load(Ordering::Acquire)||h.generation(handle).is_err();
 let o=ovg_processing::photogrammetry::preview::read(&root,1024,stop)
 .map_err(|e|if matches!(e,ovg_processing::photogrammetry::preview::Error::Cancelled){"CANCELLED"}else{"INVALID_PREVIEW"})?;
 if stop(){return Err("CANCELLED");}
 let meta=serde_json::to_vec(&o.info).map_err(|_|"INVALID_PREVIEW")?;
 if meta.len()>2048||o.rgba.len()>4*1024*1024{return Err("RESOURCE_LIMIT");}
 let mut out=Vec::with_capacity(4+meta.len()+o.rgba.len());
 out.extend((meta.len() as u32).to_le_bytes());out.extend(meta);out.extend(o.rgba);Ok(out)
 }).await?;
 Ok(tauri::ipc::Response::new(bytes))
}

static PHOTO_XYZ_CACHE:OnceLock<ovg_processing::photogrammetry::xyz_cache::Cache>=OnceLock::new();
static PHOTO_TILE_SLOTS:OnceLock<tokio::sync::Semaphore>=OnceLock::new();
#[tauri::command]
pub async fn desktop_photo_xyz(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,id:Uuid,z:u8,x:u32,y:u32,request_id:Uuid)->Reply<tauri::ipc::Response>{
 crate::trusted(&window)?;
 if z>24||x>=1u32<<z||y>=1u32<<z{return Err("INVALID_TILE".into());}
 let read=crate::ReadPermit::acquire(request_id)?;
 let slots=PHOTO_TILE_SLOTS.get_or_init(||tokio::sync::Semaphore::new(4));
 let slot=tokio::select!{
  p=slots.acquire()=>p.map_err(|_|"SESSION_FAILED".to_owned())?,
  _=read.token.notify.notified()=>return Err("CANCELLED".into()),
 };
 if read.token.flag.load(Ordering::Acquire){return Err("CANCELLED".into());}
 let bytes=crate::run(window,host.inner().clone(),move|h|{
 let _slot=slot;
 let runs=h.photo_project_dir(handle)?.join("photogrammetry-preview");let root=runs.join(id.to_string());
 for p in [&runs,&root,&root.join("objects"),&root.join("revisions"),&root.join("checkpoints")]{
 if !fs::symlink_metadata(p).map_err(|_|"INVALID_PREVIEW")?.file_type().is_dir(){return Err("INVALID_PREVIEW");}
 }
 let stop=||read.token.flag.load(Ordering::Acquire)||h.generation(handle).is_err();
 let cache=PHOTO_XYZ_CACHE.get_or_init(||ovg_processing::photogrammetry::xyz_cache::Cache::new(64*1024*1024));
 let (b,_hit)=cache.get(&root,z,x,y,stop).map_err(|e|
 if matches!(e,ovg_processing::photogrammetry::xyz::Error::Cancelled){"CANCELLED"}else{"PHOTO_TILE_FAILED"})?;
 if stop(){return Err("CANCELLED");}if b.len()!=256*256*4{return Err("INVALID_TILE");}Ok(b.to_vec())
 }).await?;
 Ok(tauri::ipc::Response::new(bytes))
}

#[derive(Serialize)]pub struct SparseProgress{pub phase:u64,pub completed:u64,pub total:u64}
#[derive(Serialize,serde::Deserialize)]pub struct SparseReceipt{pub job_id:Uuid,pub input_sha256:String,pub model_sha256:String,pub registered:usize,pub total:usize}
#[tauri::command]
pub fn desktop_photo_sparse_status(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,id:Uuid)->Reply<Option<SparseProgress>>{
 crate::trusted(&window)?;host.generation(handle).map_err(str::to_owned)?;
 let s=active().lock().map_err(|_|"SESSION_FAILED".to_owned())?;
 Ok(s.as_ref().filter(|v|v.handle==handle&&v.id==id&&v.kind==JobKind::Sparse).map(|v|SparseProgress{phase:v.phase.load(Ordering::Acquire),completed:v.completed.load(Ordering::Acquire),total:v.total_files.load(Ordering::Acquire)}))
}
/// Operator-provisioned, hash-pinned Linux worker only. The webview cannot
/// set executable paths, arguments, resource limits or bypass qualification.
#[cfg(target_os = "linux")]
fn sparse_pack() -> Option<ovg_processing::photogrammetry::local_worker::ApprovedPack> {
    use ovg_processing::photogrammetry::local_worker::ApprovedPack;
    let binary = std::env::var_os("OVG_PHOTO_COLMAP").map(PathBuf::from)?;
    let sha256 = std::env::var("OVG_PHOTO_COLMAP_SHA256").ok()?;
    (binary.is_absolute()
        && sha256.len() == 64
        && sha256.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()))
    .then_some(ApprovedPack { binary, sha256 })
}

#[cfg(target_os = "linux")]
fn sparse_cuda_selected() -> bool {
    std::env::var("OVG_PHOTO_SPARSE_DEVICE").ok().as_deref() == Some("cuda")
}

#[cfg(target_os = "linux")]
fn cuda_provider_configuration() -> Result<(String, String), &'static str> {
    use ovg_processing::photogrammetry::cuda_candidate::valid_device_selection;
    if std::env::var("OVG_PHOTO_CUDA_QUALIFIED").ok().as_deref() != Some("1") {
        return Err("PHOTO_CUDA_NOT_QUALIFIED");
    }
    if !std::path::Path::new("/usr/bin/podman").is_file() {
        return Err("PHOTO_PODMAN_MISSING");
    }
    std::env::var("OVG_PHOTO_CUDA_IMAGE")
        .ok()
        .zip(std::env::var("OVG_PHOTO_CUDA_GPU").ok())
        .filter(|(image_id, gpu_uuid)| valid_device_selection(image_id, gpu_uuid))
        .ok_or("PHOTO_CUDA_DEVICE_NOT_CONFIGURED")
}

/// Why each provider is unavailable (sparse, dense); `None` means configured.
/// Data and hardware are still verified when a job starts.
pub(crate) fn reconstruction_unsupported_reasons() -> (Option<&'static str>, Option<&'static str>) {
    #[cfg(target_os = "linux")]
    {
        let installed = |p: &str| std::path::Path::new(p).is_file();
        let dense = if installed("/usr/bin/df") {
            cuda_provider_configuration().err()
        } else {
            Some("PHOTO_SANDBOX_MISSING")
        };
        // CUDA sparse still undistorts through the approved CPU pack and sandbox.
        let sparse = if !["/usr/bin/bwrap", "/usr/bin/prlimit", "/usr/bin/df"]
            .into_iter()
            .all(installed)
        {
            Some("PHOTO_SANDBOX_MISSING")
        } else if sparse_pack().is_none() {
            Some("PHOTO_PROVIDER_NOT_CONFIGURED")
        } else if sparse_cuda_selected() {
            cuda_provider_configuration().err()
        } else {
            None
        };
        (sparse, dense)
    }
    #[cfg(all(windows,feature="photo-windows-cpu-preview"))]
    {
        (if windows_cpu_preview::configured(){None}else{Some("PHOTO_PROVIDER_NOT_CONFIGURED")},Some("PHOTO_DENSE_UNSUPPORTED_PLATFORM"))
    }
    #[cfg(not(any(target_os = "linux",all(windows,feature="photo-windows-cpu-preview"))))]
    {
        (
            Some("PHOTO_SPARSE_UNSUPPORTED_PLATFORM"),
            Some("PHOTO_DENSE_UNSUPPORTED_PLATFORM"),
        )
    }
}

/// The flight reports progress only between engine steps, which can run for
/// hours: poll the workspace so closing the project also stops the engine.
#[cfg(any(target_os = "linux",all(windows,feature="photo-windows-cpu-preview")))]
fn while_open<T>(h: &Host, handle: Uuid, cancel: &AtomicBool, f: impl FnOnce() -> T) -> T {
    use std::sync::mpsc::{channel, RecvTimeoutError};
    std::thread::scope(|scope| {
        let (done, wait) = channel::<()>();
        scope.spawn(move || {
            while wait.recv_timeout(std::time::Duration::from_millis(500))
                == Err(RecvTimeoutError::Timeout)
            {
                if h.generation(handle).is_err() {
                    cancel.store(true, Ordering::Release);
                }
            }
        });
        let out = f();
        drop(done);
        out
    })
}

/// Stable codes for failures the operator can act on; anything else keeps `fallback`.
#[cfg(target_os = "linux")]
fn flight_code(
    e: &ovg_processing::photogrammetry::flight::Error,
    fallback: &'static str,
) -> &'static str {
    use ovg_processing::photogrammetry::{
        autotune, cloud_dsm, colmap_bin, cuda_candidate as cuda, flight::Error as F, frame_cloud,
        hardware, local_worker as cpu,
    };
    match e {
        F::Unsupported
        | F::Worker(cpu::Error::Unsupported)
        | F::Dense(cuda::Error::Unsupported) => "PHOTO_PROVIDER_UNSUPPORTED",
        F::Cancelled => "CANCELLED",
        F::Worker(cpu::Error::HashMismatch) => "PHOTO_PROVIDER_HASH_MISMATCH",
        F::Worker(cpu::Error::Timeout)
        | F::SparseCuda(cuda::Error::Timeout)
        | F::Dense(cuda::Error::Timeout) => "PHOTO_TIMEOUT",
        F::Tune(autotune::Error::Resources(hardware::Error::InsufficientMemory)) => {
            "PHOTO_INSUFFICIENT_MEMORY"
        }
        F::Tune(autotune::Error::Resources(hardware::Error::InsufficientDisk)) => {
            "PHOTO_INSUFFICIENT_DISK"
        }
        F::Limit
        | F::Tune(autotune::Error::Limit)
        | F::Worker(cpu::Error::Limit)
        | F::SparseCuda(cuda::Error::Limit)
        | F::Dense(cuda::Error::Limit) => "RESOURCE_LIMIT",
        F::Registration => "PHOTO_REGISTRATION_FAILED",
        F::AmbiguousModel => "PHOTO_AMBIGUOUS_MODEL",
        F::Surface(cloud_dsm::Error::Coverage) => "PHOTO_DSM_COVERAGE",
        // SPEC 100: freed distortion needs re-undistorted images; a cloud too far from its origin for float32.
        F::Model(colmap_bin::Error::Distortion) => "PHOTO_OPTIMIZED_DISTORTION_UNSUPPORTED",
        F::Cloud(frame_cloud::Error::Extent) => "PHOTO_CLOUD_EXTENT_LIMIT",
        _ => fallback,
    }
}

#[cfg(target_os="linux")]
fn sparse_runtime(project:&std::path::Path)->Result<(ovg_processing::photogrammetry::local_worker::ApprovedPack,ovg_processing::photogrammetry::hardware::Snapshot),&'static str>{
 let pack=sparse_pack().ok_or("PHOTO_PROVIDER_NOT_CONFIGURED")?;
 Ok((pack,photo_telemetry(project)?))
}
#[cfg(target_os="linux")]
fn photo_telemetry(project:&std::path::Path)->Result<ovg_processing::photogrammetry::hardware::Snapshot,&'static str>{
 use ovg_processing::photogrammetry::{autotune,hardware};
 let(physical_bytes,available_bytes)=autotune::linux_memory().map_err(|_|"PHOTO_TELEMETRY_FAILED")?;
 let out=std::process::Command::new("/usr/bin/df").env_clear().env("LC_ALL","C").args(["-P","-B1","--"]).arg(project).output().map_err(|_|"PHOTO_TELEMETRY_FAILED")?;
 if !out.status.success()||out.stdout.len()>8192{return Err("PHOTO_TELEMETRY_FAILED");}
 let data=std::str::from_utf8(&out.stdout).map_err(|_|"PHOTO_TELEMETRY_FAILED")?;
 let row:Vec<_>=data.lines().nth(1).ok_or("PHOTO_TELEMETRY_FAILED")?.split_whitespace().collect();
 if row.len()<6{return Err("PHOTO_TELEMETRY_FAILED");}
 let volume_bytes=row[1].parse::<u64>().map_err(|_|"PHOTO_TELEMETRY_FAILED")?;
 let free_bytes=row[3].parse::<u64>().map_err(|_|"PHOTO_TELEMETRY_FAILED")?;
 let logical_cpus=std::thread::available_parallelism().map_err(|_|"PHOTO_TELEMETRY_FAILED")?.get().min(u16::MAX as usize)as u16;
 Ok(hardware::Snapshot{physical_bytes,available_bytes,volume_bytes,free_bytes,logical_cpus,gpu:None})
}
// Local opt-in CPU preview. Publication is the same sparse receipt as existing hosts;
// no provider paths or command-line arguments enter through IPC.
#[cfg(all(windows,feature="photo-windows-cpu-preview"))]
fn windows_preview_sparse(h:&Host,handle:Uuid,id:Uuid,ordered:bool,quality:Option<&str>)->Result<SparseReceipt,&'static str>{
 use ovg_processing::photogrammetry::{colmap,Device,flight::Stage,local_worker::Limits,windows_job::{self,DatasetIdentity,JobScope,PrepareRequest},windows_worker::Error};
 use std::os::windows::fs::MetadataExt;
 let project=h.photo_project_dir(handle)?;
 let guard=acquire(handle,id,JobKind::Sparse)?;let job=&guard.0;
 if id.is_nil(){return Err("INVALID_PHOTO_JOB")}
 let generation=h.generation(handle)?;
 let dataset=read_dataset(&project)?.ok_or("PHOTO_DATASET_REQUIRED")?;
 let profile=windows_quality(quality)?;
 let status=windows_resource_status(&project,Some(&dataset),&profile)?;
 if let Some(reason)=status.reason{return Err(reason)}
 let memory=status.available_memory_bytes.saturating_sub(WINDOWS_HOST_RESERVE).min(profile.min_ram.saturating_add(1<<30));
 let pack=windows_cpu_preview::verify_pack()?;
 let runs=project.join("photogrammetry-reconstruction");
 fs::create_dir_all(&runs).map_err(|_|"STORAGE_UNAVAILABLE")?;
 let meta=fs::symlink_metadata(&runs).map_err(|_|"STORAGE_UNAVAILABLE")?;
 if !meta.is_dir()||meta.file_attributes()&0x400!=0{return Err("INVALID_PHOTO_ROOT")}
 let published=fs::read_dir(&runs).map_err(|_|"STORAGE_UNAVAILABLE")?.filter_map(Result::ok)
  .filter(|e|e.file_name().to_str().is_some_and(|n|Uuid::parse_str(n).is_ok())).take(4).count();
 if published>=4{return Err("PHOTO_RECONSTRUCTION_LIMIT")}
 let dest=runs.join(id.to_string());if fs::symlink_metadata(&dest).is_ok(){return Err("PHOTO_JOB_EXISTS")}
 let tmp=tempfile::Builder::new().prefix(".cpu-preview-").tempdir_in(&runs).map_err(|_|"STORAGE_UNAVAILABLE")?;
 let input=project.join("photogrammetry-input");
 let identity=DatasetIdentity{manifest_sha256:dataset.manifest_sha256,count:dataset.count,bytes:dataset.bytes};
 let scope=JobScope{input:&input,runs:tmp.path(),id,dataset:&identity};
 let config=colmap::Config{image_count:identity.count,max_image_side:profile.max_image_side,threads:status.threads,device:Device::Cpu,gpu_index:None,
 pairing:if ordered{colmap::Pairing::Sequential{overlap:profile.overlap}}else{colmap::Pairing::ExhaustiveSmall}};
 let limits=Limits{timeout:std::time::Duration::from_secs(12*3600),address_space_bytes:memory,max_file_bytes:512<<20,input_bytes:identity.bytes};
 let request=PrepareRequest{scope,pack:&pack,config:&config,limits,max_processes:4};
 let receipt=while_open(h,handle,&job.cancel,||windows_job::prepare_staged_profile(request,Some(&profile),&job.cancel,|stage,n,total|{
  if h.generation(handle).ok().as_ref()!=Some(&generation){job.cancel.store(true,Ordering::Release);}
  job.phase.store(match stage{Stage::Import=>1,Stage::Sparse=>match n{0=>5,1=>6,2=>7,_=>8},Stage::Undistort=>3,Stage::AwaitAlignment=>4,_=>0},Ordering::Release);
  let (n,total)=if stage==Stage::Sparse{(0,0)}else{(n,total)};
  job.completed.store(n,Ordering::Release);job.total_files.store(total,Ordering::Release);
 })).map_err(|e|{
  eprintln!("Windows CPU preview: {e:?}");
  if job.cancel.load(Ordering::Acquire){return "CANCELLED"}
  match e{
   Error::Cancelled=>"CANCELLED",Error::Timeout=>"PHOTO_TIMEOUT",Error::Limit=>"RESOURCE_LIMIT",
   Error::Pack(_)=>"PHOTO_PROVIDER_HASH_MISMATCH",Error::SourceChanged=>"PHOTO_SOURCE_UNAVAILABLE",Error::SourceBusy=>"PHOTO_SOURCE_BUSY",Error::NoCopyUnsupported=>"PHOTO_NOCOPY_UNSUPPORTED",Error::Unsupported|Error::Io(_)=>"PHOTO_WINDOWS_SANDBOX_FAILED",
   _=>"PHOTO_SPARSE_FAILED"
  }
 })?;
 if job.cancel.load(Ordering::Acquire)||h.generation(handle).ok().as_ref()!=Some(&generation){return Err("CANCELLED")}
 if fs::symlink_metadata(&dest).is_ok(){return Err("PHOTO_JOB_EXISTS")}
 let staged=tmp.path().join(id.to_string());
 let profile_info=serde_json::json!({"version":1,"input_mode":"read_only_hardlink","quality":profile.id,"max_image_side":profile.max_image_side,"keypoints":profile.keypoints,"threads":config.threads,"ordered":ordered,"gps_preselection":staged.join("match-pairs.txt").is_file(),"input_sha256":receipt.input_sha256,"model_sha256":receipt.model_sha256});
 write_new(&staged.join("alignment-profile.json"),&serde_json::to_vec(&profile_info).map_err(|_|"INVALID_PHOTO_RECEIPT")?)?;
 fs::rename(&staged,&dest).map_err(|_|"STORAGE_UNAVAILABLE")?;
 Ok(SparseReceipt{job_id:receipt.job_id,input_sha256:receipt.input_sha256,model_sha256:receipt.model_sha256,registered:receipt.registered,total:receipt.total})
}

#[tauri::command]
pub async fn desktop_photo_sparse(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,id:Uuid,ordered:bool,quality:Option<String>)->Reply<SparseReceipt>{
 crate::run(window,host.inner().clone(),move|h|{
 #[cfg(all(windows,feature="photo-windows-cpu-preview"))]{return windows_preview_sparse(&h,handle,id,ordered,quality.as_deref());}
 #[cfg(not(any(target_os="linux",all(windows,feature="photo-windows-cpu-preview"))))]{let _=(h,handle,id,ordered,quality);return Err("PHOTO_SPARSE_UNSUPPORTED_PLATFORM");}
 #[cfg(target_os="linux")]{
 use ovg_processing::photogrammetry::flight::{self,Stage};
 let _=quality;
 let project=h.photo_project_dir(handle)?;
 let guard=acquire(handle,id,JobKind::Sparse)?;let job=&guard.0;
 let dataset=read_dataset(&project)?.ok_or("PHOTO_DATASET_REQUIRED")?;
 if dataset.count>250&&!ordered{return Err("PHOTO_ORDERED_FLIGHT_REQUIRED");}
 let(pack,telemetry)=sparse_runtime(&project)?;
 let runs=project.join("photogrammetry-reconstruction");fs::create_dir_all(&runs).map_err(|_|"STORAGE_UNAVAILABLE")?;
 if !fs::symlink_metadata(&runs).map_err(|_|"STORAGE_UNAVAILABLE")?.file_type().is_dir(){return Err("INVALID_PHOTO_ROOT");}
 if fs::read_dir(&runs).map_err(|_|"STORAGE_UNAVAILABLE")?.take(4).count()>=4{return Err("PHOTO_RECONSTRUCTION_LIMIT");}
 let dest=runs.join(id.to_string());if dest.exists(){return Err("PHOTO_JOB_EXISTS");}
 // The same approved CDI image and exclusive GPU used by dense jobs can
 // execute sparse feature extraction/matching. No implicit device from IPC.
 let cuda=if sparse_cuda_selected(){
  let(image_id,gpu_uuid)=cuda_provider_configuration().map_err(|_|"PHOTO_CUDA_PROVIDER_NOT_CONFIGURED")?;
  Some(flight::SparseCuda{image_id,gpu_uuid})
 }else{None};
 // Failed or cancelled staging is removed on drop, so it never consumes the retained-run limit.
 let temp=tempfile::Builder::new().prefix(".sparse-").tempdir_in(&runs).map_err(|_|"STORAGE_UNAVAILABLE")?;
 let staged=temp.path().join("job");
 let q=while_open(&h,handle,&job.cancel,||flight::prepare_staged_with_cuda(&project.join("photogrammetry-input"),&dataset.manifest_sha256,dataset.count,dataset.bytes,&staged,&pack,telemetry,ordered,
 std::time::Duration::from_secs(12*3600),&job.cancel,|stage,n,total|{
 if h.generation(handle).is_err(){job.cancel.store(true,Ordering::Release);}
 let phase=match stage{Stage::Import=>1,Stage::Sparse=>2,Stage::Undistort=>3,Stage::AwaitAlignment=>4,_=>0};
 job.phase.store(phase,Ordering::Release);job.total_files.store(total,Ordering::Release);job.completed.store(n,Ordering::Release);
 },cuda.as_ref())).map_err(|e|if job.cancel.load(Ordering::Acquire){"CANCELLED"}else{eprintln!("photo sparse failed: {e:?}");flight_code(&e,"PHOTO_SPARSE_FAILED")})?;
 if job.cancel.load(Ordering::Acquire)||h.generation(handle).is_err(){return Err("CANCELLED");}
 let receipt=SparseReceipt{job_id:id,input_sha256:q.input_sha256,model_sha256:q.model_sha256,registered:q.registered,total:q.total};
 write_new(&staged.join("sparse-receipt.json"),&serde_json::to_vec(&receipt).map_err(|_|"INVALID_PHOTO_RECEIPT")?)?;
 if dest.exists(){return Err("PHOTO_JOB_EXISTS");}
 fs::rename(&staged,&dest).map_err(|_|"STORAGE_UNAVAILABLE")?;
 Ok(receipt)
 }
 }).await
}

/// Import only a previously prepared, receipt-bound camera model on Windows.
/// Native picker supplies the folder; the WebView cannot provide paths or
/// enable provider execution. This is NOT an Align Photos execution route.
#[tauri::command]
pub async fn desktop_photo_import_sparse(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,id:Uuid)->Reply<Option<SparseReceipt>>{
 let app=window.app_handle().clone();
 crate::run(window,host.inner().clone(),move|h|{
 #[cfg(not(windows))]{let _=(app,h,handle,id);return Err("PHOTO_IMPORT_UNSUPPORTED_PLATFORM");}
 #[cfg(windows)]{
 use ovg_processing::photogrammetry::{local_worker::Limits,windows_job::{self,DatasetIdentity,JobScope},windows_worker::Error};
 let project=h.photo_project_dir(handle)?;
 let guard=acquire(handle,id,JobKind::Sparse)?;let job=&guard.0;
 if id.is_nil(){return Err("INVALID_PHOTO_JOB");}
 let generation=h.generation(handle)?;
 let dataset=read_dataset(&project)?.ok_or("PHOTO_DATASET_REQUIRED")?;
 const COPY_CAP:u64=2<<30;
 if dataset.bytes>=COPY_CAP{return Err("PHOTO_IMPORT_LIMIT");}
 let Some(selected)=app.dialog().file().blocking_pick_folder()else{return Ok(None)};
 let selected=selected.into_path().map_err(|_|"INVALID_PREPARED_PACKAGE")?;
 if job.cancel.load(Ordering::Acquire)||h.generation(handle).ok().as_ref()!=Some(&generation){return Err("CANCELLED");}
 let runs=project.join("photogrammetry-reconstruction");
 fs::create_dir_all(&runs).map_err(|_|"STORAGE_UNAVAILABLE")?;
 if !fs::symlink_metadata(&runs).map_err(|_|"STORAGE_UNAVAILABLE")?.file_type().is_dir(){return Err("INVALID_PHOTO_ROOT");}
 if fs::read_dir(&runs).map_err(|_|"STORAGE_UNAVAILABLE")?.take(4).count()>=4{return Err("PHOTO_RECONSTRUCTION_LIMIT");}
 let input=project.join("photogrammetry-input");
 let identity=DatasetIdentity{manifest_sha256:dataset.manifest_sha256,count:dataset.count,bytes:dataset.bytes};
 let scope=JobScope{input:&input,runs:&runs,id,dataset:&identity};
 let limits=Limits{timeout:std::time::Duration::from_secs(900),address_space_bytes:1<<30,max_file_bytes:512<<20,input_bytes:identity.bytes};
 let mut next_check=0u64;
 let receipt=windows_job::import_prepared(&scope,&selected,limits,COPY_CAP,&job.cancel,|n,total|{
  if n>=next_check||n==total{
   if h.generation(handle).ok().as_ref()!=Some(&generation){job.cancel.store(true,Ordering::Release);}
   next_check=n.saturating_add(8<<20);
  }
  job.phase.store(if n==total{4}else{1},Ordering::Release);
  job.total_files.store(total,Ordering::Release);
  job.completed.store(n,Ordering::Release);
 }).map_err(|e|{
  if job.cancel.load(Ordering::Acquire)||matches!(e,Error::Cancelled){"CANCELLED"}
  else if matches!(e,Error::Limit){"PHOTO_IMPORT_LIMIT"}
  else {eprintln!("photo prepared import failed: {e:?}");"PHOTO_IMPORT_VERIFICATION_FAILED"}
 })?;
 if job.cancel.load(Ordering::Acquire)||h.generation(handle).ok().as_ref()!=Some(&generation){return Err("CANCELLED");}
 Ok(Some(SparseReceipt{job_id:receipt.job_id,input_sha256:receipt.input_sha256,
  model_sha256:receipt.model_sha256,registered:receipt.registered,total:receipt.total}))
 }
 }).await
}
fn sparse_receipt(project:&std::path::Path,id:Uuid)->Result<SparseReceipt,&'static str>{
 let runs=project.join("photogrammetry-reconstruction");let root=runs.join(id.to_string());
 for p in [&runs,&root]{if !fs::symlink_metadata(p).map_err(|_|"INVALID_PHOTO_ROOT")?.file_type().is_dir(){return Err("INVALID_PHOTO_ROOT");}}
 let p=root.join("sparse-receipt.json");let m=fs::symlink_metadata(&p).map_err(|_|"INVALID_PHOTO_RECEIPT")?;
 if !m.file_type().is_file()||m.len()>4096{return Err("INVALID_PHOTO_RECEIPT");}
 let mut b=Vec::new();File::open(p).map_err(|_|"INVALID_PHOTO_RECEIPT")?.take(4097).read_to_end(&mut b).map_err(|_|"INVALID_PHOTO_RECEIPT")?;
 let q:SparseReceipt=serde_json::from_slice(&b).map_err(|_|"INVALID_PHOTO_RECEIPT")?;
 let digest=|s:&str|s.len()==64&&s.bytes().all(|v|v.is_ascii_hexdigit()&&!v.is_ascii_uppercase());
 if q.job_id!=id||q.registered<2||q.registered>q.total||q.total>4096||!digest(&q.input_sha256)||!digest(&q.model_sha256){return Err("INVALID_PHOTO_RECEIPT");}
 Ok(q)
}
#[tauri::command]
pub async fn desktop_photo_sparse_list(window:WebviewWindow,host:State<'_,Host>,handle:Uuid)->Reply<Vec<SparseReceipt>>{
 crate::run(window,host.inner().clone(),move|h|{
 let project=h.photo_project_dir(handle)?;let runs=project.join("photogrammetry-reconstruction");
 match fs::symlink_metadata(&runs){Err(e)if e.kind()==std::io::ErrorKind::NotFound=>return Ok(vec![]),Ok(m)if m.file_type().is_dir()=>{},_=>return Err("INVALID_PHOTO_ROOT")}
 let mut out=Vec::new();
 for (i,e) in fs::read_dir(runs).map_err(|_|"STORAGE_UNAVAILABLE")?.enumerate(){
 if i>=32{return Err("PHOTO_RECONSTRUCTION_LIMIT");}let e=e.map_err(|_|"STORAGE_UNAVAILABLE")?;
 let Some(id)=e.file_name().to_str().and_then(|n|Uuid::parse_str(n).ok())else{continue;};
 if !e.path().join("sparse-receipt.json").is_file(){continue;}
 out.push(sparse_receipt(&project,id)?);
 }
 out.sort_by_key(|q|q.job_id);Ok(out)
 }).await
}
#[derive(serde::Deserialize)]#[serde(deny_unknown_fields)]struct GcpFile{
 version:u32,model_sha256:String,epsg:u16,vertical_datum:String,
 max_control_residual_m:f64,max_xy_rmse_m:f64,max_z_rmse_m:f64,max_check_3d_m:f64,marks:Vec<GcpMark>,
}
#[derive(serde::Deserialize)]#[serde(deny_unknown_fields)]struct GcpMark{id:String,role:String,target:[f64;3],sigma_m:f64,images:Vec<GcpImage>}
#[derive(serde::Deserialize)]#[serde(deny_unknown_fields)]struct GcpImage{view_id:u32,pixel:[f64;2],sigma_px:f64}
const ALIGNMENT_RECEIPT_LIMIT:u64=256*1024;
#[derive(Serialize,serde::Deserialize)]pub struct AlignmentReceipt{pub job_id:Uuid,pub sparse_id:Uuid,pub model_sha256:String,pub epsg:u16,pub vertical_datum:String,pub control_count:usize,pub check_count:usize,pub xy_rmse:f64,pub z_rmse:f64,pub max_3d:f64,pub rejected_controls:Vec<String>,
 #[serde(default,skip_serializing_if="Option::is_none")]
 pub checkpoint_residuals:Option<Vec<ovg_processing::photogrammetry::control_network::CheckpointResidual>>}
#[tauri::command]
pub async fn desktop_photo_align(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,id:Uuid,sparse_id:Uuid)->Reply<Option<AlignmentReceipt>>{
 let app=window.app_handle().clone();
 crate::run(window,host.inner().clone(),move|h|{
 let project=h.photo_project_dir(handle)?;let guard=acquire(handle,id,JobKind::Alignment)?;let job=&guard.0;
 let sparse=sparse_receipt(&project,sparse_id)?;
 let dataset=read_dataset(&project)?.ok_or("PHOTO_DATASET_REQUIRED")?;
 if dataset.manifest_sha256!=sparse.input_sha256{return Err("PHOTO_MODEL_MISMATCH");}
 let Some(file)=app.dialog().file().add_filter("GCP JSON",&["json"]).blocking_pick_file()else{return Ok(None);};
 let path=file.into_path().map_err(|_|"INVALID_GCP")?;
 let m=fs::symlink_metadata(&path).map_err(|_|"INVALID_GCP")?;
 if !m.file_type().is_file()||m.len()==0||m.len()>2*1024*1024{return Err("INVALID_GCP");}
 let mut b=Vec::new();File::open(path).map_err(|_|"INVALID_GCP")?.take(2*1024*1024+1).read_to_end(&mut b).map_err(|_|"INVALID_GCP")?;
 if b.len()as u64!=m.len(){return Err("INVALID_GCP");}
 let q:GcpFile=serde_json::from_slice(&b).map_err(|_|"INVALID_GCP")?;
 let root=project.join("photogrammetry-reconstruction").join(sparse_id.to_string());
 let aligned=qualify_gcp(&root,&sparse,&q,&job.cancel)?;
 if job.cancel.load(Ordering::Acquire)||h.generation(handle).is_err(){return Err("CANCELLED");}
 let report=aligned.report;
 let receipt=AlignmentReceipt{job_id:id,sparse_id,model_sha256:q.model_sha256,epsg:q.epsg,vertical_datum:q.vertical_datum,control_count:report.fitted.len(),check_count:report.check.count,xy_rmse:report.check.xy_rmse,z_rmse:report.check.z_rmse,max_3d:report.check.max_3d,rejected_controls:report.rejected_controls,checkpoint_residuals:Some(report.checkpoint_residuals)};
 let runs=project.join("photogrammetry-alignments");
 fs::create_dir_all(&runs).map_err(|_|"STORAGE_UNAVAILABLE")?;
 if !fs::symlink_metadata(&runs).map_err(|_|"STORAGE_UNAVAILABLE")?.file_type().is_dir(){return Err("INVALID_PHOTO_ROOT");}
 if fs::read_dir(&runs).map_err(|_|"STORAGE_UNAVAILABLE")?.take(32).count()>=32{return Err("PHOTO_ALIGNMENT_LIMIT");}
 let stage=tempfile::Builder::new().prefix(".align-").tempdir_in(&runs).map_err(|_|"STORAGE_UNAVAILABLE")?;
 write_new(&stage.path().join("gcp.json"),&b)?;
 write_new(&stage.path().join("receipt.json"),&serde_json::to_vec(&receipt).map_err(|_|"INVALID_GCP")?)?;
 if job.cancel.load(Ordering::Acquire)||h.generation(handle).is_err(){return Err("CANCELLED");}
 let dest=runs.join(id.to_string());if dest.exists(){return Err("PHOTO_JOB_EXISTS");}
 fs::rename(stage.path(),dest).map_err(|_|"STORAGE_UNAVAILABLE")?;
 Ok(Some(receipt))
 }).await
}
fn write_new(path:&std::path::Path,bytes:&[u8])->Result<(),&'static str>{
 use std::io::Write;
 let mut f=File::options().write(true).create_new(true).open(path).map_err(|_|"STORAGE_UNAVAILABLE")?;
 f.write_all(bytes).map_err(|_|"STORAGE_UNAVAILABLE")?;f.sync_all().map_err(|_|"STORAGE_UNAVAILABLE")
}
fn qualify_gcp(root:&std::path::Path,sparse:&SparseReceipt,q:&GcpFile,cancel:&AtomicBool)->Result<ovg_processing::photogrammetry::flight::QualifiedAlignment,&'static str>{
 use ovg_processing::photogrammetry::{flight,control_network::Role};
 if q.version!=1||q.model_sha256!=sparse.model_sha256||q.marks.len()>512||q.marks.iter().any(|m|m.images.len()>64||!matches!(m.role.as_str(),"control"|"checkpoint"))||
 ![q.max_control_residual_m,q.max_xy_rmse_m,q.max_z_rmse_m,q.max_check_3d_m].iter().all(|v|v.is_finite()&&*v>0.&&*v<=10.){return Err("INVALID_GCP");}
 let images:Vec<Vec<_>>=q.marks.iter().map(|m|m.images.iter().map(|o|flight::ImageMark{view_id:o.view_id,pixel:o.pixel,sigma_px:o.sigma_px}).collect()).collect();
 let marks:Vec<_>=q.marks.iter().zip(&images).map(|(m,o)|flight::GroundMark{id:&m.id,role:if m.role=="control"{Role::Control}else{Role::Checkpoint},target:m.target,sigma_m:m.sigma_m,images:o}).collect();
 let policy=gcp_policy(q);

 if cancel.load(Ordering::Acquire){return Err("CANCELLED");}
 let aligned=flight::qualify_saved_model(root,&q.model_sha256,sparse.registered,q.epsg,&q.vertical_datum,&marks,policy,cancel)
 .map_err(|e|if cancel.load(Ordering::Acquire){"CANCELLED"}else if matches!(e,flight::Error::Checkpoint){"GCP_CHECKPOINT_FAILED"}else{"GCP_QUALIFICATION_FAILED"})?;
 if cancel.load(Ordering::Acquire){return Err("CANCELLED");}

 Ok(aligned)
}
fn gcp_policy(q:&GcpFile)->ovg_processing::photogrammetry::control_network::Policy{
 use ovg_processing::photogrammetry::{control_network::Policy,gcp};
 Policy{triangulation:gcp::Policy{min_views:3,min_angle_deg:1.,max_error_px:2.,max_hypotheses:128},min_controls:3,min_checks:3,max_control_residual_m:q.max_control_residual_m,max_xy_rmse_m:q.max_xy_rmse_m,max_z_rmse_m:q.max_z_rmse_m,max_check_3d_m:q.max_check_3d_m,max_trials:512}
}
fn alignment_path(project:&std::path::Path,id:Uuid)->Result<PathBuf,&'static str>{
 let runs=project.join("photogrammetry-alignments");let root=runs.join(id.to_string());
 for p in [&runs,&root]{if !fs::symlink_metadata(p).map_err(|_|"INVALID_GCP")?.file_type().is_dir(){return Err("INVALID_GCP");}}
 Ok(root)
}
fn read_json<T:serde::de::DeserializeOwned>(p:&std::path::Path,cap:u64)->Result<T,&'static str>{
 let m=fs::symlink_metadata(p).map_err(|_|"INVALID_PHOTO_RECEIPT")?;
 if !m.file_type().is_file()||m.len()==0||m.len()>cap{return Err("INVALID_PHOTO_RECEIPT");}
 let mut b=Vec::new();File::open(p).map_err(|_|"INVALID_PHOTO_RECEIPT")?.take(cap+1).read_to_end(&mut b).map_err(|_|"INVALID_PHOTO_RECEIPT")?;
 if b.len()as u64!=m.len(){return Err("INVALID_PHOTO_RECEIPT");}
 serde_json::from_slice(&b).map_err(|_|"INVALID_PHOTO_RECEIPT")
}
#[tauri::command]
pub async fn desktop_photo_alignments(window:WebviewWindow,host:State<'_,Host>,handle:Uuid)->Reply<Vec<AlignmentReceipt>>{
 crate::run(window,host.inner().clone(),move|h|{
 let project=h.photo_project_dir(handle)?;let runs=project.join("photogrammetry-alignments");
 match fs::symlink_metadata(&runs){Err(e)if e.kind()==std::io::ErrorKind::NotFound=>return Ok(vec![]),Ok(m)if m.file_type().is_dir()=>{},_=>return Err("INVALID_PHOTO_ROOT")}
 let mut out=Vec::new();
 for(i,e)in fs::read_dir(runs).map_err(|_|"STORAGE_UNAVAILABLE")?.enumerate(){
 if i>=32{return Err("PHOTO_ALIGNMENT_LIMIT");}let e=e.map_err(|_|"STORAGE_UNAVAILABLE")?;
 let Some(id)=e.file_name().to_str().and_then(|n|Uuid::parse_str(n).ok())else{continue;};
 let q:AlignmentReceipt=read_json(&alignment_path(&project,id)?.join("receipt.json"),ALIGNMENT_RECEIPT_LIMIT)?;
 if q.job_id!=id{return Err("INVALID_PHOTO_RECEIPT");}out.push(q);
 }out.sort_by_key(|q|q.job_id);Ok(out)
 }).await
}
#[derive(Clone,Serialize,serde::Deserialize)]#[serde(deny_unknown_fields)]
pub struct DenseGrid{pub origin_x:f64,pub origin_y:f64,pub gsd:f64,pub width:u32,pub height:u32,pub min_coverage:f64}
#[tauri::command]
pub fn desktop_photo_dense_status(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,id:Uuid)->Reply<Option<SparseProgress>>{
 crate::trusted(&window)?;host.generation(handle).map_err(str::to_owned)?;
 let s=active().lock().map_err(|_|"SESSION_FAILED".to_owned())?;
 Ok(s.as_ref().filter(|v|v.handle==handle&&v.id==id&&v.kind==JobKind::Dense).map(|v|SparseProgress{phase:v.phase.load(Ordering::Acquire),completed:v.completed.load(Ordering::Acquire),total:v.total_files.load(Ordering::Acquire)}))
}
#[tauri::command]
pub async fn desktop_photo_dense(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,id:Uuid,alignment_id:Option<Uuid>,optimized_id:Option<Uuid>,grid:DenseGrid)->Reply<RenderReceipt>{
 crate::run(window,host.inner().clone(),move|h|{
 #[cfg(not(target_os="linux"))]{let _=(h,handle,id,alignment_id,optimized_id,grid);return Err("PHOTO_DENSE_UNSUPPORTED_PLATFORM");}
 #[cfg(target_os="linux")]{
 use ovg_processing::photogrammetry::{flight::{self,Stage},cuda_candidate,cloud_dsm,fused_ply,ortho};
 // Explicit operator qualification of pinned image, physical device, quota
 // and exclusive GPU allocation is mandatory. Never select a GPU from IPC.
 let(image_id,gpu_uuid)=cuda_provider_configuration().map_err(|_|"PHOTO_DENSE_PROVIDER_NOT_QUALIFIED")?;
 let project=h.photo_project_dir(handle)?;let guard=acquire(handle,id,JobKind::Dense)?;let job=&guard.0;
 // One georeference per dense job: a GCP alignment or a "Tối ưu camera" run (SPEC 100).
 let(gcp,run)=match(alignment_id,optimized_id){
 (Some(aid),None)=>{let aroot=alignment_path(&project,aid)?;
 let a:AlignmentReceipt=read_json(&aroot.join("receipt.json"),ALIGNMENT_RECEIPT_LIMIT)?;
 if a.job_id!=aid{return Err("INVALID_PHOTO_RECEIPT");}
 let q:GcpFile=read_json(&aroot.join("gcp.json"),2<<20)?;
 if q.model_sha256!=a.model_sha256{return Err("PHOTO_MODEL_MISMATCH");}
 (Some((a,q)),None)}
 (None,Some(oid))=>(None,Some(georef::optimized_run(&project,oid)?)),
 _=>return Err("PHOTO_DENSE_SOURCE_CONFLICT"),
 };
 let(sparse_id,model_sha256,epsg,vertical_datum)=match(&gcp,&run){
 (Some((a,_)),_)=>(a.sparse_id,a.model_sha256.clone(),a.epsg,a.vertical_datum.clone()),
 (_,Some(o))=>(o.sparse_id,o.model_sha256.clone(),o.epsg,o.vertical_datum.clone()),
 _=>return Err("INVALID_PHOTO_RECEIPT"),
 };
 let sparse=sparse_receipt(&project,sparse_id)?;
 let dataset=read_dataset(&project)?.ok_or("PHOTO_DATASET_REQUIRED")?;
 if dataset.manifest_sha256!=sparse.input_sha256||model_sha256!=sparse.model_sha256{return Err("PHOTO_MODEL_MISMATCH");}
 let pixels=u64::from(grid.width)*u64::from(grid.height);
 if pixels==0||pixels>16_000_000||![grid.origin_x,grid.origin_y,grid.gsd,grid.min_coverage].iter().all(|v|v.is_finite())||grid.gsd<=0.||
 grid.min_coverage<=0.||grid.min_coverage>1.{return Err("INVALID_GRID");}
 let root=project.join("photogrammetry-reconstruction").join(sparse_id.to_string());
 let aligned=match&gcp{Some((_,q))=>Some(qualify_gcp(&root,&sparse,q,&job.cancel)?),None=>None};
 let telemetry=photo_telemetry(&project)?;
 let f=while_open(&h,handle,&job.cancel,||flight::reopen_saved_flight(&root,&sparse.input_sha256,&sparse.model_sha256,sparse.registered,dataset.count,dataset.bytes,telemetry,pixels,&job.cancel)
 .map_err(|e|if job.cancel.load(Ordering::Acquire){"CANCELLED"}else{eprintln!("photo resume failed: {e:?}");flight_code(&e,"PHOTO_MODEL_REOPEN_FAILED")}))?;
 let budget=flight::resource_budget(&f);
 let cap=budget.scratch_bytes/4;let cache_gib=(budget.host_bytes/(4<<30)).min(2)as u16;
 if cap<dataset.bytes{return Err("PHOTO_INSUFFICIENT_DISK");}
 if cache_gib==0{return Err("PHOTO_INSUFFICIENT_MEMORY");}
 let cloud=fused_ply::Policy{max_points:100_000_000,max_bytes:cap.min(8<<30),max_abs_coordinate:1e7};
 let gpu=cuda_candidate::Policy{image_id,gpu_uuid,host_bytes:budget.host_bytes,threads:budget.threads,timeout:std::time::Duration::from_secs(12*3600),max_input_bytes:cap,cloud};
 let surface=cloud_dsm::Policy{cloud,min_points:1,min_coverage:grid.min_coverage,max_work_bytes:budget.host_bytes/2,min_z:-10000.,max_z:10000.};
 let g=ortho::Grid{origin_x:grid.origin_x,origin_y:grid.origin_y,gsd:grid.gsd,width:grid.width,height:grid.height};
 let previews=project.join("photogrammetry-preview");let dense=project.join("photogrammetry-dense");
 for p in [&previews,&dense]{fs::create_dir_all(p).map_err(|_|"STORAGE_UNAVAILABLE")?;if !fs::symlink_metadata(p).map_err(|_|"STORAGE_UNAVAILABLE")?.file_type().is_dir(){return Err("INVALID_PHOTO_ROOT");}}
 ensure_preview_capacity(&previews)?;
 if fs::read_dir(&dense).map_err(|_|"STORAGE_UNAVAILABLE")?.take(4).count()>=4{return Err("PHOTO_RECONSTRUCTION_LIMIT");}
 let kept=dense.join(id.to_string());if kept.exists(){return Err("PHOTO_JOB_EXISTS");}
 // shortcut: dropping this also removes the staging of a container that survived `podman rm`; reconcile orphans before retaining it.
 let temp=tempfile::Builder::new().prefix(".dense-").tempdir_in(&dense).map_err(|_|"STORAGE_UNAVAILABLE")?;
 let work=temp.path().join("job");fs::create_dir(&work).map_err(|_|"STORAGE_UNAVAILABLE")?;
 let stage=tempfile::Builder::new().prefix(".dense-preview-").tempdir_in(&previews).map_err(|_|"STORAGE_UNAVAILABLE")?;
 let output=stage.path().join("result");
 if job.cancel.load(Ordering::Acquire)||h.generation(handle).is_err(){return Err("CANCELLED");}
 let progress=|stage:Stage,n:u64,total:u64|{if h.generation(handle).is_err(){job.cancel.store(true,Ordering::Release);}
 job.phase.store(match stage{Stage::Dense=>1,Stage::Surface=>2,Stage::Render=>3,Stage::Complete=>4,_=>0},Ordering::Release);
 job.completed.store(n,Ordering::Release);job.total_files.store(total,Ordering::Release);};
 let failed=|e:flight::Error|if job.cancel.load(Ordering::Acquire){"CANCELLED"}else{eprintln!("photo dense failed: {e:?}");flight_code(&e,"PHOTO_DENSE_FAILED")};
 let base=|cloud_sha256:String,cloud_path:&std::path::Path,points:u64,dsm_sha256:String|->Result<DenseReceipt,&'static str>{Ok(DenseReceipt{job_id:id,alignment_id,optimized_id,
 georef_sha256:None,cloud_offset:None,cameras_sha256:None,model_sha256:model_sha256.clone(),epsg,vertical_datum:vertical_datum.clone(),grid:grid.clone(),cloud_sha256,
 cloud_bytes:fs::metadata(cloud_path).map_err(|_|"INVALID_CLOUD")?.len(),points,dsm_sha256})};
 let(product,mosaic)=match(&aligned,&run){
 (Some(aligned),_)=>{
 let q=while_open(&h,handle,&job.cancel,||flight::reconstruct_dense(&f,aligned,&work.join("worker"),&work.join("dem.raw"),&output,g,&gpu,8,cache_gib,surface,&job.cancel,progress)).map_err(failed)?;
 let cloud_path=work.join("worker/dense/fused.ply");
 let cloud_sha256=flight::cloud_fingerprint(&cloud_path,cloud.max_bytes,&job.cancel).map_err(|_|"INVALID_CLOUD")?;
 (base(cloud_sha256,&cloud_path,q.cloud.count,q.dsm.receipt.sha256.clone())?,q.mosaic)}
 (None,Some(o))=>{
 // The cloud is stored in the product CRS relative to a whole-metre origin, beside the worker.
 let cloud_path=work.join("cloud.ply");
 let q=while_open(&h,handle,&job.cancel,||flight::reconstruct_dense_optimized(&f,&o.text,&o.ground,&work.join("worker"),&cloud_path,&work.join("dem.raw"),&output,g,&gpu,8,cache_gib,surface,&job.cancel,progress)).map_err(failed)?;
 // Nothing reads the ENU worker cloud or its depth maps again; failing to remove them only costs disk.
 let _=fs::remove_dir_all(work.join("worker"));
 let product=DenseReceipt{georef_sha256:Some(o.georef_sha256.clone()),cloud_offset:Some(q.alignment.offset),cameras_sha256:Some(q.cameras_sha256.clone()),..base(q.sha256.clone(),&cloud_path,q.converted.count,q.dsm.sha256.clone())?};
 (product,q.mosaic)}
 _=>return Err("INVALID_PHOTO_RECEIPT"),
 };
 if job.cancel.load(Ordering::Acquire)||h.generation(handle).is_err(){return Err("CANCELLED");}
 write_new(&work.join("product.json"),&serde_json::to_vec(&product).map_err(|_|"INVALID_PHOTO_RECEIPT")?)?;
 let receipt=RenderReceipt{job_id:id,result:prepared_render::Receipt{revision:mosaic.revision,tiles:mosaic.tiles,pixels:mosaic.pixels,covered:mosaic.covered,written_bytes:mosaic.written_bytes,epsg}};
 write_new(&output.join("preview.json"),&serde_json::to_vec(&receipt).map_err(|_|"INVALID_PHOTO_RECEIPT")?)?;
 let dest=previews.join(id.to_string());if dest.exists()||kept.exists(){return Err("PHOTO_JOB_EXISTS");}
 fs::rename(&work,&kept).map_err(|_|"STORAGE_UNAVAILABLE")?;
 if fs::rename(output,dest).is_err(){let _=fs::remove_dir_all(&kept);return Err("STORAGE_UNAVAILABLE");}
 Ok(receipt)
 }
 }).await
}
#[derive(Clone,Serialize,serde::Deserialize)]#[serde(deny_unknown_fields)]
pub struct DenseReceipt{pub job_id:Uuid,pub alignment_id:Option<Uuid>,
 /// SPEC 100: the "Tối ưu camera" run, the SHA-256 of its georef.json, the
 /// whole-metre origin that `cloud.ply` (product CRS) is stored relative to and
 /// the digest of the run's cameras (`flight::text_views`) the cloud was made with.
 #[serde(default)]pub optimized_id:Option<Uuid>,#[serde(default)]pub georef_sha256:Option<String>,#[serde(default)]pub cloud_offset:Option<[f64;3]>,
 #[serde(default)]pub cameras_sha256:Option<String>,
 pub model_sha256:String,pub epsg:u16,pub vertical_datum:String,pub grid:DenseGrid,pub cloud_sha256:String,pub cloud_bytes:u64,pub points:u64,pub dsm_sha256:String}
/// The dense cloud of a receipt: the worker's local-frame cloud, or the product-CRS cloud of an optimized run.
pub(crate) fn cloud_path(root:&std::path::Path,p:&DenseReceipt)->PathBuf{if p.optimized_id.is_some(){root.join("cloud.ply")}else{root.join("worker/dense/fused.ply")}}
fn dense_root(project:&std::path::Path,id:Uuid)->Result<PathBuf,&'static str>{
 let base=project.join("photogrammetry-dense");let root=base.join(id.to_string());
 for p in [&base,&root]{if !fs::symlink_metadata(p).map_err(|_|"INVALID_PHOTO_ROOT")?.file_type().is_dir(){return Err("INVALID_PHOTO_ROOT");}}Ok(root)
}
fn product(project:&std::path::Path,id:Uuid)->Result<(PathBuf,DenseReceipt),&'static str>{
 let root=dense_root(project,id)?;
 let p:DenseReceipt=read_json(&root.join("product.json"),65536)?;
 let optimized=p.optimized_id.is_some();
 if p.job_id!=id||p.cloud_bytes==0||p.cloud_bytes>8<<30||p.points==0||p.points>100_000_000||
 u64::from(p.grid.width)*u64::from(p.grid.height)>16_000_000||p.grid.width==0||p.grid.height==0||
 optimized==p.alignment_id.is_some()||optimized!=p.georef_sha256.is_some()||optimized!=p.cloud_offset.is_some()||optimized!=p.cameras_sha256.is_some()||
 p.cloud_offset.is_some_and(|o|!o.iter().all(|v|v.is_finite())){return Err("INVALID_PHOTO_RECEIPT");}
 // A dense receipt is usable only after its map preview was published.
 let preview=project.join("photogrammetry-preview").join(id.to_string()).join("preview.json");
 if !fs::symlink_metadata(&preview).map_err(|_|"INVALID_PREVIEW")?.file_type().is_file(){return Err("INVALID_PREVIEW");}
 Ok((root,p))
}
#[tauri::command]
pub async fn desktop_photo_products(window:WebviewWindow,host:State<'_,Host>,handle:Uuid)->Reply<Vec<DenseReceipt>>{
 crate::run(window,host.inner().clone(),move|h|{
 let project=h.photo_project_dir(handle)?;let base=project.join("photogrammetry-dense");
 match fs::symlink_metadata(&base){Err(e)if e.kind()==std::io::ErrorKind::NotFound=>return Ok(vec![]),Ok(m)if m.file_type().is_dir()=>{},_=>return Err("INVALID_PHOTO_ROOT")}
 let mut out=Vec::new();
 for(i,e)in fs::read_dir(base).map_err(|_|"STORAGE_UNAVAILABLE")?.enumerate(){
 if i>=32{return Err("PHOTO_RECONSTRUCTION_LIMIT");}
 let e=e.map_err(|_|"STORAGE_UNAVAILABLE")?;let Some(id)=e.file_name().to_str().and_then(|n|Uuid::parse_str(n).ok())else{continue;};
 if e.path().join("product.json").is_file(){if let Ok((_,p))=product(&project,id){out.push(p);}}
 }Ok(out)
 }).await
}
/// Native folder picker, fresh directory, no overwrite. PLY remains in
/// reconstruction coordinates; raster uses declared horizontal EPSG and Z datum.
#[tauri::command]
pub async fn desktop_photo_export_products(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,id:Uuid,product_id:Uuid,dtm:bool,tiles:bool)->Reply<Option<String>>{
 let app=window.app_handle().clone();
 crate::run(window,host.inner().clone(),move|h|{
 use ovg_processing::photogrammetry::{flight,cloud_dsm,fused_ply,pmf,ortho,geotiff};
 let project=h.photo_project_dir(handle)?;let guard=acquire(handle,id,JobKind::Product)?;let job=&guard.0;
 let(root,p)=product(&project,product_id)?;
 let Some(folder)=app.dialog().file().blocking_pick_folder()else{return Ok(None);};
 let parent=folder.into_path().map_err(|_|"INVALID_EXPORT")?.canonicalize().map_err(|_|"INVALID_EXPORT")?;
 let dest=parent.join(format!("OpenVietGIS-{}",product_id));
 if dest.exists()||parent.starts_with(project.canonicalize().map_err(|_|"INVALID_EXPORT")?){return Err("INVALID_EXPORT");}
 let stage=tempfile::Builder::new().prefix(".photo-export-").tempdir_in(&parent).map_err(|_|"STORAGE_UNAVAILABLE")?;
 let stop=||job.cancel.load(Ordering::Acquire)||h.generation(handle).is_err();
 let g=ortho::Grid{origin_x:p.grid.origin_x,origin_y:p.grid.origin_y,gsd:p.grid.gsd,width:p.grid.width,height:p.grid.height};
 let n=u64::from(g.width)*u64::from(g.height);
 let read_z=|path:&std::path::Path,sha:&str|->Result<Vec<f32>,&'static str>{
 if flight::cloud_fingerprint(path,n*4,&job.cancel).map_err(|_|"INVALID_SURFACE")?!=sha{return Err("INVALID_SURFACE");}
 let b=fs::read(path).map_err(|_|"INVALID_SURFACE")?;
 if b.len()as u64!=n*4||stop(){return Err("INVALID_SURFACE");}
 Ok(b.chunks_exact(4).map(|q|f32::from_le_bytes(q.try_into().unwrap())).collect())
 };
 let z=read_z(&root.join("dem.raw"),&p.dsm_sha256)?;
 let tif=geotiff::elevation(g,p.epsg,&z,128<<20).map_err(|_|"INVALID_SURFACE")?;
 write_new(&stage.path().join("DSM.tif"),&tif)?;drop(tif);
 if tiles{
 if p.vertical_datum!="WGS84 ellipsoidal"||n>1_000_000{return Err("TILESET_REQUIRES_ELLIPSOIDAL_HEIGHT_AND_MAX_1M_PIXELS");}
 let m=ovg_processing::photogrammetry::mesh::terrain(g,&z,0.,1_000_000,2_000_000,10.).map_err(|_|"INVALID_MESH")?;
 let (leaf,glb)=ovg_processing::photogrammetry::tileset::terrain_leaf(&m,p.epsg,128<<20).map_err(|_|"INVALID_MESH")?;
 let content=stage.path().join("content");fs::create_dir(&content).map_err(|_|"STORAGE_UNAVAILABLE")?;
 write_new(&content.join(format!("{}.glb",leaf.sha256)),&glb)?;
 let manifest=ovg_processing::photogrammetry::tileset::build(&[leaf],8192).map_err(|_|"INVALID_MESH")?;
 write_new(&stage.path().join("tileset.json"),&manifest)?;
 }drop(z);
 if dtm{
 // An optimized run's cloud is already in the product CRS, relative to `cloud_offset` (SPEC 100).
 let alignment=match(p.alignment_id,p.cloud_offset){
 (None,Some(offset))=>ovg_processing::photogrammetry::colmap_model::Alignment::translation(offset),
 (Some(aid),None)=>{
 let aroot=alignment_path(&project,aid)?;
 let a:AlignmentReceipt=read_json(&aroot.join("receipt.json"),ALIGNMENT_RECEIPT_LIMIT)?;
 let q:GcpFile=read_json(&aroot.join("gcp.json"),2<<20)?;
 if a.job_id!=aid||a.model_sha256!=p.model_sha256||q.epsg!=p.epsg||q.vertical_datum!=p.vertical_datum{return Err("PHOTO_MODEL_MISMATCH");}
 let sparse=sparse_receipt(&project,a.sparse_id)?;
 qualify_gcp(&project.join("photogrammetry-reconstruction").join(a.sparse_id.to_string()),&sparse,&q,&job.cancel)?.transform()}
 _=>return Err("INVALID_PHOTO_RECEIPT"),
 };
 let raw=stage.path().join("dtm.raw");
 let cloud=fused_ply::Policy{max_points:100_000_000,max_bytes:p.cloud_bytes,max_abs_coordinate:1e7};
 let r=flight::verified_cloud_dtm(alignment,&cloud_path(&root,&p),&p.cloud_sha256,g,
 cloud_dsm::Policy{cloud,min_points:1,min_coverage:0.01,max_work_bytes:768<<20,min_z:-10000.,max_z:10000.},
 pmf::Policy{max_radius:8,initial_threshold_m:0.2,slope:0.2,max_threshold_m:2.,max_work_bytes:768<<20,max_cell_passes:n*16},&raw,&job.cancel).map_err(|_|"DTM_INSUFFICIENT_SUPPORT")?;
 let z=read_z(&raw,&r.sha256)?;write_new(&stage.path().join("DTM.tif"),&geotiff::elevation(g,p.epsg,&z,128<<20).map_err(|_|"INVALID_SURFACE")?)?;
 fs::remove_file(raw).map_err(|_|"STORAGE_UNAVAILABLE")?;
 }
 let optimized=p.optimized_id.is_some();
 let frame=if optimized{"product CRS"}else{"local reconstruction"};
 let meta=serde_json::json!({"product":p,"dtm_candidate":dtm,"terrain_tiles_candidate":tiles,"horizontal_crs_only":true,"vertical_datum_user_declared":!optimized,"point_cloud_frame":frame,"nodata":"NaN"});
 write_new(&stage.path().join("metadata.json"),&serde_json::to_vec_pretty(&meta).map_err(|_|"INVALID_PHOTO_RECEIPT")?)?;
 if stop()||dest.exists(){return Err("CANCELLED");}
 fs::rename(stage.path(),&dest).map_err(|_|"STORAGE_UNAVAILABLE")?;
 Ok(Some(dest.file_name().unwrap_or_default().to_string_lossy().into_owned()))
 }).await
}
#[derive(Serialize)]pub struct CameraInfo{pub id:u32,pub name:String,pub width:u32,pub height:u32}
#[tauri::command]
pub async fn desktop_photo_cameras(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,sparse_id:Uuid)->Reply<Vec<CameraInfo>>{
 crate::run(window,host.inner().clone(),move|h|{
 let project=h.photo_project_dir(handle)?;let q=sparse_receipt(&project,sparse_id)?;
 let model=ovg_processing::photogrammetry::flight::reopen_model(&project.join("photogrammetry-reconstruction").join(sparse_id.to_string()),&q.model_sha256,q.registered,&AtomicBool::new(false)).map_err(|_|"PHOTO_MODEL_REOPEN_FAILED")?;
 h.generation(handle)?;
 Ok(model.views.into_iter().map(|v|CameraInfo{id:v.id,name:v.name,width:v.width,height:v.height}).collect())
 }).await
}
#[tauri::command]
pub async fn desktop_photo_camera_image(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,sparse_id:Uuid,view_id:u32)->Reply<tauri::ipc::Response>{
 let bytes=crate::run(window,host.inner().clone(),move|h|{
 let project=h.photo_project_dir(handle)?;let q=sparse_receipt(&project,sparse_id)?;
 let model=ovg_processing::photogrammetry::flight::reopen_model(&project.join("photogrammetry-reconstruction").join(sparse_id.to_string()),&q.model_sha256,q.registered,&AtomicBool::new(false)).map_err(|_|"PHOTO_MODEL_REOPEN_FAILED")?;
 let v=model.views.iter().find(|v|v.id==view_id).ok_or("INVALID_CAMERA")?;
 let path=model.images.join(&v.name);let m=fs::symlink_metadata(&path).map_err(|_|"INVALID_CAMERA")?;
 if !m.file_type().is_file()||m.len()==0||m.len()>32<<20||u64::from(v.width)*u64::from(v.height)>32_000_000{return Err("RESOURCE_LIMIT");}
 let mut b=Vec::new();File::open(path).map_err(|_|"INVALID_CAMERA")?.take((32<<20)+1).read_to_end(&mut b).map_err(|_|"INVALID_CAMERA")?;
 if b.len()as u64!=m.len(){return Err("INVALID_CAMERA");}
 let dimensions=images::jpeg_dimensions(&b,images::Limits{max_header_bytes:1<<20,max_side:8192,max_pixels:32_000_000}).map_err(|_|"INVALID_CAMERA")?;
 if dimensions.width!=v.width||dimensions.height!=v.height{return Err("INVALID_CAMERA");}
 h.generation(handle)?;Ok(b)
 }).await?;
 Ok(tauri::ipc::Response::new(bytes))
}
#[derive(Serialize)]pub struct CloudPreview{pub frame:String,pub points:Vec<[f64;6]>,pub total:u64}
#[tauri::command]
pub async fn desktop_photo_cloud_preview(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,product_id:Uuid)->Reply<CloudPreview>{
 crate::run(window,host.inner().clone(),move|h|{
 use ovg_processing::photogrammetry::{flight,fused_ply};
 let project=h.photo_project_dir(handle)?;let(root,p)=product(&project,product_id)?;
 let path=cloud_path(&root,&p);let cancel=AtomicBool::new(false);
 // An optimized run's cloud is shown in the product CRS, its stored offset added back.
 let(frame,o)=match p.cloud_offset{Some(o)=>(format!("EPSG:{}",p.epsg),o),None=>("local reconstruction".to_owned(),[0.;3])};
 if flight::cloud_fingerprint(&path,p.cloud_bytes,&cancel).map_err(|_|"INVALID_CLOUD")?!=p.cloud_sha256{return Err("INVALID_CLOUD");}
 let stride=p.points.div_ceil(20000).max(1);let mut total=0u64;let mut points=Vec::new();
 fused_ply::visit_rgb(File::open(&path).map_err(|_|"INVALID_CLOUD")?,fused_ply::Policy{max_points:p.points,max_bytes:p.cloud_bytes,max_abs_coordinate:1e7},||h.generation(handle).is_err(),|xyz,rgb|{
 if total%stride==0&&points.len()<20000{points.push([xyz[0]+o[0],xyz[1]+o[1],xyz[2]+o[2],f64::from(rgb[0]),f64::from(rgb[1]),f64::from(rgb[2])]);}total+=1;Ok(())
 }).map_err(|_|"INVALID_CLOUD")?;
 if total!=p.points||flight::cloud_fingerprint(&path,p.cloud_bytes,&cancel).map_err(|_|"INVALID_CLOUD")?!=p.cloud_sha256{return Err("INVALID_CLOUD");}
 h.generation(handle)?;Ok(CloudPreview{frame,points,total})
 }).await
}
/// One bounded, offline DSM terrain model, using the same GLB encoder as
/// exported 3D Tiles. The caller cannot provide paths, URLs or arbitrary GLB.
#[tauri::command]
pub async fn desktop_photo_terrain_scene(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,product_id:Uuid)->Reply<tauri::ipc::Response>{
 let bytes=crate::run(window,host.inner().clone(),move|h|{
 use ovg_processing::photogrammetry::{ortho,mesh,tileset};
 use sha2::{Sha256,Digest};
 let project=h.photo_project_dir(handle)?;let(root,p)=product(&project,product_id)?;
 let n=u64::from(p.grid.width)*u64::from(p.grid.height);
 if p.vertical_datum!="WGS84 ellipsoidal"||n>50000||p.grid.width<2||p.grid.height<2{return Err("PHOTO_TERRAIN_SCENE_LIMIT");}
 let path=root.join("dem.raw");
 let meta=fs::symlink_metadata(&path).map_err(|_|"INVALID_SURFACE")?;
 if !meta.file_type().is_file()||meta.len()!=n*4{return Err("INVALID_SURFACE");}
 let mut b=Vec::with_capacity(n as usize*4);File::open(path).map_err(|_|"INVALID_SURFACE")?.take(n*4+1).read_to_end(&mut b).map_err(|_|"INVALID_SURFACE")?;
 if b.len()as u64!=n*4||format!("{:x}",Sha256::digest(&b))!=p.dsm_sha256{return Err("INVALID_SURFACE");}
 let z:Vec<f32>=b.chunks_exact(4).map(|q|f32::from_le_bytes(q.try_into().unwrap())).collect();drop(b);
 let g=ortho::Grid{origin_x:p.grid.origin_x,origin_y:p.grid.origin_y,gsd:p.grid.gsd,width:p.grid.width,height:p.grid.height};
 let m=mesh::terrain(g,&z,0.,50000,100000,10.).map_err(|_|"INVALID_MESH")?;
 let (leaf,glb)=tileset::terrain_leaf(&m,p.epsg,4<<20).map_err(|_|"PHOTO_TERRAIN_SCENE_LIMIT")?;
 // ENU axes define geodetic longitude/latitude; origin is at ellipsoid height zero.
 let lon=leaf.axes[2][1].atan2(leaf.axes[2][0]).to_degrees();
 let lat=leaf.axes[2][2].asin().to_degrees();
 if !lon.is_finite()||!lat.is_finite()||lat.abs()>85.||leaf.bounds.min.iter().chain(leaf.bounds.max.iter()).any(|v|v.abs()>10000.){return Err("PHOTO_TERRAIN_SCENE_LIMIT");}
 let header=serde_json::to_vec(&serde_json::json!({"anchor":[lon,lat,0.],"triangles":m.triangles.len(),"sha256":leaf.sha256})).map_err(|_|"INVALID_MESH")?;
 let mut out=Vec::with_capacity(4+header.len()+glb.len());out.extend((header.len()as u32).to_le_bytes());out.extend(header);out.extend(glb);
 h.generation(handle)?;Ok(out)
 }).await?;
 Ok(tauri::ipc::Response::new(bytes))
}

// Drafts are intentionally not qualified GCP input. Incomplete coordinates
// are represented as null and must be validated by the existing GCP solver.
#[derive(serde::Deserialize,Serialize)]
#[serde(deny_unknown_fields)]
pub struct GcpDraft {
 version:u32, model_sha256:String, epsg:String, datum:String, threshold:String, marks:Vec<DraftMark>,
}
#[derive(serde::Deserialize,Serialize)]
#[serde(deny_unknown_fields)]
struct DraftMark {id:String,role:String,target:[Option<f64>;3],sigma_m:Option<f64>,images:Vec<DraftImage>}
#[derive(serde::Deserialize,Serialize)]
#[serde(deny_unknown_fields)]
struct DraftImage {view_id:u32,pixel:[f64;2],sigma_px:f64}
const MAX_GCP_DRAFT:usize=2*1024*1024;
fn validate_draft(d:&GcpDraft,model:&str)->Result<(),&'static str>{
 if d.version!=1||d.model_sha256!=model||d.epsg.len()>16||d.datum.len()>256||d.threshold.len()>32||d.marks.len()>512{return Err("INVALID_GCP_DRAFT")}
 let mut count=0usize;
 for m in &d.marks{
  if m.id.len()>128||!matches!(m.role.as_str(),"control"|"checkpoint")||m.images.len()>4096||m.target.iter().flatten().any(|x|!x.is_finite())||m.sigma_m.is_some_and(|x|!x.is_finite()){return Err("INVALID_GCP_DRAFT")}
  count=count.checked_add(m.images.len()).ok_or("INVALID_GCP_DRAFT")?;
  if count>16384{return Err("INVALID_GCP_DRAFT")}
  let mut ids=BTreeSet::new();
  for i in &m.images{if !ids.insert(i.view_id)||i.pixel.iter().any(|v|!v.is_finite()||*v<0.||*v>32768.)||!i.sigma_px.is_finite()||i.sigma_px<=0.{return Err("INVALID_GCP_DRAFT")}}
 }
 Ok(())
}
fn draft_path(project:&std::path::Path,id:Uuid)->PathBuf{
 project.join("photogrammetry-reconstruction").join(id.to_string()).join("studio-gcp-draft.json")
}
#[tauri::command]
pub async fn desktop_photo_gcp_draft(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,sparse_id:Uuid)->Reply<Option<GcpDraft>>{
 crate::run(window,host.inner().clone(),move|h|{
 let project=h.photo_project_dir(handle)?;let receipt=sparse_receipt(&project,sparse_id)?;
 let path=draft_path(&project,sparse_id);
 let m=match fs::symlink_metadata(&path){Ok(m)=>m,Err(e)if e.kind()==std::io::ErrorKind::NotFound=>return Ok(None),_=>return Err("INVALID_GCP_DRAFT")};
 if !m.file_type().is_file()||m.len()==0||m.len()>MAX_GCP_DRAFT as u64{return Err("INVALID_GCP_DRAFT")}
 let mut b=Vec::new();File::open(&path).map_err(|_|"INVALID_GCP_DRAFT")?.take(MAX_GCP_DRAFT as u64+1).read_to_end(&mut b).map_err(|_|"INVALID_GCP_DRAFT")?;
 if b.len()as u64!=m.len(){return Err("INVALID_GCP_DRAFT")}
 let d:GcpDraft=serde_json::from_slice(&b).map_err(|_|"INVALID_GCP_DRAFT")?;validate_draft(&d,&receipt.model_sha256)?;h.generation(handle)?;Ok(Some(d))
 }).await
}
#[tauri::command]
pub async fn desktop_photo_save_gcp_draft(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,sparse_id:Uuid,draft:GcpDraft)->Reply<()>{
 crate::run(window,host.inner().clone(),move|h|{
 use std::io::Write;
 let project=h.photo_project_dir(handle)?;let receipt=sparse_receipt(&project,sparse_id)?;
 validate_draft(&draft,&receipt.model_sha256)?;
 let b=serde_json::to_vec(&draft).map_err(|_|"INVALID_GCP_DRAFT")?;
 if b.len()>MAX_GCP_DRAFT{return Err("INVALID_GCP_DRAFT")}
 let path=draft_path(&project,sparse_id);
 match fs::symlink_metadata(&path){Ok(m)if m.file_type().is_file()=>{},Err(e)if e.kind()==std::io::ErrorKind::NotFound=>{},_=>return Err("INVALID_GCP_DRAFT")}
 let mut temp=tempfile::NamedTempFile::new_in(path.parent().ok_or("INVALID_GCP_DRAFT")?).map_err(|_|"STORAGE_UNAVAILABLE")?;
 temp.write_all(&b).map_err(|_|"STORAGE_UNAVAILABLE")?;temp.as_file().sync_all().map_err(|_|"STORAGE_UNAVAILABLE")?;
 h.generation(handle)?;temp.persist(&path).map_err(|_|"STORAGE_UNAVAILABLE")?;Ok(())
 }).await
}
#[cfg(test)]
mod draft_tests {
 use super::*;
 #[test]fn permits_incomplete_marks_but_rejects_wrong_model(){
 let mut d=GcpDraft{version:1,model_sha256:"model".into(),epsg:"32648".into(),datum:"".into(),threshold:"0.1".into(),marks:vec![DraftMark{id:"P1".into(),role:"control".into(),target:[None,Some(5.),None],sigma_m:None,images:vec![]}]};
 assert!(validate_draft(&d,"model").is_ok());assert!(validate_draft(&d,"other").is_err());
 d.marks[0].role="invalid".into();assert!(validate_draft(&d,"model").is_err());
 }
}
// SPEC 098 mount: verified inputs of a textured photo model; the job lives in photo_model.rs.
pub(crate) struct ModelSource{pub grid:ovg_processing::photogrammetry::ortho::Grid,pub z:Vec<f32>,pub epsg:u16,pub vertical_datum:String,pub views:Vec<ovg_processing::photogrammetry::model_texture::View>,pub images:Vec<PathBuf>}
pub(crate) fn model_source(project:&std::path::Path,product_id:Uuid,cancel:&AtomicBool)->Result<ModelSource,&'static str>{
 use ovg_processing::photogrammetry::{flight,model3d,ortho};
 use sha2::{Sha256,Digest};
 let(root,p)=product(project,product_id)?;
 // shortcut: textured models place cameras by a similarity, so an optimized run (SPEC 100) is refused until model3d takes ortho::Ground.
 let aid=p.alignment_id.ok_or("PHOTO_MODEL_REQUIRES_GCP_ALIGNMENT")?;
 let n=u64::from(p.grid.width)*u64::from(p.grid.height);
 let path=root.join("dem.raw");let meta=fs::symlink_metadata(&path).map_err(|_|"INVALID_SURFACE")?;
 if !meta.file_type().is_file()||meta.len()!=n*4{return Err("INVALID_SURFACE");}
 let mut b=Vec::with_capacity(n as usize*4);File::open(path).map_err(|_|"INVALID_SURFACE")?.take(n*4+1).read_to_end(&mut b).map_err(|_|"INVALID_SURFACE")?;
 if b.len()as u64!=n*4||format!("{:x}",Sha256::digest(&b))!=p.dsm_sha256{return Err("INVALID_SURFACE");}
 let z=b.chunks_exact(4).map(|q|f32::from_le_bytes([q[0],q[1],q[2],q[3]])).collect();drop(b);
 let aroot=alignment_path(project,aid)?;
 let a:AlignmentReceipt=read_json(&aroot.join("receipt.json"),ALIGNMENT_RECEIPT_LIMIT)?;
 let q:GcpFile=read_json(&aroot.join("gcp.json"),2<<20)?;
 if a.job_id!=aid||a.model_sha256!=p.model_sha256||q.epsg!=p.epsg||q.vertical_datum!=p.vertical_datum{return Err("PHOTO_MODEL_MISMATCH");}
 let sparse=sparse_receipt(project,a.sparse_id)?;
 let sroot=project.join("photogrammetry-reconstruction").join(a.sparse_id.to_string());
 let aligned=qualify_gcp(&sroot,&sparse,&q,cancel)?;
 let model=flight::reopen_model(&sroot,&sparse.model_sha256,sparse.registered,cancel).map_err(|_|"PHOTO_MODEL_REOPEN_FAILED")?;
 let(views,images)=model3d::cameras(&aligned,&model).map_err(|_|"PHOTO_MODEL_REOPEN_FAILED")?;
 let grid=ortho::Grid{origin_x:p.grid.origin_x,origin_y:p.grid.origin_y,gsd:p.grid.gsd,width:p.grid.width,height:p.grid.height};
 Ok(ModelSource{grid,z,epsg:p.epsg,vertical_datum:p.vertical_datum,views,images})
}
/// A model job must not start beside a photo job: both can need gigabytes of RAM.
fn slot_taken()->bool{active().lock().map_or(true,|s|s.is_some())}
pub(crate) fn job_running()->bool{slot_taken()||georef::running()}
#[path="photo_georef.rs"]
pub(crate) mod georef;
