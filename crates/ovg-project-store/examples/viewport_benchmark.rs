//! Deterministic, opt-in store-only workload. Does not certify renderer FPS,
//! OS-cold cache, browser parity, F3/F4/F6 or reference hardware.
use ovg_project_store::{Store,Image,bulk_import::BulkRow};
use sha2::{Sha256,Digest};
use std::{sync::atomic::AtomicBool,time::Instant};
use uuid::Uuid;
fn percentile(samples:&mut [f64],p:f64)->f64{
 samples.sort_by(f64::total_cmp);samples[((samples.len()as f64*p).ceil()as usize).saturating_sub(1).min(samples.len()-1)]
}
fn ms(t:Instant)->f64{t.elapsed().as_secs_f64()*1000.}
fn main(){
 let n=std::env::args().nth(1).map(|v|v.parse::<u64>().expect("rows")).unwrap_or(100_000);
 assert!((1..=1_000_000).contains(&n),"1..=1m rows; F3 requires a separately qualified storage budget");
 let d=tempfile::tempdir().unwrap();let path=d.path().join("viewport.sqlite");
 let s=Store::create(&path).unwrap();let cancel=AtomicBool::new(false);
 let mut rev=0;let mut layers=Vec::new();let mut digest=Sha256::new();let start=Instant::now();
 for base in (0..n).step_by(100_000){
  let index=base/100_000;let layer=Uuid::from_u128(100+index as u128);layers.push(layer);
  let rows=(base..(base+100_000).min(n)).map(|i|{
   let j=i%100_000;let x=106.+(j%1000)as f64*0.00001;let y=11.+(j/1000)as f64*0.00001;
   let (kind,xy)=match i%3{0=>("point",vec![x,y]),1=>("line",vec![x,y,x+0.000003,y+0.000002]),_=>("polygon",vec![x,y,x+0.000003,y,x+0.000003,y+0.000003,x,y+0.000003])};
   Ok(BulkRow{id:Uuid::from_u128(i as u128+10000),image:Image{wkb:ovg_mobile_engine::edit::draft(kind,&xy).unwrap(),attributes:serde_json::json!({"sequence":i,"class":kind,"block":j/1000,"name":format!("Feature-{i:07}"),"quality":i%7})}})
  });
  let r=s.import_layer_stream(Uuid::from_u128(1000+index as u128),layer,&format!("fixture-{index}"),rev,rows,&cancel).unwrap();
  rev=r.revision;digest.update(r.digest.as_bytes());
 }
 let ingest=ms(start);s.checkpoint().unwrap();assert_eq!(s.report().unwrap().features,n);assert!(s.integrity().unwrap());drop(s);
 let size=std::fs::metadata(&path).unwrap().len();let open=Instant::now();let s=Store::reopen(&path).unwrap();let reopen=ms(open);
 let query=|i:usize|{
  let x=106.+(i%30)as f64*0.0002;
  let t=Instant::now();let mut count=0;let mut bytes=0;
  for layer in &layers{
   let p=s.query(*layer,[x,11.,x+0.00005,11.00005],0,200,rev).unwrap();
   count+=p.rows.len();bytes+=p.rows.iter().map(|r|r.image.wkb.len()+r.image.attributes.to_string().len()).sum::<usize>();
  }
  (ms(t),count,bytes)
 };
 let first=query(0);
 for i in 0..10{let _=query(i);}
 let mut timings=Vec::new();let mut returned=0;let mut payload=0;
 for i in 0..60{let (t,r,b)=query(i);timings.push(t);returned+=r;payload+=b;}
 let p50=percentile(&mut timings,0.50);let p95=percentile(&mut timings,0.95);let p99=percentile(&mut timings,0.99);
 assert!(s.query(layers[0],[106.,11.,106.001,11.001],0,200,rev-1).is_err());
 let rss=std::fs::read_to_string("/proc/self/status").ok().and_then(|v|v.lines().find_map(|l|l.strip_prefix("VmHWM:").map(str::trim).map(str::to_owned)));
 println!("{}",serde_json::json!({"fixture":"mixed_xy_grid_v1","fixture_sha256":format!("{:x}",digest.finalize()),"rows":n,"layers":layers.len(),"revision":rev,"sqlite_bytes":size,"ingest_ms":ingest,"reopen_ms":reopen,"first_query_after_reopen_ms":first.0,"warm_p50_ms":p50,"warm_p95_ms":p95,"warm_p99_ms":p99,"samples":60,"total_rows":returned,"canonical_payload_bytes":payload,"peak_process_rss":rss,"os":std::env::consts::OS,"arch":std::env::consts::ARCH,"profile":if cfg!(debug_assertions){"debug"}else{"release"},"limitations":"store query only; first query after reopen is not OS-cold; no GPU/IPC/FPS/browser parity"}));
}
