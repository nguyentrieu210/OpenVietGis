//! Durable, explicit WGS84 POINT/LINE link. CAD assets are immutable and every
//! linked publication is one SQLite transaction. No projection by assumption.
use super::*;
use ovg_mobile_engine::cad_preview;
use ovg_project_store::{Store,Batch,Edit,Image,Row,cad_link::{Binding,CadLink,CadPublication}};
use std::collections::{HashMap,HashSet};

fn linked_rows(store:&Store,link:&CadLink,cad:&crate::resource_files::Cad,meta:&ovg_project_store::asset_store::AssetMeta,rev:u64)->R<(Vec<Row>,HashMap<String,Uuid>)>{
 let page=store.query(link.layer,[-180.,-90.,180.,90.],0,65,rev).map_err(|_|"STORE_QUERY_FAILED")?;
 if page.next.is_some()||page.rows.len()>64||cad.features().len()>64{return Err("SYNC_BATCH_LIMIT")}
 let bindings:HashMap<_,_>=link.bindings.iter().map(|b|(b.handle.clone(),b.feature)).collect();
 let base:HashMap<_,_>=cad.features().iter().map(|f|(f["properties"]["handle"].as_str().unwrap_or(""),f)).collect();
 for h in base.keys(){if !bindings.contains_key(*h){return Err("CAD_BINDING_MISSING")}}
 for row in &page.rows{
  if let Some(binding)=link.bindings.iter().find(|b|b.feature==row.id){
   let f=base.get(binding.handle.as_str()).ok_or("CAD_TOMBSTONE_RESTORED")?;
   let p=&row.image.attributes;
   if p["cad_root"]!=link.root.to_string()||p["cad_asset"]!=link.asset.to_string()||p["cad_sha256"]!=meta.sha256||p["cad_handle"]!=binding.handle||p["cad_entity"]!=f["properties"]["entity"]||p["cad_layer"]!=f["properties"]["layer"]||source_epsg(p)?!=link.source_epsg{return Err("CAD_PROVENANCE_MISMATCH")}
  }else if row.image.attributes.as_object().map_or(true,|o|o.keys().any(|k|k.starts_with("cad_"))){return Err("UNBOUND_CAD_PROVENANCE")}
 }
 for(h,id)in &bindings{
  if base.contains_key(h.as_str())&&!page.rows.iter().any(|r|r.id==*id){
   let (r,img)=store.feature_state(link.layer,*id,rev).map_err(|_|"STORE_QUERY_FAILED")?;
   if r==0||img.is_some(){return Err("CAD_BINDING_MISSING")}
  }
 }
 Ok((page.rows,bindings))
}
fn source_epsg(a:&Value)->R<u32>{
 match a.get("cad_source_epsg"){None=>Ok(4326),Some(v)=>v.as_u64().and_then(|v|u32::try_from(v).ok()).filter(|v|*v>0&&*v<=999999).ok_or("CAD_CRS_PROVENANCE_MISMATCH")}
}
fn attrs(mut a:Value,root:Uuid,asset:Uuid,sha:&str,f:&Value,epsg:u32)->Value{
 a["cad_source_epsg"]=serde_json::json!(epsg);
 a["cad_root"]=serde_json::json!(root);a["cad_asset"]=serde_json::json!(asset);a["cad_sha256"]=serde_json::json!(sha);
 a["cad_handle"]=f["properties"]["handle"].clone();a["cad_layer"]=f["properties"]["layer"].clone();a["cad_entity"]=f["properties"]["entity"].clone();a
}
fn geometry(row:&Row)->R<Value>{
 let g=ovg_spatial::parse_xy_wkb(&row.image.wkb,&ovg_spatial::ValidationLimits::default()).map_err(|_|"INVALID_GEOMETRY")?;
 Ok(ovg_spatial::to_geojson(&g.geometry))
}
fn get_handle(f:&Value)->R<&str>{f["properties"]["handle"].as_str().ok_or("INVALID_DXF_IDENTITY")}
fn has_custom(a:&Value)->bool{a.as_object().map_or(true,|o|o.keys().any(|k|!matches!(k.as_str(),"cad_root"|"cad_asset"|"cad_sha256"|"cad_handle"|"cad_layer"|"cad_entity"|"cad_source_epsg")))}
pub(super) fn register(store:&Store,layer:Uuid,asset:Uuid,rev:u64,automatic:bool)->R<u64>{register_crs(store,layer,asset,rev,automatic,4326)}
pub(super) fn register_crs(store:&Store,layer:Uuid,asset:Uuid,rev:u64,automatic:bool,epsg:u32)->R<u64>{
 let(_d,_p,meta,cad)=load_link_crs(store,asset,rev,epsg)?;
 if cad.features().is_empty(){return Err("LINK_REQUIRES_CONVERGED_BASE")}
 let rows=projection_rows(store,layer,asset,rev,&meta,&cad)?;
 let mut bindings=Vec::new();
 for row in rows{
  if source_epsg(&row.image.attributes)?!=epsg{return Err("CAD_CRS_PROVENANCE_MISMATCH")}
  let h=row.image.attributes["cad_handle"].as_str().ok_or("CAD_PROVENANCE_REQUIRED")?;
  let f=cad.features().iter().find(|f|f["properties"]["handle"]==h).ok_or("CAD_BINDING_MISSING")?;
  if row.image.wkb!=cad_wkb(&f["geometry"])?{return Err("LINK_REQUIRES_CONVERGED_BASE")}
  bindings.push(Binding{handle:h.into(),feature:row.id});
 }
 store.register_cad_link_crs(layer,asset,rev,&bindings,automatic,epsg).map_err(|_|"CAD_LINK_REGISTRATION_FAILED")
}
fn forward(store:&Store,link:&CadLink,child:Uuid,rev:u64,operation:Uuid)->R<Value>{
 let(_d,_p,meta,base)=load_link_crs(store,link.asset,rev,link.source_epsg)?;
 let(_e,_q,next,updated)=load_link_crs(store,child,rev,link.source_epsg)?;
 let(rows,bindings)=linked_rows(store,link,&base,&meta,rev)?;
 if updated.features().len()>64{return Err("SYNC_BATCH_LIMIT")}
 let old:HashMap<_,_>=base.features().iter().map(|f|Ok((get_handle(f)?,f))).collect::<R<_>>()?;
 let new:HashMap<_,_>=updated.features().iter().map(|f|Ok((get_handle(f)?,f))).collect::<R<_>>()?;
 let mut edits=Vec::new();let mut additions=Vec::new();
 // Refuse independent GIS additions when a CAD change is pending.
 for row in &rows{if !bindings.values().any(|id|*id==row.id){return Err("CONCURRENT_GIS_ADDITION")}}
 for(h,before)in &old{
  let id=bindings[*h];let row=rows.iter().find(|r|r.id==id);
  match (row,new.get(h)){
   (Some(row),Some(after))=>{
    if before["properties"]["entity"]!=after["properties"]["entity"]{return Err("SYNC_ENTITY_TYPE_CHANGED")}
    let target=cad_wkb(&after["geometry"])?;
    if row.image.wkb!=cad_wkb(&before["geometry"])?&&row.image.wkb!=target{return Err("GIS_GEOMETRY_CONFLICT")}
    edits.push(Edit{layer:link.layer,feature:id,expected:row.revision,image:Some(Image{wkb:target,attributes:attrs(row.image.attributes.clone(),link.root,child,&next.sha256,after,link.source_epsg)})});
   },
   (Some(row),None)=>{
    if row.image.wkb!=cad_wkb(&before["geometry"])?||has_custom(&row.image.attributes){return Err("GIS_DELETE_CONFLICT")}
    edits.push(Edit{layer:link.layer,feature:id,expected:row.revision,image:None});
   },
   (None,Some(_))=>return Err("CONCURRENT_GIS_DELETION"),
   (None,None)=>{}
  }
 }
 for(h,f)in &new{
  if old.contains_key(h){continue}
  if bindings.contains_key(*h){return Err("CAD_HANDLE_REUSE")}
  let id=cad_feature_id(link.root,h);
  if store.feature_state(link.layer,id,rev).map_err(|_|"STORE_QUERY_FAILED")?.0!=0{return Err("CAD_HANDLE_REUSE")}
  additions.push(Binding{handle:h.to_string(),feature:id});
  edits.push(Edit{layer:link.layer,feature:id,expected:0,image:Some(Image{wkb:cad_wkb(&f["geometry"])?,attributes:attrs(serde_json::json!({}),link.root,child,&next.sha256,f,link.source_epsg)})});
 }
 if edits.len()>64{return Err("SYNC_BATCH_LIMIT")}
 let n=store.commit_cad_link(link.layer,link.asset,child,None,&Batch{operation,expected_project:rev,edits,links:vec![]},&additions,&AtomicBool::new(false)).map_err(|_|"CAD_LINK_COMMIT_FAILED")?;
 Ok(serde_json::json!({"direction":"cad_to_gis","asset":child,"revision":n.to_string()}))
}

// Bounded entity-set rewrite preserves every untouched group record byte-for-byte.
// Creation uses the existing model-space owner when present, and layer 0 only.
// Refuse ambiguous owners, object references to removed handles and unsupported
// modern drawings without a model-space owner for newly created entities.
fn creation_records(g:&Value)->R<(&'static str,Vec<(u16,String)>)>{
 let paths=xy_paths(g)?;
 let p=paths.first().ok_or("INVALID_GEOMETRY")?;
 let coords=|p:[f64;2],x:u16,y:u16|vec![(x,p[0].to_string()),(y,p[1].to_string())];
 match g["type"].as_str(){
  Some("Point") if p.len()==1=>Ok(("POINT",coords(p[0],10,20))),
  Some("LineString") if p.len()==2&&p[0]!=p[1]=>{let mut r=coords(p[0],10,20);r.extend(coords(p[1],11,21));Ok(("LINE",r))},
  Some("LineString") if (3..=4096).contains(&p.len())=>{
   let closed=p.first()==p.last();let n=p.len()-usize::from(closed);
   if n<2||p.windows(2).any(|w|w[0]==w[1]){return Err("DEGENERATE_POLYLINE")}
   let mut r=vec![(90,n.to_string()),(70,if closed{"1"}else{"0"}.into())];
   for &v in &p[..n]{r.extend(coords(v,10,20))}
   Ok(("LWPOLYLINE",r))
  },
  _=>Err("CAD_CREATE_GEOMETRY_UNSUPPORTED")
 }
}
fn rewrite_set(src:&Path,out:&Path,delete:&HashSet<String>,create:&[(Uuid,Value)],reserved:&HashSet<String>)->R<Vec<Binding>>{
 let raw=fs::read_to_string(src).map_err(|_|"FILE_UNAVAILABLE")?;
 if raw.len()>4*1024*1024{return Err("RESOURCE_LIMIT")}
 let lines:Vec<_>=raw.split_inclusive('\n').collect();
 if lines.len()%2!=0{return Err("INVALID_DXF")}
 let codes:Vec<u16>=lines.chunks_exact(2).map(|p|p[0].trim().parse().map_err(|_|"INVALID_DXF")).collect::<R<_>>()?;
 let val=|i:usize|lines[i*2+1].trim();
 let mut used:HashSet<String>=reserved.clone();let mut max=0u64;let mut seed=None;let mut modern=false;let mut version="";
 for i in 0..codes.len(){
  if codes[i]==9&&val(i)=="$ACADVER"&&codes.get(i+1)==Some(&1){version=val(i+1);modern=version>"AC1009"}
  if codes[i]==9&&val(i)=="$HANDSEED"&&codes.get(i+1)==Some(&5){if seed.replace(i+1).is_some(){return Err("INVALID_HANDSEED")}}
  if matches!(codes[i],5|105){let h=val(i).to_ascii_uppercase();let n=u64::from_str_radix(&h,16).map_err(|_|"INVALID_DXF_HANDLE")?;max=max.max(n);used.insert(h);}
 }
 for h in reserved{max=max.max(u64::from_str_radix(h,16).map_err(|_|"INVALID_DXF_HANDLE")?)}
 let mut skip=HashSet::new();let mut owners=HashSet::new();let mut removed=HashSet::new();let mut missing_owner=false;let mut ent=false;let mut end=None;let mut i=0;
 while i<codes.len(){
  if codes[i]==0&&val(i)=="SECTION"&&codes.get(i+1)==Some(&2)&&val(i+1)=="ENTITIES"{if ent||end.is_some(){return Err("INVALID_DXF")}ent=true;i+=2;continue}
  if ent&&codes[i]==0&&val(i)=="ENDSEC"{ent=false;end=Some(i);i+=1;continue}
  if !ent{i+=1;continue}
  if codes[i]!=0{return Err("INVALID_DXF")}
  let start=i;i+=1;while i<codes.len()&&codes[i]!=0{i+=1}
  if (start+1..i).any(|j|codes[j]==67&&val(j)!="0"){return Err("PAPER_SPACE_UNSUPPORTED")}
  let hs:Vec<_>=(start+1..i).filter(|j|codes[*j]==5).collect();if hs.len()!=1{return Err("INVALID_DXF_IDENTITY")}
  let h=val(hs[0]).to_ascii_uppercase();
  let os:Vec<_>=(start+1..i).filter(|j|codes[*j]==330).collect();
  if os.len()>1{return Err("CAD_OWNER_AMBIGUOUS")}
  if os.is_empty(){missing_owner=true}
  if let Some(j)=os.first(){let owner=val(*j);if owner.is_empty()||owner.len()>16||!owner.bytes().all(|c|c.is_ascii_hexdigit()){return Err("CAD_OWNER_AMBIGUOUS")}owners.insert(owner.to_ascii_uppercase());}
  if delete.contains(&h){
   if (start+1..i).any(|j|codes[j]==102||codes[j]>=1000){return Err("CAD_DELETE_EXTENSION_CONFLICT")}
   removed.insert(h);skip.extend(start..i);
  }
 }
 if removed!=*delete||ent||end.is_none(){return Err("CAD_ENTITY_SET_MISMATCH")}
 for i in 0..codes.len(){
  if !skip.contains(&i)&&matches!(codes[i],320..=369|390..=399|480|481|1005)&&delete.contains(&val(i).to_ascii_uppercase()){return Err("CAD_DELETE_REFERENCE_CONFLICT")}
 }
 if !create.is_empty()&&(owners.len()>1||(modern&&(owners.is_empty()||missing_owner))){return Err("CAD_OWNER_AMBIGUOUS")}
 if modern&&!create.is_empty(){
  let owner=owners.iter().next().ok_or("CAD_OWNER_AMBIGUOUS")?;
  let mut matches=0;
  for i in 0..codes.len(){if codes[i]==0&&val(i)=="BLOCK_RECORD"{
   let end=(i+1..codes.len()).find(|j|codes[*j]==0).unwrap_or(codes.len());
   if (i+1..end).any(|j|codes[j]==5&&val(j).eq_ignore_ascii_case(owner))&&(i+1..end).any(|j|codes[j]==2&&val(j).eq_ignore_ascii_case("*Model_Space")){matches+=1}
  }}
  if matches!=1{return Err("CAD_MODEL_SPACE_OWNER_UNVERIFIED")}
 }
 let eol=if lines.iter().any(|l|l.ends_with("\r\n")){"\r\n"}else{"\n"};
 let mut inserted=String::new();let mut bindings=Vec::new();
 for(id,g)in create{
  let mut h;loop{max=max.checked_add(1).filter(|n|*n<u64::MAX).ok_or("CAD_HANDLE_EXHAUSTED")?;h=format!("{max:X}");if used.insert(h.clone()){break}}
  let(kind,records)=creation_records(g)?;
  if kind=="LWPOLYLINE"&&version<"AC1015"{return Err("CAD_CREATE_REQUIRES_MODERN_DXF")}
  let mut pair=|c:u16,v:&str|{inserted.push_str(&format!("{c}{eol}{v}{eol}"))};
  pair(0,kind);pair(5,&h);
  if let Some(owner)=owners.iter().next(){pair(330,owner)}
  if modern{pair(100,"AcDbEntity")}
  pair(8,"0");if modern{pair(100,match kind{"POINT"=>"AcDbPoint","LINE"=>"AcDbLine","LWPOLYLINE"=>"AcDbPolyline",_=>return Err("UNSUPPORTED_DXF_ENTITY")})}
  for(c,v)in records{pair(c,&v)}
  bindings.push(Binding{handle:h,feature:*id});
 }
 let mut result=String::with_capacity(raw.len()+inserted.len());
 for i in 0..codes.len(){
  if Some(i)==end{result.push_str(&inserted)}
  if skip.contains(&i){continue}
  result.push_str(lines[2*i]);
  if !create.is_empty()&&Some(i)==seed{result.push_str(&format!("{:X}{eol}",max.checked_add(1).ok_or("CAD_HANDLE_EXHAUSTED")?))}else{result.push_str(lines[2*i+1])}
 }
 if result.len()>4*1024*1024{return Err("RESOURCE_LIMIT")}
 fs::write(out,result).map_err(|_|"FILE_UNAVAILABLE")?;Ok(bindings)
}
fn xy_paths(g:&Value)->R<Vec<Vec<[f64;2]>>>{
 fn point(v:&Value)->R<[f64;2]>{
  let a=v.as_array().filter(|p|p.len()==2).ok_or("XY_REQUIRED")?;
  Ok([a[0].as_f64().filter(|v|v.is_finite()&&v.abs()<=1e12).ok_or("INVALID_X")?,a[1].as_f64().filter(|v|v.is_finite()&&v.abs()<=1e12).ok_or("INVALID_Y")?])
 }
 fn path(v:&Value)->R<Vec<[f64;2]>>{v.as_array().ok_or("INVALID_GEOMETRY")?.iter().map(point).collect()}
 let c=&g["coordinates"];
 match g["type"].as_str(){
  Some("Point")=>Ok(vec![vec![point(c)?]]),
  Some("LineString")=>Ok(vec![path(c)?]),
  Some("Polygon")=>c.as_array().ok_or("INVALID_GEOMETRY")?.iter().map(path).collect(),
  Some("GeometryCollection")=>{
   let mut out=Vec::new();
   for v in g["geometries"].as_array().ok_or("INVALID_GEOMETRY")?{
    if !matches!(v["type"].as_str(),Some("Point"|"LineString")){return Err("CAD_BLOCK_GEOMETRY_UNSUPPORTED")}
    out.extend(xy_paths(v)?);
   }Ok(out)
  },
  _=>Err("UNSUPPORTED_DXF_ENTITY")
 }
}
fn matching_geometry_tol(a:&Value,b:&Value,tol:f64)->R<bool>{
 if a["type"]!=b["type"]{return Ok(false)}
 let a=xy_paths(a)?;let b=xy_paths(b)?;
 Ok(a.len()==b.len()&&a.iter().zip(&b).all(|(p,q)|p.len()==q.len()&&p.iter().zip(q).all(|(x,y)|(x[0]-y[0]).abs()<=tol&&(x[1]-y[1]).abs()<=tol)))
}
fn patch_linked(src:&Path,out:&Path,before:&Value,g:&Value,epsg:u32)->R<()>{
 let h=get_handle(before)?;let kind=before["properties"]["entity"].as_str().ok_or("INVALID_DXF_IDENTITY")?;
 if before["geometry"]["type"]!=g["type"]{return Err("CAD_ENTITY_TYPE_MISMATCH")}
 let native=if epsg==4326{&before["geometry"]}else{&before["native_geometry"]};
 let mapped=if epsg==4326{g.clone()}else{crate::resource_files::map_crs(g,4326,epsg)?};
 let old=xy_paths(native)?;let new=xy_paths(&mapped)?;
 if old.len()!=new.len()||old.iter().zip(&new).any(|(a,b)|a.is_empty()||a.len()!=b.len()){return Err("CAD_GEOMETRY_TOPOLOGY_CHANGED")}
 // The narrow legacy writer can edit absolute POINT/LINE coordinates,
 // but its parser cannot open a mixed drawing. Use the native record editor.
 use ovg_mobile_engine::cad_preview::CadEdit;
 let edit=match kind{
  "LWPOLYLINE"|"HATCH"=>{
   if old.len()!=1{return Err("CAD_GEOMETRY_TOPOLOGY_CHANGED")}
   let mut points=new[0].clone();
   if old[0].first()==old[0].last(){
    if points.first()!=points.last(){return Err("CAD_GEOMETRY_TOPOLOGY_CHANGED")}points.pop();
   }
   CadEdit::Vertices{path:0,points}
  },
  "POINT"=>CadEdit::PointLocation{point:new[0][0]},
  "LINE"=>CadEdit::LineEndpoints{start:new[0][0],end:new[0][1]},
  "ARC"|"CIRCLE"|"INSERT"=>{
   let dx=new[0][0][0]-old[0][0][0];let dy=new[0][0][1]-old[0][0][1];
   if epsg!=4326{return Err("PROJECTED_CURVE_REQUIRES_NATIVE_EDIT")}
   if !old.iter().zip(&new).all(|(a,b)|a.iter().zip(b).all(|(x,y)|((x[0]+dx)-y[0]).abs()<=1e-11&&((x[1]+dy)-y[1]).abs()<=1e-11)){return Err("CAD_CURVE_REQUIRES_NATIVE_EDIT")}
   CadEdit::Translate{dx,dy}
  },
  _=>return Err("UNSUPPORTED_DXF_ENTITY")
 };
 cad_preview::edit(src,out,h,&edit)
}
/// Validate a single, unbound GIS feature against a converged CAD base.
 /// Read twice (before native process and at publication) under the same CAS.
pub(super) fn native_create_preflight(store:&Store,layer:Uuid,asset:Uuid,feature:Uuid,rev:u64,epsg:u32)->R<Image>{
 let link=store.cad_link(layer,rev).map_err(|_|"STORE_QUERY_FAILED")?.ok_or("CAD_LINK_REQUIRED")?;
 if link.asset!=asset||link.source_epsg!=epsg{return Err("CAD_LINK_SOURCE_CHANGED")}
 if link.automatic{return Err("CAD_NATIVE_CREATE_REQUIRES_MANUAL_LINK")}
 if store.cad_versions().map_err(|_|"STORE_QUERY_FAILED")?.iter().any(|v|v.parent==asset){return Err("CAD_PENDING_CHILD")}
 let(_d,_p,meta,base)=load_link_crs(store,asset,rev,epsg)?;
 let(rows,bindings)=linked_rows(store,&link,&base,&meta,rev)?;
 if rows.len()!=base.features().len()+1||rows.len()>64{return Err("CAD_CREATE_REQUIRES_SINGLE_GIS_ADDITION")}
 if bindings.values().any(|v|*v==feature){return Err("CAD_FEATURE_ALREADY_BOUND")}
 for f in base.features(){
  let id=bindings[get_handle(f)?];let row=rows.iter().find(|r|r.id==id).ok_or("CAD_CREATE_REQUIRES_CONVERGED_BASE")?;
  if row.image.wkb!=cad_wkb(&f["geometry"])?{return Err("CAD_CREATE_REQUIRES_CONVERGED_BASE")}
 }
 Ok(rows.into_iter().find(|r|r.id==feature).ok_or("STALE_FEATURE")?.image)
}
fn ring_equivalent(a:&Value,b:&Value,tol:f64)->R<bool>{
 if a["type"]!="Polygon"||b["type"]!="Polygon"{return matching_geometry_tol(a,b,tol)}
 let a=xy_paths(a)?;let b=xy_paths(b)?;
 if a.len()!=1||b.len()!=1||a[0].len()!=b[0].len()||a[0].len()<4{return Ok(false)}
 let (p,q)=(&a[0],&b[0]);if p.first()!=p.last()||q.first()!=q.last(){return Ok(false)}
 let n=p.len()-1;
 let same=|x:[f64;2],y:[f64;2]|(x[0]-y[0]).abs()<=tol&&(x[1]-y[1]).abs()<=tol;
 Ok((0..n).any(|start|same(p[0],q[start])&&((0..n).all(|i|same(p[i],q[(start+i)%n]))||(0..n).all(|i|same(p[i],q[(start+n-i)%n])))))
}
/// Publish verified native DXF and original feature UUID together. For Point
/// only accepts identical feature geometry (ring rotation/reversal is equivalent).
pub(super) fn publish_native_creation(store:&Store,layer:Uuid,asset:Uuid,feature:Uuid,rev:u64,epsg:u32,path:&Path,sha:&str,handle:&str,kind:&str)->R<Value>{
 let input=native_create_preflight(store,layer,asset,feature,rev,epsg)?;
 let link=store.cad_link(layer,rev).map_err(|_|"STORE_QUERY_FAILED")?.ok_or("CAD_LINK_REQUIRED")?;
 let(_d,_p,meta,base)=load_link_crs(store,asset,rev,epsg)?;
 let(rows,bindings)=linked_rows(store,&link,&base,&meta,rev)?;
 if bindings.contains_key(handle){return Err("CAD_HANDLE_REUSE")}
 if digest(path,MAX)?.1!=sha{return Err("CAD_ENGINE_SAVE_UNVERIFIED")}
 let after=crate::resource_files::Cad::open_native(path)?.project(epsg)?;
 if after.features().len()!=base.features().len()+1{return Err("CAD_FIDELITY_FAILED")}
 let added=after.features().iter().find(|f|f["properties"]["handle"]==handle).ok_or("CAD_FIDELITY_FAILED")?;
 if added["properties"]["entity"]!=kind{return Err("CAD_ENTITY_TYPE_MISMATCH")}
 let source=ovg_spatial::parse_xy_wkb(&input.wkb,&ovg_spatial::ValidationLimits::default()).map_err(|_|"INVALID_GEOMETRY")?;
 let source=ovg_spatial::to_geojson(&source.geometry);
 let tol=if epsg==4326{1e-11}else{1e-7};
 if !ring_equivalent(&source,&added["geometry"],tol)?{return Err("CAD_CREATE_GEOMETRY_CHANGED")}
 for f in base.features(){
  let h=get_handle(f)?;let next=after.features().iter().find(|x|x["properties"]["handle"]==h).ok_or("CAD_FIDELITY_FAILED")?;
  if next["properties"]!=f["properties"]||cad_wkb(&next["geometry"])?!=cad_wkb(&f["geometry"])?{return Err("CAD_ENGINE_DEPENDENT_EDIT_REFUSED")}
 }
 let id=Uuid::new_v4();let mut edits=Vec::new();
 for row in rows{
  let h=if row.id==feature{handle}else{link.bindings.iter().find(|b|b.feature==row.id).ok_or("CAD_BINDING_MISSING")?.handle.as_str()};
  let f=after.features().iter().find(|f|f["properties"]["handle"]==h).ok_or("CAD_FIDELITY_FAILED")?;
  edits.push(Edit{layer,feature:row.id,expected:row.revision,image:Some(Image{wkb:cad_wkb(&f["geometry"])?,attributes:attrs(row.image.attributes,link.root,id,sha,f,epsg)})});
 }
 let n=store.commit_cad_link(layer,asset,id,Some(CadPublication{id,path,sha,parent_sha:&meta.sha256}),&Batch{operation:Uuid::new_v4(),expected_project:rev,edits,links:vec![]},&[Binding{handle:handle.into(),feature}],&AtomicBool::new(false)).map_err(|_|"CAD_LINK_COMMIT_FAILED")?;
 Ok(serde_json::json!({"asset":id,"entity":handle,"sha256":sha,"revision":n.to_string(),"feature":feature}))
}
fn reverse(store:&Store,link:&CadLink,rev:u64,operation:Uuid)->R<Value>{
 let(dir,mut path,meta,base)=load_link_crs(store,link.asset,rev,link.source_epsg)?;
 let(rows,bindings)=linked_rows(store,link,&base,&meta,rev)?;
 let mut delete=HashSet::new();let mut create=Vec::new();let mut changed=0;
 for f in base.features(){
  let h=get_handle(f)?;let id=bindings[h];
  if let Some(row)=rows.iter().find(|r|r.id==id){
   if row.image.wkb==cad_wkb(&f["geometry"])?{continue}
   let g=geometry(row)?;
   let out=dir.path().join(format!("edit-{changed}.dxf"));
   if link.source_epsg==4326&&base.features().iter().all(|f|matches!(f["properties"]["entity"].as_str(),Some("POINT"|"LINE"))){
    let current=crate::resource_files::Cad::open(&path)?;patch_dxf(&path,&out,&current,h,&g)?;
   }else{patch_linked(&path,&out,f,&g,link.source_epsg)?}
   path=out;changed+=1;
  }else{delete.insert(h.to_string());}
 }
 for row in &rows{if !bindings.values().any(|id|*id==row.id){let g=geometry(row)?;let native=if link.source_epsg==4326{g}else{crate::resource_files::map_crs(&g,4326,link.source_epsg)?};creation_records(&native)?;create.push((row.id,native));}}
 if changed==0&&delete.is_empty()&&create.is_empty(){return Ok(serde_json::json!({"direction":"unchanged","asset":link.asset,"revision":rev.to_string()}))}
 let mut additions=Vec::new();
 if !delete.is_empty()||!create.is_empty(){
  let out=dir.path().join("entities.dxf");
  additions=rewrite_set(&path,&out,&delete,&create,&bindings.keys().cloned().collect())?;path=out;
 }
 let after=crate::resource_files::Cad::open_native(&path)?.project(link.source_epsg)?;
 if after.features().len()!=rows.len(){return Err("CAD_FIDELITY_FAILED")}
 let id=Uuid::new_v4();let sha=digest(&path,MAX)?.1;
 let mut edits=Vec::new();
 for row in rows{
  let h=link.bindings.iter().chain(&additions).find(|b|b.feature==row.id).ok_or("CAD_BINDING_MISSING")?.handle.as_str();
  let f=after.features().iter().find(|f|f["properties"]["handle"]==h).ok_or("CAD_FIDELITY_FAILED")?;
  let exact=cad_wkb(&f["geometry"])?;
  if exact!=row.image.wkb&&!matching_geometry_tol(&f["geometry"],&geometry(&row)?,if link.source_epsg==4326{1e-11}else{1e-7})?{return Err("CAD_FIDELITY_FAILED")}
  if let Some(before)=base.features().iter().find(|f|f["properties"]["handle"]==h){if before["properties"]!=f["properties"]{return Err("CAD_FIDELITY_FAILED")}}
  edits.push(Edit{layer:link.layer,feature:row.id,expected:row.revision,image:Some(Image{wkb:exact,attributes:attrs(row.image.attributes,link.root,id,&sha,f,link.source_epsg)})});
 }
 let n=store.commit_cad_link(link.layer,link.asset,id,Some(CadPublication{id,path:&path,sha:&sha,parent_sha:&meta.sha256}),&Batch{operation,expected_project:rev,edits,links:vec![]},&additions,&AtomicBool::new(false)).map_err(|_|"CAD_LINK_COMMIT_FAILED")?;
 Ok(serde_json::json!({"direction":"gis_to_cad","asset":id,"revision":n.to_string()}))
}
pub(super) fn reconcile(store:&Store,layer:Uuid,rev:u64,operation:Uuid,automatic:bool)->R<Value>{
 let link=store.cad_link(layer,rev).map_err(|_|"STORE_QUERY_FAILED")?.ok_or("CAD_LINK_REQUIRED")?;
 if automatic&&!link.automatic{return Err("CAD_AUTOMATIC_DISABLED")}
 let versions=store.cad_versions().map_err(|_|"STORE_QUERY_FAILED")?;
 let children:Vec<_>=versions.iter().filter(|v|v.parent==link.asset).collect();
 match children.as_slice(){[]=>reverse(store,&link,rev,operation),[child]=>forward(store,&link,child.asset,rev,operation),_=>Err("CAD_BRANCH_CONFLICT")}
}

/// Restore a previously linked version as a new immutable child (not a revision rewind).
/// This is explicit history navigation, with the same CAS and binding transaction.
pub(super) fn restore_version(store:&Store,layer:Uuid,target:Uuid,rev:u64,operation:Uuid)->R<Value>{
 let link=store.cad_link(layer,rev).map_err(|_|"STORE_QUERY_FAILED")?.ok_or("CAD_LINK_REQUIRED")?;
 let history=store.cad_link_history(layer,rev).map_err(|_|"CAD_HISTORY_UNAVAILABLE")?;
 if target==link.asset||!history.contains(&target){return Err("CAD_HISTORY_TARGET_INVALID")}
 if store.cad_versions().map_err(|_|"STORE_QUERY_FAILED")?.iter().any(|v|v.parent==link.asset){return Err("CAD_PENDING_CHILD")}
 let(_dir,_p,meta,base)=load_link_crs(store,link.asset,rev,link.source_epsg)?;
 let(_target_dir,path,target_meta,updated)=load_link_crs(store,target,rev,link.source_epsg)?;
 let(rows,bindings)=linked_rows(store,&link,&base,&meta,rev)?;
 if rows.len()!=base.features().len()||updated.features().len()>64{return Err("CAD_RESTORE_REQUIRES_CONVERGED_BASE")}
 if meta.sha256==target_meta.sha256{return Err("CAD_DRAWING_UNCHANGED")}
 for f in base.features(){
  let id=bindings[get_handle(f)?];
  if rows.iter().find(|r|r.id==id).ok_or("CAD_RESTORE_REQUIRES_CONVERGED_BASE")?.image.wkb!=cad_wkb(&f["geometry"])?{return Err("CAD_RESTORE_REQUIRES_CONVERGED_BASE")}
 }
 let id=Uuid::new_v4();let mut edits=Vec::new();
 for row in &rows{
  let h=link.bindings.iter().find(|b|b.feature==row.id).ok_or("CAD_BINDING_MISSING")?.handle.as_str();
  if !updated.features().iter().any(|f|f["properties"]["handle"]==h){
   // Explicit restore can remove a GIS entity, but the journal keeps its full image.
   // Relation constraints still apply and can roll the entire restoration back.
   edits.push(Edit{layer,feature:row.id,expected:row.revision,image:None});
  }
 }
 for f in updated.features(){
  let h=get_handle(f)?;let feature=*bindings.get(h).ok_or("CAD_BINDING_MISSING")?;
  let (expected,old)=store.feature_state(layer,feature,rev).map_err(|_|"STORE_QUERY_FAILED")?;
  let image=match old{Some(v)=>v,None=>store.cad_deleted_image(layer,feature,rev).map_err(|_|"CAD_RESTORE_ATTRIBUTE_HISTORY_MISSING")?};
  if source_epsg(&image.attributes)?!=link.source_epsg||image.attributes["cad_handle"]!=h||image.attributes["cad_root"]!=link.root.to_string()||image.attributes["cad_entity"]!=f["properties"]["entity"]{return Err("CAD_PROVENANCE_MISMATCH")}
  edits.push(Edit{layer,feature,expected,image:Some(Image{wkb:cad_wkb(&f["geometry"])?,attributes:attrs(image.attributes,link.root,id,&target_meta.sha256,f,link.source_epsg)})});
 }
 if edits.len()>64{return Err("SYNC_BATCH_LIMIT")}
 let n=store.commit_cad_link_restore(layer,link.asset,id,CadPublication{id,path:&path,sha:&target_meta.sha256,parent_sha:&meta.sha256},&Batch{operation,expected_project:rev,edits,links:vec![]},target,&AtomicBool::new(false)).map_err(|_|"CAD_LINK_COMMIT_FAILED")?;
 Ok(serde_json::json!({"direction":"restore","asset":id,"revision":n.to_string()}))
}

/// Reconcile each opted-in layer independently; one conflict cannot block others.
/// Project revision advances after each successful atomic publication.
pub(super) fn reconcile_all(store:&Store,expected:u64,paused:&[Uuid])->R<Value>{
 if paused.len()>32{return Err("SYNC_BATCH_LIMIT")}
 if store.revision().map_err(|_|"STORE_QUERY_FAILED")?!=expected{return Err("REVISION_CONFLICT")}
 let catalog=store.catalog().map_err(|_|"STORE_QUERY_FAILED")?;
 let mut count=0;for l in &catalog.layers{if store.cad_link(l.id,expected).map_err(|_|"STORE_QUERY_FAILED")?.is_some_and(|v|v.automatic&&!paused.contains(&l.id)){count+=1}}
 if count>32{return Err("SYNC_BATCH_LIMIT")}
 let mut rev=expected;let mut results=Vec::new();
 for l in catalog.layers{
  let Some(link)=store.cad_link(l.id,rev).map_err(|_|"STORE_QUERY_FAILED")? else{continue};
  if !link.automatic||paused.contains(&l.id){continue}
  if results.len()>=32{return Err("SYNC_BATCH_LIMIT")}
  match reconcile(store,l.id,rev,Uuid::new_v4(),true){
   Ok(r)=>{rev=store.revision().map_err(|_|"STORE_QUERY_FAILED")?;results.push(serde_json::json!({"layer":l.id,"name":l.name,"direction":r["direction"],"asset":r["asset"]}))},
   Err(e)=>results.push(serde_json::json!({"layer":l.id,"name":l.name,"error":e}))
  }
 }
 Ok(serde_json::json!({"revision":rev.to_string(),"results":results}))
}

#[cfg(test)] mod tests{
 use super::*;
 fn drawing(items:&[(&str,f64)])->String{
  format!("0\nSECTION\n2\nENTITIES\n{}0\nENDSEC\n0\nEOF\n",items.iter().map(|(h,x)|format!("0\nPOINT\n5\n{h}\n8\n0\n10\n{x}\n20\n11\n")).collect::<String>())
 }
 fn fixture()->(tempfile::TempDir,Store,Uuid,Uuid){
  let d=tempfile::tempdir().unwrap();let p=d.path().join("base.dxf");fs::write(&p,drawing(&[("AB",106.),("AC",107.)])).unwrap();
  let s=Store::create(&d.path().join("p.sqlite")).unwrap();let a=Uuid::new_v4();let l=Uuid::new_v4();let hash=digest(&p,MAX).unwrap().1;
  s.attach_cad_version(a,"cad-native-dxf",&p,0,&hash,None,&AtomicBool::new(false)).unwrap();
  project_dxf(&s,a,1,Uuid::new_v4(),l,"linked").unwrap();assert_eq!(register(&s,l,a,2,true).unwrap(),3);(d,s,a,l)
 }
 #[test]fn roundtrip_add_delete_preserves_uuid_and_durable_link(){
  let(d,s,a,l)=fixture();let f=cad_feature_id(a,"AB");let added=Uuid::new_v4();
  let w=cad_wkb(&serde_json::json!({"type":"Point","coordinates":[108.,11.]})).unwrap();
  s.apply(&Batch{operation:Uuid::new_v4(),expected_project:3,edits:vec![Edit{layer:l,feature:f,expected:1,image:None},Edit{layer:l,feature:added,expected:0,image:Some(Image{wkb:w.clone(),attributes:serde_json::json!({"note":"keep"})})}],links:vec![]}).unwrap();
  let r=reconcile(&s,l,4,Uuid::new_v4(),true).unwrap();assert_eq!(r["direction"],"gis_to_cad");assert_eq!(s.revision().unwrap(),5);
  let link=s.cad_link(l,5).unwrap().unwrap();let h=link.bindings.iter().find(|b|b.feature==added).unwrap().handle.clone();
  assert_eq!(s.feature(l,added,5).unwrap().1.attributes["cad_handle"],h);assert_eq!(s.feature(l,added,5).unwrap().1.attributes["note"],"keep");
  let p=d.path().join("export.dxf");let meta=s.materialize_asset(link.asset,&p,&AtomicBool::new(false)).unwrap();
  let after=crate::resource_files::Cad::open(&p).unwrap();assert_eq!(after.count(),2);assert!(after.features().iter().all(|v|v["properties"]["handle"]!="AB"));
  assert_eq!(reconcile(&s,l,5,Uuid::new_v4(),true).unwrap()["direction"],"unchanged");assert_eq!(s.revision().unwrap(),5);
  // A CAD-side geometry update for the newly assigned handle must retain the original GIS UUID.
  let next=d.path().join("next.dxf");patch_dxf(&p,&next,&after,&h,&serde_json::json!({"type":"Point","coordinates":[109.,11.]})).unwrap();
  let child=Uuid::new_v4();let sha=digest(&next,MAX).unwrap().1;
  s.attach_cad_version(child,"cad-native-dxf",&next,5,&sha,Some((link.asset,&meta.sha256)),&AtomicBool::new(false)).unwrap();
  assert_eq!(reconcile(&s,l,6,Uuid::new_v4(),true).unwrap()["direction"],"cad_to_gis");
  assert_eq!(s.feature(l,added,7).unwrap().1.attributes["note"],"keep");
  assert_eq!(s.feature(l,added,7).unwrap().1.wkb,cad_wkb(&serde_json::json!({"type":"Point","coordinates":[109.,11.]})).unwrap());
  assert!(s.integrity().unwrap());assert_eq!(s.compensate_latest(Uuid::new_v4(),7),Err(ovg_project_store::Error::Unsupported));s.checkpoint().unwrap();drop(s);
  let s=Store::reopen(&d.path().join("p.sqlite")).unwrap();assert_eq!(s.cad_link(l,7).unwrap().unwrap().asset,child);assert!(s.integrity().unwrap());
 }
 #[test]fn simultaneous_branches_fail_without_writes(){
  let(d,s,a,l)=fixture();let sha=s.assets().unwrap().into_iter().find(|v|v.id==a).unwrap().sha256;
  let p=d.path().join("fork.dxf");fs::write(&p,drawing(&[("AB",105.),("AC",107.)])).unwrap();
  s.attach_cad_version(Uuid::new_v4(),"cad-native-dxf",&p,3,&digest(&p,MAX).unwrap().1,Some((a,&sha)),&AtomicBool::new(false)).unwrap();
  let f=cad_feature_id(a,"AB");let(fr,mut img)=s.feature(l,f,4).unwrap();img.wkb=cad_wkb(&serde_json::json!({"type":"Point","coordinates":[109.,11.]})).unwrap();
  s.apply(&Batch{operation:Uuid::new_v4(),expected_project:4,edits:vec![Edit{layer:l,feature:f,expected:fr,image:Some(img)}],links:vec![]}).unwrap();
  assert_eq!(reconcile(&s,l,5,Uuid::new_v4(),true),Err("GIS_GEOMETRY_CONFLICT"));assert_eq!(s.revision().unwrap(),5);assert_eq!(s.cad_link(l,5).unwrap().unwrap().asset,a);
  fs::write(&p,drawing(&[("AB",104.),("AC",107.)])).unwrap();
  s.attach_cad_version(Uuid::new_v4(),"cad-native-dxf",&p,5,&digest(&p,MAX).unwrap().1,Some((a,&sha)),&AtomicBool::new(false)).unwrap();
  assert_eq!(reconcile(&s,l,6,Uuid::new_v4(),true),Err("CAD_BRANCH_CONFLICT"));assert_eq!(s.revision().unwrap(),6);
 }
 #[test]fn delete_all_and_recreate_never_reuses_handle(){
  let(_d,s,a,l)=fixture();
  s.apply(&Batch{operation:Uuid::new_v4(),expected_project:3,edits:["AB","AC"].iter().map(|h|Edit{layer:l,feature:cad_feature_id(a,h),expected:1,image:None}).collect(),links:vec![]}).unwrap();
  reconcile(&s,l,4,Uuid::new_v4(),true).unwrap();let link=s.cad_link(l,5).unwrap().unwrap();
  assert_eq!(link.bindings.len(),2);assert_eq!(reconcile(&s,l,5,Uuid::new_v4(),true).unwrap()["direction"],"unchanged");
  let id=Uuid::new_v4();let img=Image{wkb:cad_wkb(&serde_json::json!({"type":"Point","coordinates":[110.,11.]})).unwrap(),attributes:serde_json::json!({})};
  s.apply(&Batch{operation:Uuid::new_v4(),expected_project:5,edits:vec![Edit{layer:l,feature:id,expected:0,image:Some(img)}],links:vec![]}).unwrap();
  reconcile(&s,l,6,Uuid::new_v4(),true).unwrap();
  let lnk=s.cad_link(l,7).unwrap().unwrap();assert_eq!(lnk.bindings.iter().find(|b|b.feature==id).unwrap().handle,"AD");assert!(s.integrity().unwrap());
 }
 #[test]fn referenced_handle_and_stale_revision_fail_closed(){
  let d=tempfile::tempdir().unwrap();let p=d.path().join("src.dxf");let out=d.path().join("out.dxf");
  let src=drawing(&[("AB",106.),("AC",107.)]).replace("0\nEOF\n","0\nSECTION\n2\nOBJECTS\n0\nDICTIONARY\n5\nFF\n350\nAB\n0\nENDSEC\n0\nEOF\n");
  fs::write(&p,src).unwrap();
  assert_eq!(rewrite_set(&p,&out,&HashSet::from(["AB".into()]),&[],&HashSet::new()),Err("CAD_DELETE_REFERENCE_CONFLICT"));
  let(_d,s,_a,l)=fixture();assert_eq!(reconcile(&s,l,2,Uuid::new_v4(),true),Err("STORE_QUERY_FAILED"));
 }
 #[test]fn restore_undo_redo_preserves_ids_and_custom_attributes(){
  let(d,s,a,l)=fixture();let f=cad_feature_id(a,"AB");let added=Uuid::new_v4();
  let w=cad_wkb(&serde_json::json!({"type":"Point","coordinates":[108.,11.]})).unwrap();
  s.apply(&Batch{operation:Uuid::new_v4(),expected_project:3,edits:vec![Edit{layer:l,feature:f,expected:1,image:None},Edit{layer:l,feature:added,expected:0,image:Some(Image{wkb:w,attributes:serde_json::json!({"note":"retain"})})}],links:vec![]}).unwrap();
  reconcile(&s,l,4,Uuid::new_v4(),true).unwrap();let child=s.cad_link(l,5).unwrap().unwrap().asset;
  assert_eq!(s.cad_link_navigation(l,5).unwrap().undo,Some(a));
  restore_version(&s,l,a,5,Uuid::new_v4()).unwrap();
  assert_eq!(s.cad_link_navigation(l,6).unwrap().redo,Some(child));
  assert!(s.feature(l,added,6).is_err());assert!(s.feature(l,f,6).is_ok());
  restore_version(&s,l,child,6,Uuid::new_v4()).unwrap();
  assert!(s.feature(l,f,7).is_err());assert_eq!(s.feature(l,added,7).unwrap().1.attributes["note"],"retain");
  assert_eq!(s.cad_link_history(l,7).unwrap().len(),4);assert_eq!(s.cad_link_navigation(l,7).unwrap().undo,Some(a));assert!(s.cad_link_navigation(l,7).unwrap().redo.is_none());assert!(s.integrity().unwrap());
  assert_eq!(reconcile(&s,l,7,Uuid::new_v4(),true).unwrap()["direction"],"unchanged");
  let usage=s.cad_history_usage(7).unwrap();assert_eq!(usage["aliases"],2);assert!(usage["deduplicated_bytes"].as_u64().unwrap()>0);assert_eq!(usage["physical_payload_bytes"].as_u64().unwrap()*2,usage["logical_bytes"].as_u64().unwrap());
  let id=s.cad_link(l,7).unwrap().unwrap().asset;let dest=d.path().join("alias-materialized.dxf");let meta=s.materialize_asset(id,&dest,&AtomicBool::new(false)).unwrap();assert_eq!(meta.sha256,digest(&dest,MAX).unwrap().1);
  s.checkpoint().unwrap();
 }
 #[test]fn reconcile_all_isolates_conflicting_layers(){
  let(d,s,a,l)=fixture();let p=d.path().join("second.dxf");fs::write(&p,drawing(&[("BB",106.)])).unwrap();
  let b=Uuid::new_v4();let m=Uuid::new_v4();s.attach_cad_version(b,"cad-native-dxf",&p,3,&digest(&p,MAX).unwrap().1,None,&AtomicBool::new(false)).unwrap();
  project_dxf(&s,b,4,Uuid::new_v4(),m,"second").unwrap();register(&s,m,b,5,true).unwrap();
  let f=cad_feature_id(a,"AB");let (fr,mut img)=s.feature(l,f,6).unwrap();img.attributes["cad_handle"]=serde_json::json!("INVALID");
  let other=cad_feature_id(b,"BB");let (rr,mut next)=s.feature(m,other,6).unwrap();next.wkb=cad_wkb(&serde_json::json!({"type":"Point","coordinates":[109.,11.]})).unwrap();
  s.apply(&Batch{operation:Uuid::new_v4(),expected_project:6,edits:vec![Edit{layer:l,feature:f,expected:fr,image:Some(img)},Edit{layer:m,feature:other,expected:rr,image:Some(next)}],links:vec![]}).unwrap();
  let result=reconcile_all(&s,7,&[]).unwrap();assert_eq!(result["revision"],"8");let rows=result["results"].as_array().unwrap();
  assert!(rows.iter().any(|v|v["layer"]==l.to_string()&&v["error"]=="CAD_PROVENANCE_MISMATCH"));
  assert!(rows.iter().any(|v|v["layer"]==m.to_string()&&v["direction"]=="gis_to_cad"));
  let result=reconcile_all(&s,8,&[l]).unwrap();assert_eq!(result["results"].as_array().unwrap().len(),1);assert_eq!(result["revision"],"8");
 }

 #[test]fn mixed_cad_entities_keep_native_identity_and_reject_curve_distortion(){
  let d=tempfile::tempdir().unwrap();let p=d.path().join("mixed.dxf");
  let raw=concat!(
   "0\nSECTION\n2\nBLOCKS\n0\nBLOCK\n2\nB\n10\n0\n20\n0\n0\nLINE\n10\n0\n20\n0\n11\n1\n21\n1\n0\nENDBLK\n0\nENDSEC\n",
   "0\nSECTION\n2\nENTITIES\n",
   "0\nLWPOLYLINE\n5\nAA\n8\n0\n90\n3\n70\n0\n10\n106\n20\n10\n10\n107\n20\n11\n10\n108\n20\n10\n",
   "0\nARC\n5\nAB\n8\n0\n10\n106\n20\n10\n40\n0.25\n50\n0\n51\n90\n",
   "0\nCIRCLE\n5\nAC\n8\n0\n10\n108\n20\n10\n40\n0.25\n",
   "0\nHATCH\n5\nAD\n8\n0\n10\n0\n20\n0\n70\n1\n91\n1\n92\n2\n72\n0\n73\n1\n93\n3\n10\n106\n20\n10\n10\n107\n20\n10\n10\n107\n20\n11\n97\n0\n98\n0\n",
   "0\nINSERT\n5\nAE\n8\n0\n2\nB\n10\n108\n20\n10\n",
   "0\nPOINT\n5\nAF\n8\n0\n10\n105\n20\n10\n",
   "0\nLINE\n5\nB0\n8\n0\n10\n105\n20\n10\n11\n106\n21\n11\n",
   "0\nENDSEC\n0\nEOF\n");
  fs::write(&p,raw).unwrap();
  let s=Store::create(&d.path().join("p.sqlite")).unwrap();let a=Uuid::new_v4();let l=Uuid::new_v4();let hash=digest(&p,MAX).unwrap().1;
  s.attach_cad_version(a,"cad-native-dxf",&p,0,&hash,None,&AtomicBool::new(false)).unwrap();
  assert_eq!(project_dxf(&s,a,1,Uuid::new_v4(),l,"mixed").unwrap().count,7);
  register(&s,l,a,2,true).unwrap();
  let cad=crate::resource_files::Cad::open_linked(&p).unwrap();let mut edits=Vec::new();
  for f in cad.features(){
   let h=get_handle(f).unwrap();let id=cad_feature_id(a,h);let(fr,mut img)=s.feature(l,id,3).unwrap();
   let mut g=f["geometry"].clone();
   fn shift(g:&mut Value){
    fn coords(v:&mut Value){if let Some(a)=v.as_array_mut(){if a.len()==2&&a[0].is_number(){a[0]=serde_json::json!(a[0].as_f64().unwrap()+0.1);a[1]=serde_json::json!(a[1].as_f64().unwrap()+0.2)}else{for p in a{coords(p)}}}}
    if g["type"]=="GeometryCollection"{for p in g["geometries"].as_array_mut().unwrap(){shift(p)}}else{coords(&mut g["coordinates"])}
   }
   shift(&mut g);img.wkb=cad_wkb(&g).unwrap();edits.push(Edit{layer:l,feature:id,expected:fr,image:Some(img)});
  }
  s.apply(&Batch{operation:Uuid::new_v4(),expected_project:3,edits,links:vec![]}).unwrap();
  reconcile(&s,l,4,Uuid::new_v4(),true).unwrap();
  let link=s.cad_link(l,5).unwrap().unwrap();let path=d.path().join("after.dxf");
  s.materialize_asset(link.asset,&path,&AtomicBool::new(false)).unwrap();
  let after=crate::resource_files::Cad::open_linked(&path).unwrap();
  for (before,f) in cad.features().iter().zip(after.features()){assert_eq!(before["properties"],f["properties"]);let id=cad_feature_id(a,get_handle(f).unwrap());assert_eq!(s.feature(l,id,5).unwrap().1.wkb,cad_wkb(&f["geometry"]).unwrap())}
  // Native radius edit propagates forward without rewriting the circle as a polyline.
  let edit=d.path().join("radius.dxf");cad_preview::edit(&path,&edit,"AC",&cad_preview::CadEdit::Radius{radius:0.5}).unwrap();
  let child=Uuid::new_v4();let sha=digest(&edit,MAX).unwrap().1;let parent_sha=digest(&path,MAX).unwrap().1;
  s.attach_cad_version(child,"cad-native-dxf",&edit,5,&sha,Some((link.asset,&parent_sha)),&AtomicBool::new(false)).unwrap();
  assert_eq!(reconcile(&s,l,6,Uuid::new_v4(),true).unwrap()["direction"],"cad_to_gis");
  let f=cad_feature_id(a,"AC");let(fr,mut img)=s.feature(l,f,7).unwrap();
  let parsed=ovg_spatial::parse_xy_wkb(&img.wkb,&ovg_spatial::ValidationLimits::default()).unwrap();let mut g=ovg_spatial::to_geojson(&parsed.geometry);
  g["coordinates"][1][0]=serde_json::json!(109.5);img.wkb=cad_wkb(&g).unwrap();
  s.apply(&Batch{operation:Uuid::new_v4(),expected_project:7,edits:vec![Edit{layer:l,feature:f,expected:fr,image:Some(img)}],links:vec![]}).unwrap();
  assert_eq!(reconcile(&s,l,8,Uuid::new_v4(),true),Err("CAD_CURVE_REQUIRES_NATIVE_EDIT"));assert_eq!(s.revision().unwrap(),8);assert!(s.integrity().unwrap());
 }

 #[test]fn projected_crs_roundtrip_keeps_native_drawing_and_persists_epsg(){
  let d=tempfile::tempdir().unwrap();let p=d.path().join("mercator.dxf");
  let wgs=serde_json::json!({"type":"Point","coordinates":[106.7,11.0]});
  let native=crate::resource_files::map_crs(&wgs,4326,3857).unwrap();
  let x=native["coordinates"][0].as_f64().unwrap();let y=native["coordinates"][1].as_f64().unwrap();
  fs::write(&p,format!("0\nSECTION\n2\nENTITIES\n0\nPOINT\n5\nAB\n8\n0\n10\n{x}\n20\n{y}\n0\nENDSEC\n0\nEOF\n")).unwrap();
  let s=Store::create(&d.path().join("p.sqlite")).unwrap();let a=Uuid::new_v4();let l=Uuid::new_v4();let hash=digest(&p,MAX).unwrap().1;
  s.attach_cad_version(a,"cad-native-dxf",&p,0,&hash,None,&AtomicBool::new(false)).unwrap();
  assert!(project_dxf(&s,a,1,Uuid::new_v4(),Uuid::new_v4(),"wrong").is_err());
  assert!(project_dxf_crs(&s,a,1,Uuid::new_v4(),Uuid::new_v4(),"unknown",999999).is_err());
  assert_eq!(crate::resource_files::map_crs(&serde_json::json!({"type":"Point","coordinates":[106.9,21.0]}),4756,4326),Err("CAD_CRS_OPERATION_NOT_APPROVED"));
  project_dxf_crs(&s,a,1,Uuid::new_v4(),l,"mercator",3857).unwrap();
  assert!(register_crs(&s,l,a,2,true,4326).is_err());register_crs(&s,l,a,2,true,3857).unwrap();
  let f=cad_feature_id(a,"AB");let(fr,mut img)=s.feature(l,f,3).unwrap();
  assert_eq!(img.attributes["cad_source_epsg"],3857);
  let desired=serde_json::json!({"type":"Point","coordinates":[106.71,11.01]});img.wkb=cad_wkb(&desired).unwrap();
  s.apply(&Batch{operation:Uuid::new_v4(),expected_project:3,edits:vec![Edit{layer:l,feature:f,expected:fr,image:Some(img)}],links:vec![]}).unwrap();
  reconcile(&s,l,4,Uuid::new_v4(),true).unwrap();let link=s.cad_link(l,5).unwrap().unwrap();assert_eq!(link.source_epsg,3857);
  let dest=d.path().join("native.dxf");s.materialize_asset(link.asset,&dest,&AtomicBool::new(false)).unwrap();
  let raw=crate::resource_files::Cad::open_native(&dest).unwrap();assert!(raw.features()[0]["geometry"]["coordinates"][0].as_f64().unwrap()>1e6);
  let proj=raw.project(3857).unwrap();assert!(matching_geometry_tol(&proj.features()[0]["geometry"],&desired,1e-9).unwrap());
  assert!(s.integrity().unwrap());s.checkpoint().unwrap();drop(s);
  let s=Store::reopen(&d.path().join("p.sqlite")).unwrap();assert_eq!(s.cad_link(l,5).unwrap().unwrap().source_epsg,3857);
 }
 #[test]fn create_polyline_from_gis_in_modern_drawing(){
  let d=tempfile::tempdir().unwrap();let p=d.path().join("modern.dxf");
  let raw=concat!("0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1015\n9\n$HANDSEED\n5\nAC\n0\nENDSEC\n",
   "0\nSECTION\n2\nTABLES\n0\nTABLE\n2\nBLOCK_RECORD\n0\nBLOCK_RECORD\n5\n10\n2\n*Model_Space\n0\nENDTAB\n0\nENDSEC\n",
   "0\nSECTION\n2\nENTITIES\n0\nPOINT\n5\nAB\n330\n10\n100\nAcDbEntity\n8\n0\n100\nAcDbPoint\n10\n106\n20\n11\n0\nENDSEC\n0\nEOF\n");
  fs::write(&p,raw).unwrap();let s=Store::create(&d.path().join("p.sqlite")).unwrap();let a=Uuid::new_v4();let l=Uuid::new_v4();let hash=digest(&p,MAX).unwrap().1;
  s.attach_cad_version(a,"cad-native-dxf",&p,0,&hash,None,&AtomicBool::new(false)).unwrap();project_dxf(&s,a,1,Uuid::new_v4(),l,"modern").unwrap();register(&s,l,a,2,true).unwrap();
  let f=Uuid::new_v4();let g=serde_json::json!({"type":"LineString","coordinates":[[106.,10.],[107.,11.],[108.,10.]]});
  s.apply(&Batch{operation:Uuid::new_v4(),expected_project:3,edits:vec![Edit{layer:l,feature:f,expected:0,image:Some(Image{wkb:cad_wkb(&g).unwrap(),attributes:serde_json::json!({})})}],links:vec![]}).unwrap();
  reconcile(&s,l,4,Uuid::new_v4(),true).unwrap();let img=s.feature(l,f,5).unwrap().1;
  assert_eq!(img.attributes["cad_entity"],"LWPOLYLINE");assert_eq!(img.wkb,cad_wkb(&g).unwrap());
  let link=s.cad_link(l,5).unwrap().unwrap();let q=d.path().join("next.dxf");s.materialize_asset(link.asset,&q,&AtomicBool::new(false)).unwrap();
  let raw=fs::read_to_string(q).unwrap();assert!(raw.contains("AcDbPolyline"));assert!(raw.contains("330\n10\n"));assert!(s.integrity().unwrap());
 }

 #[test]fn native_creation_publishes_original_uuid_and_attributes_atomically(){
  let d=tempfile::tempdir().unwrap();let p=d.path().join("base.dxf");let next=d.path().join("native-output.dxf");
  let raw="0\nSECTION\n2\nENTITIES\n0\nPOINT\n5\nAB\n8\n0\n10\n106\n20\n11\n0\nENDSEC\n0\nEOF\n";
  fs::write(&p,raw).unwrap();let s=Store::create(&d.path().join("p.sqlite")).unwrap();let a=Uuid::new_v4();let l=Uuid::new_v4();let hash=digest(&p,MAX).unwrap().1;
  s.attach_cad_version(a,"cad-native-dxf",&p,0,&hash,None,&AtomicBool::new(false)).unwrap();project_dxf(&s,a,1,Uuid::new_v4(),l,"native").unwrap();register(&s,l,a,2,false).unwrap();
  let f=Uuid::new_v4();let g=serde_json::json!({"type":"Point","coordinates":[107.,12.]});
  s.apply(&Batch{operation:Uuid::new_v4(),expected_project:3,edits:vec![Edit{layer:l,feature:f,expected:0,image:Some(Image{wkb:cad_wkb(&g).unwrap(),attributes:serde_json::json!({"farm":"A"})})}],links:vec![]}).unwrap();
  assert!(native_create_preflight(&s,l,a,f,4,4326).is_ok());
  let edited=raw.replace("0\nENDSEC","0\nPOINT\n5\nAC\n8\n0\n10\n108\n20\n12\n0\nENDSEC");
  fs::write(&next,&edited).unwrap();let bad=digest(&next,MAX).unwrap().1;
  assert_eq!(publish_native_creation(&s,l,a,f,4,4326,&next,&bad,"AC","POINT"),Err("CAD_CREATE_GEOMETRY_CHANGED"));
  assert_eq!(s.revision().unwrap(),4);assert_eq!(s.assets().unwrap().len(),1);
  fs::write(&next,edited.replace("10\n108","10\n107")).unwrap();let sha=digest(&next,MAX).unwrap().1;
  let receipt=publish_native_creation(&s,l,a,f,4,4326,&next,&sha,"AC","POINT").unwrap();assert_eq!(receipt["feature"],f.to_string());
  let link=s.cad_link(l,5).unwrap().unwrap();assert_eq!(link.bindings.iter().find(|b|b.handle=="AC").unwrap().feature,f);
  let (_,img)=s.feature(l,f,5).unwrap();assert_eq!(img.attributes["farm"],"A");assert_eq!(img.attributes["cad_handle"],"AC");assert_eq!(img.wkb,cad_wkb(&g).unwrap());
  assert!(s.integrity().unwrap());assert_eq!(s.assets().unwrap().len(),2);
  assert!(publish_native_creation(&s,l,a,f,4,4326,&next,&sha,"AC","POINT").is_err());
  let before=serde_json::json!({"type":"Polygon","coordinates":[[[0.,0.],[1.,0.],[0.,1.],[0.,0.]]]});
  let after=serde_json::json!({"type":"Polygon","coordinates":[[[1.,0.],[0.,0.],[0.,1.],[1.,0.]]]});
  assert!(ring_equivalent(&before,&after,1e-11).unwrap());
 }

}
