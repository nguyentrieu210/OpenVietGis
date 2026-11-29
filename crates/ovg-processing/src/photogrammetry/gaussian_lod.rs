//! Bounded DC-only Gaussian octree package. Parent content is a deterministic
//! representative subset, not optimized or opacity-compensated neural LOD.
//! Trusted host stages a fresh private package and publishes only on success.
use super::{gaussian::Splat,disk_store};
use serde::{Serialize,Deserialize};
use std::{fs,path::Path};
const RECORD:usize=112;
#[derive(Debug)]pub enum Error{Invalid,Limit,Cancelled,Store(disk_store::Error),Io(std::io::Error)}
impl From<std::io::Error> for Error{fn from(e:std::io::Error)->Self{Self::Io(e)}}
#[derive(Debug,Clone,Copy)]pub struct Policy{pub leaf_points:usize,pub coarse_points:usize,pub max_depth:u8,pub max_nodes:usize,pub max_work_bytes:u64,pub max_output_bytes:u64}
#[derive(Debug,Clone,Serialize,Deserialize)]#[serde(deny_unknown_fields)]
pub struct Node{pub min:[f64;3],pub max:[f64;3],pub count:u64,pub points:u32,pub sha256:String,pub bytes:u64,pub children:Vec<u32>}
#[derive(Debug,Clone,Serialize,Deserialize)]#[serde(deny_unknown_fields)]
pub struct Manifest{pub version:u32,pub model_sha256:String,pub nodes:Vec<Node>}
fn valid(s:&Splat)->bool{
 s.center.iter().chain(s.scale.iter()).chain(s.rotation_wxyz.iter()).chain(s.dc.iter()).all(|v|v.is_finite())&&
 s.scale.iter().all(|v|*v>0.)&&s.opacity.is_finite()&&(0. ..=1.).contains(&s.opacity)&&
 (s.rotation_wxyz.iter().map(|v|v*v).sum::<f64>()-1.).abs()<1e-6
}
fn encode(s:&Splat,b:&mut Vec<u8>){
 for v in s.center.into_iter().chain(s.scale).chain(s.rotation_wxyz).chain([s.opacity]).chain(s.dc){b.extend(v.to_le_bytes());}
}
struct Builder<'a>{points:&'a[Splat],store:disk_store::Store,p:Policy,nodes:Vec<Node>,bytes:u64}
impl Builder<'_>{
 fn node(&mut self,ids:Vec<usize>,depth:u8,stop:&mut impl FnMut()->bool)->Result<u32,Error>{
 if stop(){return Err(Error::Cancelled);}
 if self.nodes.len()>=self.p.max_nodes||ids.is_empty(){return Err(Error::Limit);}
 let(mut lo,mut hi,mut cmin,mut cmax)=([f64::INFINITY;3],[f64::NEG_INFINITY;3],[f64::INFINITY;3],[f64::NEG_INFINITY;3]);
 for(i,&id)in ids.iter().enumerate(){if i%4096==0&&stop(){return Err(Error::Cancelled);}
 let s=&self.points[id];let r=3.*s.scale.into_iter().fold(0.,f64::max);
 for k in 0..3{lo[k]=lo[k].min(s.center[k]-r);hi[k]=hi[k].max(s.center[k]+r);cmin[k]=cmin[k].min(s.center[k]);cmax[k]=cmax[k].max(s.center[k]);}
 }
 if lo.iter().chain(hi.iter()).any(|v|!v.is_finite()){return Err(Error::Invalid);}
 let leaf=ids.len()<=self.p.leaf_points;
 if !leaf&&depth>=self.p.max_depth{return Err(Error::Limit);}
 let count=if leaf{ids.len()}else{self.p.coarse_points.min(ids.len())};
 let bytes=(count*RECORD)as u64;self.bytes=self.bytes.checked_add(bytes).ok_or(Error::Limit)?;
 if self.bytes>self.p.max_output_bytes{return Err(Error::Limit);}
 let mut b=Vec::with_capacity(bytes as usize);
 for i in 0..count{encode(&self.points[ids[i*ids.len()/count]],&mut b);}
 let(sha256,bytes)=self.store.put(&b).map_err(Error::Store)?;drop(b);
 let at=self.nodes.len()as u32;
 self.nodes.push(Node{min:lo,max:hi,count:ids.len()as u64,points:count as u32,sha256,bytes,children:Vec::new()});
 if !leaf{
 let mid:[f64;3]=std::array::from_fn(|k|cmin[k]*0.5+cmax[k]*0.5);
 let mut bins:[Vec<usize>;8]=std::array::from_fn(|_|Vec::new());
 for id in ids{let s=&self.points[id];let mut k=0;for j in 0..3{if s.center[j]>=mid[j]{k|=1<<j;}}bins[k].push(id);}
 if bins.iter().filter(|v|!v.is_empty()).count()<2{return Err(Error::Limit);}
 let mut children=Vec::new();for group in bins{if !group.is_empty(){children.push(self.node(group,depth+1,stop)?);}}
 self.nodes[at as usize].children=children;
 }
 Ok(at)
 }
}
pub fn build(points:&[Splat],root:&Path,model_sha256:&str,p:Policy,mut stop:impl FnMut()->bool)->Result<Manifest,Error>{
 if !root.is_absolute()||root.exists()||!super::digest(model_sha256)||points.is_empty()||points.len()>2_000_000||
 p.leaf_points==0||p.leaf_points>65536||p.coarse_points==0||p.coarse_points>p.leaf_points||
 p.max_depth==0||p.max_depth>21||p.max_nodes==0||p.max_nodes>100_000||!points.iter().all(valid){return Err(Error::Invalid);}
 // Includes input primitives, index capacity across recursion, manifest and one encoded tile.
 let work=points.len()as u64*(128+16*(u64::from(p.max_depth)+1))+p.max_nodes as u64*512+p.leaf_points as u64*RECORD as u64;
 if work>p.max_work_bytes{return Err(Error::Limit);}
 if stop(){return Err(Error::Cancelled);}
 fs::create_dir(root)?;
 let result=(||{
 let store=disk_store::Store::open(root).map_err(Error::Store)?;
 let mut b=Builder{points,store,p,nodes:Vec::new(),bytes:0};
 b.node((0..points.len()).collect(),0,&mut stop)?;
 let m=Manifest{version:1,model_sha256:model_sha256.into(),nodes:b.nodes};
 let json=serde_json::to_vec(&m).map_err(|_|Error::Invalid)?;
 if json.len()>32*1024*1024||b.bytes.checked_add(json.len()as u64).is_none_or(|v|v>p.max_output_bytes){return Err(Error::Limit);}
 if stop(){return Err(Error::Cancelled);}
 if !disk_store::publish_new(root,"gaussian.json",&json).map_err(Error::Store)?{return Err(Error::Invalid);}
 Ok(m)
 })();
 if result.is_err(){let _=fs::remove_dir_all(root);}result
}
#[derive(Debug,Clone,Copy)]pub struct View{pub eye:[f64;3],pub focal_px:f64,pub target_px:f64,pub max_points:u64,pub max_nodes:usize}
/// Refines an entire frontier node or retains it; never selects parent and child
/// together. Bounding-box projected size is a heuristic, not measured error.
pub fn select(m:&Manifest,v:View)->Result<Vec<u32>,Error>{
 if m.version!=1||!super::digest(&m.model_sha256)||m.nodes.is_empty()||m.nodes.len()>100_000||
 !v.eye.iter().all(|x|x.is_finite())||!v.focal_px.is_finite()||v.focal_px<=0.||!v.target_px.is_finite()||v.target_px<=0.||
 v.max_nodes==0||v.max_nodes>100_000||v.max_points==0{return Err(Error::Invalid);}
 let mut parents=vec![0u8;m.nodes.len()];
 for(i,n)in m.nodes.iter().enumerate(){
 if n.points==0||n.points>65536||u64::from(n.points)>n.count||n.bytes!=u64::from(n.points)*RECORD as u64||
 !super::digest(&n.sha256)||n.children.len()>8||!(0..3).all(|k|n.min[k].is_finite()&&n.max[k].is_finite()&&n.min[k]<=n.max[k]){return Err(Error::Invalid);}
 let mut count=0u64;
 for &id in &n.children{let j=id as usize;if j<=i||j>=m.nodes.len(){return Err(Error::Invalid);}
 parents[j]=parents[j].checked_add(1).ok_or(Error::Invalid)?;
 let child=&m.nodes[j];count=count.checked_add(child.count).ok_or(Error::Limit)?;
 if !(0..3).all(|k|child.min[k]>=n.min[k]&&child.max[k]<=n.max[k]){return Err(Error::Invalid);}
 }
 if n.children.is_empty(){if n.count!=u64::from(n.points){return Err(Error::Invalid);}}
 else if count!=n.count{return Err(Error::Invalid);}
 }
 if parents[1..].iter().any(|v|*v!=1){return Err(Error::Invalid);}
 let score=|n:&Node|{let mut d=0f64;let mut size=0f64;for k in 0..3{
 d=d.hypot((n.min[k]-v.eye[k]).max(v.eye[k]-n.max[k]).max(0.));size=size.hypot(n.max[k]-n.min[k]);}
 size*v.focal_px/d.max(1e-9)};
 let mut frontier=std::collections::BTreeSet::from([0u32]);let mut points=u64::from(m.nodes[0].points);
 if points>v.max_points{return Err(Error::Limit);}
 let mut heap=std::collections::BinaryHeap::new();
 #[derive(PartialEq)]struct Item(f64,u32);impl Eq for Item{}impl PartialOrd for Item{fn partial_cmp(&self,o:&Self)->Option<std::cmp::Ordering>{Some(self.cmp(o))}}impl Ord for Item{fn cmp(&self,o:&Self)->std::cmp::Ordering{self.0.total_cmp(&o.0).then_with(||o.1.cmp(&self.1))}}
 heap.push(Item(score(&m.nodes[0]),0));
 while let Some(Item(s,id))=heap.pop(){
 let n=&m.nodes[id as usize];if s<=v.target_px||n.children.is_empty(){continue;}
 let next=points-u64::from(n.points)+n.children.iter().map(|&i|u64::from(m.nodes[i as usize].points)).sum::<u64>();
 if next>v.max_points||frontier.len()-1+n.children.len()>v.max_nodes{continue;}
 frontier.remove(&id);points=next;
 for &i in &n.children{frontier.insert(i);heap.push(Item(score(&m.nodes[i as usize]),i));}
 }
 Ok(frontier.into_iter().collect())
}
pub fn read_node(root:&Path,n:&Node,max_points:u32)->Result<Vec<Splat>,Error>{
 if n.points==0||n.points>max_points||n.points>65536||n.bytes!=u64::from(n.points)*RECORD as u64{return Err(Error::Limit);}
 let s=disk_store::Store::open(root).map_err(Error::Store)?;
 let path=s.verified_path(&n.sha256,n.bytes).map_err(Error::Store)?;
 let b=disk_store::bounded_read(&path,n.bytes).map_err(Error::Store)?;
 if b.len()as u64!=n.bytes||disk_store::hash(&b)!=n.sha256{return Err(Error::Invalid);}
 let mut out=Vec::with_capacity(n.points as usize);
 for row in b.chunks_exact(RECORD){
 let v:[f64;14]=std::array::from_fn(|i|f64::from_le_bytes(row[i*8..i*8+8].try_into().unwrap()));
 let s=Splat{center:[v[0],v[1],v[2]],scale:[v[3],v[4],v[5]],rotation_wxyz:[v[6],v[7],v[8],v[9]],opacity:v[10],dc:[v[11],v[12],v[13]]};
 if !valid(&s){return Err(Error::Invalid);}out.push(s);
 }Ok(out)
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn lod_frontier_and_verified_content(){
 let dir=std::env::temp_dir().join(format!("ovg-gs-{}",uuid::Uuid::new_v4()));
 let points:Vec<_>=(0..8).map(|i|Splat{center:[i as f64,0.,10.],scale:[0.1;3],rotation_wxyz:[1.,0.,0.,0.],opacity:0.9,dc:[0.;3]}).collect();
 let p=Policy{leaf_points:2,coarse_points:1,max_depth:4,max_nodes:32,max_work_bytes:1<<20,max_output_bytes:1<<20};
 let m=build(&points,&dir,&"a".repeat(64),p,||false).unwrap();
 let v=View{eye:[0.;3],focal_px:1000.,target_px:1.,max_points:8,max_nodes:32};
 let near=select(&m,v).unwrap();assert_eq!(near.iter().map(|&i|m.nodes[i as usize].points).sum::<u32>(),8);
 let far=select(&m,View{eye:[0.,0.,-1e6],..v}).unwrap();assert_eq!(far,vec![0]);
 assert_eq!(read_node(&dir,&m.nodes[0],8).unwrap().len(),1);
 assert_eq!(select(&m,View{max_points:1,..v}).unwrap(),vec![0]);
 let _=fs::remove_dir_all(dir);
 }
}
