//! Experimental offline training provider ABI. No bundled trainer image.
//! A separately qualified local OCI image must implement /opt/ovg/train-gaussian.
//! Host owns immutable dataset provenance, actual disk/VRAM isolation and pack licensing.
use super::gaussian;
use sha2::{Digest,Sha256};
use std::{fs::{self,File},io::Read,path::Path,time::Duration};
#[derive(Debug)]pub enum Error{Invalid,Limit,Unsupported,Cancelled,Timeout,Failed,Io(std::io::Error),Ply(gaussian::Error)}
impl From<std::io::Error> for Error{fn from(e:std::io::Error)->Self{Self::Io(e)}}
#[derive(Debug,Clone)]pub struct Policy{
 pub image_id:String,pub gpu_uuid:String,pub host_bytes:u64,pub threads:u16,pub timeout:Duration,
 pub iterations:u32,pub max_gaussians:u32,pub sh_degree:u8,pub max_dataset_bytes:u64,pub output:gaussian::Policy,
}
#[derive(Debug)]pub struct Receipt{pub dataset_sha256:String,pub provider_image:String,pub ply_sha256:String,pub summary:gaussian::Summary}
fn valid(p:&Policy)->bool{
 p.image_id.strip_prefix("sha256:").is_some_and(super::digest)&&
 p.gpu_uuid.strip_prefix("GPU-").is_some_and(|s|s.len()==36&&s.bytes().enumerate().all(|(i,b)|if [8,13,18,23].contains(&i){b==b'-'}else{b.is_ascii_hexdigit()}))&&
 p.host_bytes>=2<<30&&p.threads>0&&p.threads<=32&&!p.timeout.is_zero()&&p.timeout<=Duration::from_secs(86400)&&
 (100..=100000).contains(&p.iterations)&&p.max_gaussians>0&&u64::from(p.max_gaussians)<=p.output.max_points&&p.sh_degree<=3&&
 p.max_dataset_bytes>0&&p.max_dataset_bytes<=64<<30
}
fn digest(path:&Path,max:u64,stop:&mut impl FnMut()->bool)->Result<String,Error>{
 let m=fs::symlink_metadata(path)?;if !m.file_type().is_file()||m.len()==0||m.len()>max{return Err(Error::Limit);}
 let mut f=File::open(path)?;let mut h=Sha256::new();let mut b=[0u8;65536];let mut n=0u64;
 loop{if stop(){return Err(Error::Cancelled);}let k=f.read(&mut b)?;if k==0{break;}n+=k as u64;if n>m.len(){return Err(Error::Invalid);}h.update(&b[..k]);}
 if n!=m.len(){return Err(Error::Invalid);}Ok(format!("{:x}",h.finalize()))
}
/// Verify a host-issued list of flat files. The dataset manifest is not itself
/// proof of camera accuracy. No arbitrary file paths or unlisted inputs.
#[derive(serde::Deserialize)]#[serde(deny_unknown_fields)]
struct Input{version:u32,files:std::collections::BTreeMap<String,String>}
fn verify(root:&Path,expected:&str,p:&Policy,stop:&mut impl FnMut()->bool)->Result<(),Error>{
 let manifest=root.join("dataset.json");
 if digest(&manifest,2<<20,stop)?!=expected{return Err(Error::Invalid);}
 let mut b=Vec::new();File::open(&manifest)?.take((2<<20)+1).read_to_end(&mut b)?;
 if super::disk_store::hash(&b)!=expected{return Err(Error::Invalid);}
 let v:Input=serde_json::from_slice(&b).map_err(|_|Error::Invalid)?;
 if v.version!=1||v.files.len()<3||v.files.len()>4096||!v.files.contains_key("cameras.json")||!v.files.contains_key("seed.ply"){return Err(Error::Invalid);}
 let mut total=0u64;let mut count=0usize;
 for e in fs::read_dir(root)?{
 let e=e?;let name=e.file_name().into_string().map_err(|_|Error::Invalid)?;
 if !e.file_type()?.is_file(){return Err(Error::Invalid);}
 if name=="dataset.json"{continue;}
 if !super::colmap_model::safe_name(&name)||!(name=="cameras.json"||name=="seed.ply"||name.ends_with(".jpg")){return Err(Error::Invalid);}
 let sha=v.files.get(&name).ok_or(Error::Invalid)?;
 if !super::digest(sha){return Err(Error::Invalid);}
 let len=e.metadata()?.len();total=total.checked_add(len).ok_or(Error::Limit)?;
 if total>p.max_dataset_bytes||digest(&e.path(),len,stop)?!=*sha{return Err(Error::Invalid);}
 count+=1;
 }
 if count!=v.files.len(){return Err(Error::Invalid);}Ok(())
}
/// Execute only a qualified ABI implementation, offline, with fixed arguments.
/// No automatic image pull or fallback. Output PLY is verified, not quality certified.
pub fn run(input:&Path,output:&Path,expected_dataset:&str,p:&Policy,mut stop:impl FnMut()->bool)->Result<Receipt,Error>{
 if !valid(p)||!super::digest(expected_dataset)||!input.is_absolute()||!output.is_absolute()||output.exists(){return Err(Error::Invalid);}
 #[cfg(not(target_os="linux"))]{let _=&mut stop;Err(Error::Unsupported)}
 #[cfg(target_os="linux")]{
 use std::{process::{Command,Stdio},time::Instant};
 if !Path::new("/usr/bin/podman").is_file(){return Err(Error::Unsupported);}
 let input=input.canonicalize()?;
 let parent=output.parent().ok_or(Error::Invalid)?.canonicalize()?;
 let output=parent.join(output.file_name().ok_or(Error::Invalid)?);
 if output.starts_with(&input)||input.starts_with(&output)||[&input,&output].iter().any(|v|v.to_str().is_none_or(|s|s.contains([',',':','\n','\r']))){return Err(Error::Invalid);}
 verify(&input,expected_dataset,p,&mut stop)?;
 fs::create_dir(&output)?;
 let name=format!("ovg-gs-{}",uuid::Uuid::new_v4());
 let mut cmd=Command::new("/usr/bin/podman");
 cmd.args(["run","--rm","--pull=never","--network=none","--cap-drop=all","--security-opt=no-new-privileges","--read-only","--userns=keep-id","--pids-limit=512","--name"]).arg(&name)
 .arg(format!("--memory={}",p.host_bytes)).arg(format!("--memory-swap={}",p.host_bytes))
 .arg(format!("--cpus={}",p.threads)).arg(format!("--timeout={}",p.timeout.as_secs().max(1)))
 .arg(format!("--device=nvidia.com/gpu={}",p.gpu_uuid))
 .arg("--mount").arg(format!("type=bind,src={},destination=/input,ro",input.display()))
 .arg("--mount").arg(format!("type=bind,src={},destination=/output",output.display()))
 .args(["--entrypoint=/opt/ovg/train-gaussian"]).arg(&p.image_id)
 .args(["--dataset","/input/dataset.json","--output","/output/model.ply","--iterations"]).arg(p.iterations.to_string())
 .arg("--max-gaussians").arg(p.max_gaussians.to_string()).arg("--sh-degree").arg(p.sh_degree.to_string())
 .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
 let started=Instant::now();let mut child=cmd.spawn()?;
 let result=loop{
 match child.try_wait(){Ok(Some(v))=>break if v.success(){Ok(())}else{Err(Error::Failed)},Ok(None)=>{},Err(e)=>break Err(Error::Io(e))}
 if stop(){break Err(Error::Cancelled);}if started.elapsed()>=p.timeout{break Err(Error::Timeout);}
 std::thread::sleep(Duration::from_millis(50));
 };
 if result.is_err(){
 let _=child.kill();let _=child.wait();
 if let Ok(mut c)=Command::new("/usr/bin/podman").args(["rm","-f",&name]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn(){
 let t=Instant::now();loop{if c.try_wait().is_ok_and(|v|v.is_some()){break;}
 if t.elapsed()>=Duration::from_secs(10){let _=c.kill();let _=c.wait();break;}std::thread::sleep(Duration::from_millis(50));}
 }
 }
 result?;
 verify(&input,expected_dataset,p,&mut stop)?;
 let ply=output.join("model.ply");let sha=digest(&ply,p.output.max_bytes,&mut stop)?;
 let summary=gaussian::visit(File::open(&ply)?,p.output,&mut stop,|_|Ok(())).map_err(Error::Ply)?;
 if summary.count>u64::from(p.max_gaussians)||summary.degree!=p.sh_degree||digest(&ply,p.output.max_bytes,&mut stop)?!=sha{return Err(Error::Invalid);}
 Ok(Receipt{dataset_sha256:expected_dataset.into(),provider_image:p.image_id.clone(),ply_sha256:sha,summary})
 }
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn requires_pinned_image_and_physical_gpu(){
 let mut p=Policy{image_id:format!("sha256:{}","a".repeat(64)),gpu_uuid:"GPU-12345678-1234-1234-1234-123456789abc".into(),host_bytes:4<<30,threads:4,timeout:Duration::from_secs(60),iterations:1000,max_gaussians:100,sh_degree:0,max_dataset_bytes:1<<30,output:gaussian::Policy{max_points:100,max_bytes:1<<20,max_abs_coordinate:100.,max_scale:10.,max_abs_sh:100.}};
 assert!(valid(&p));p.image_id="trainer:latest".into();assert!(!valid(&p));p.image_id=format!("sha256:{}","a".repeat(64));p.gpu_uuid="all".into();assert!(!valid(&p));
 }
}
