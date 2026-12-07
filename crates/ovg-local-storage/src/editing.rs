//! Atomic, persisted local edit commands. Undo/redo create new journal revisions.
use super::{LocalStore,Mutation,Error,unpack};
use ovg_mobile_engine::{edit,attributes};
use rusqlite::{params,OptionalExtension,Transaction,TransactionBehavior};
use serde::{Serialize,Deserialize};
use serde_json::{Value,json};
use uuid::Uuid;
/// Bounds of one edit command, which is one undo step.
const MAX_STEP_EDITS:usize=32;
const MAX_STEP_BYTES:usize=2*1024*1024;
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq)]
struct Image{wkb:Vec<u8>,attributes:Value}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq)]
struct Change{id:Uuid,image:Option<Image>}
#[derive(Clone,Debug,Serialize,Deserialize)]
pub struct Edit{pub feature_id:Uuid,pub expected_revision:u64,pub wkb:Option<Vec<u8>>,pub attributes:Value}
fn read(tx:&Transaction<'_>,srid:u32,id:Uuid)->Result<(u64,Option<Image>),Error>{
 let rev=tx.query_row("SELECT revision FROM ovg_feature_revision WHERE stable_id=?1",[id.to_string()],|r|r.get::<_,u64>(0)).optional()?.unwrap_or(0);
 let row=tx.query_row("SELECT geom,attributes FROM features WHERE stable_id=?1",[id.to_string()],|r|Ok((r.get::<_,Vec<u8>>(0)?,r.get::<_,String>(1)?))).optional()?;
 let img=row.map(|(g,a)|->Result<Image,Error>{Ok(Image{wkb:unpack(srid,&g)?.to_vec(),attributes:serde_json::from_str(&a).map_err(|_|Error::Invalid)?})}).transpose()?;
 Ok((rev,img))
}
pub(super) fn schema(tx:&Transaction<'_>)->Result<Option<Vec<attributes::Field>>,Error>{
 let s:Option<String>=tx.prepare_cached("SELECT fields_json FROM ovg_attribute_schema WHERE singleton=1")?.query_row([],|r|r.get(0)).optional()?;
 s.map(|s|serde_json::from_str(&s).map_err(|_|Error::Invalid)).transpose()
}
impl LocalStore{
 pub(super) fn validate_attributes_in(tx:&Transaction<'_>,attrs:&Value)->Result<(),Error>{
    if let Some(fields)=schema(tx)?{attributes::validate(&fields,attrs).map_err(|_|Error::Invalid)?;}Ok(())
 }
 pub fn attribute_schema_json(&self)->Result<String,Error>{
    let mut db=self.lock()?;
    let tx=db.transaction()?;
    let fields=schema(&tx)?;
    serde_json::to_string(&fields).map_err(|_|Error::Invalid)
 }
 pub fn set_attribute_schema(&self,fields:&[attributes::Field])->Result<(),Error>{
    attributes::validate_schema(fields).map_err(|_|Error::Invalid)?;
    let mut db=self.lock()?;let tx=db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    {let mut stmt=tx.prepare("SELECT attributes FROM features")?;let mut rows=stmt.query([])?;
     while let Some(r)=rows.next()?{let v:Value=serde_json::from_str(&r.get::<_,String>(0)?).map_err(|_|Error::Invalid)?;attributes::validate(fields,&v).map_err(|_|Error::Conflict)?;}}
    let text=serde_json::to_string(fields).map_err(|_|Error::Invalid)?;
    tx.execute("INSERT INTO ovg_attribute_schema VALUES(1,?1) ON CONFLICT(singleton) DO UPDATE SET fields_json=excluded.fields_json",[text])?;
    tx.execute("DELETE FROM ovg_edit_history",[])?;tx.commit()?;Ok(())
 }
 pub fn attribute_page(&self, after: i64, limit: u32, contains: &str) -> Result<String, Error> {
    self.attribute_page_with_cursor(after, limit, contains).map(|(rows, _)| rows)
 }

 pub fn attribute_page_with_cursor(&self, after: i64, limit: u32, contains: &str) -> Result<(String, Option<i64>), Error> {
    if after < 0 || limit == 0 || limit > 200 || contains.len() > 128 {
        return Err(Error::Invalid);
    }
    let db = self.lock()?;
    let mut stmt = db.prepare("SELECT fid,stable_id,revision,attributes FROM features WHERE fid>?1 AND instr(lower(attributes),lower(?2))>0 ORDER BY fid LIMIT ?3")?;
    let mut rows = stmt.query(params![after, contains, limit + 1])?;
    let mut out = Vec::new();
    let mut size = 0;
    let mut last_fid = None;
    let mut next = None;
    while let Some(row) = rows.next()? {
        if out.len() == limit as usize {
            next = last_fid;
            break;
        }
        let attributes: String = row.get(3)?;
        size += attributes.len();
        if size > 1024 * 1024 {
            if last_fid.is_none() { return Err(Error::Limit); }
            next = last_fid;
            break;
        }
        let fid: i64 = row.get(0)?;
        out.push(json!({
            "fid": fid, "id": row.get::<_, String>(1)?, "revision": row.get::<_, u64>(2)?,
            "attributes": serde_json::from_str::<Value>(&attributes).map_err(|_| Error::Invalid)?
        }));
        last_fid = Some(fid);
    }
    Ok((serde_json::to_string(&out).map_err(|_| Error::Invalid)?, next))
 }
 pub fn feature_json(&self,id:Uuid)->Result<String,Error>{
    let mut db=self.lock()?;let tx=db.transaction()?;
    let (revision,img)=read(&tx,self.srid,id)?;let img=img.ok_or(Error::Conflict)?;
    let limits=ovg_spatial::ValidationLimits::default();
    let geometry=ovg_spatial::parse_xy_wkb(&super::to_wgs84(self.srid,&img.wkb)?,&limits).map_err(|_|Error::Invalid)?;
    // SPEC 101: identify also shows the coordinates a non-WGS 84 layer actually stores.
    let native=if self.srid==4326{None}else{Some(ovg_spatial::parse_xy_wkb(&img.wkb,&limits).map_err(|_|Error::Invalid)?)};
    let mut v=json!({"id":id,"revision":revision,"geometry":ovg_spatial::to_geojson(&geometry.geometry),"attributes":img.attributes});
    if let Some(n)=native{v["native"]=json!({"crs":self.srid,"geometry":ovg_spatial::to_geojson(&n.geometry)});}
    Ok(v.to_string())
 }
 /// Interactive edit from the map: geometry in WGS 84. A store in another CRS takes each
 /// moved vertex through the national route and keeps untouched vertices exactly.
 pub fn commit_edit(&self,command:Uuid,edits:&[Edit])->Result<(),Error>{
    let mut db=self.lock()?;let tx=db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if self.srid==4326{self.commit_in(&tx,command,edits)?;}
    else{
      let native=edits.iter().map(|e|->Result<Edit,Error>{
        let Some(w)=&e.wkb else{return Ok(e.clone())};
        edit::validate(w).map_err(|_|Error::Invalid)?;
        let own=read(&tx,self.srid,e.feature_id)?.1;
        let near=self.neighbours(&tx,w,own.as_ref().map(|i|i.wkb.as_slice()))?;
        let stored:Vec<&[u8]>=own.iter().map(|i|i.wkb.as_slice()).chain(near.iter().map(Vec::as_slice)).collect();
        let wkb=ovg_mobile_engine::crs::edit_to_layer_crs(w,self.srid,&stored).map_err(|e|match e{
          ovg_mobile_engine::Error::Spatial(c) if c=="TRANSFORMATION_OUT_OF_AREA"=>Error::OutOfArea,
          _=>Error::Invalid,
        })?;
        Ok(Edit{wkb:Some(wkb),..e.clone()})
      }).collect::<Result<Vec<_>,_>>()?;
      self.commit_in(&tx,command,&native)?;
    }
    tx.commit()?;Ok(())
 }
 /// Stored geometries (store CRS) whose index box holds a vertex of the sketch `wkb` (WGS 84):
 /// the features a sketch vertex may have been snapped to.
 fn neighbours(&self,tx:&Transaction<'_>,wkb:&[u8],own:Option<&[u8]>)->Result<Vec<Vec<u8>>,Error>{
    // A snapped vertex is a stored vertex after the native -> WGS 84 -> native round trip (< 1 cm).
    let tol=if self.srid==4756{1e-6}else{0.1};
    let mut hit=tx.prepare("SELECT id FROM rtree_features_geom WHERE maxx>=?1 AND minx<=?2 AND maxy>=?3 AND miny<=?4")?;
    let mut fids=std::collections::BTreeSet::new();
    'vertices: for [x,y] in ovg_mobile_engine::crs::vertices_in(wkb,self.srid,own).map_err(|_|Error::Invalid)?{
        for fid in hit.query_map(params![x-tol,x+tol,y-tol,y+tol],|r|r.get::<_,i64>(0))?{
            fids.insert(fid?);
            // shortcut: at most 512 candidate features per edit; ample for vertex snapping.
            if fids.len()>=512{break 'vertices}
        }
    }
    let mut geom=tx.prepare("SELECT geom FROM features WHERE fid=?1")?;
    fids.into_iter().map(|fid|->Result<Vec<u8>,Error>{let g:Vec<u8>=geom.query_row([fid],|r|r.get(0))?;Ok(unpack(self.srid,&g)?.to_vec())}).collect()
 }
 /// One undo step from geometry already in the store CRS.
 fn commit_stored(&self,command:Uuid,edits:&[Edit])->Result<(),Error>{
    let mut db=self.lock()?;let tx=db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    self.commit_in(&tx,command,edits)?;tx.commit()?;Ok(())
 }
 /// Edit rules (geometry family, validity, regional extent) apply to the map image.
 fn validate_edit(&self,wkb:&[u8])->Result<(),Error>{
    edit::validate(&super::to_wgs84(self.srid,wkb)?).map(|_|()).map_err(|_|Error::Invalid)
 }
 /// Attribute-only rewrite of many rows in one transaction: every row is saved or none is.
 /// Geometry is kept. Rows are grouped into undo steps within the bounds of one edit command.
 pub fn update_attributes_batch(&self,rows:Vec<(Uuid,u64,Value)>)->Result<(),Error>{
    let mut db=self.lock()?;let tx=db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let (mut step,mut bytes)=(Vec::new(),0usize);
    for (id,expected,attributes) in rows{
      let (rev,img)=read(&tx,self.srid,id)?;
      if rev!=expected{return Err(Error::Conflict);}
      let img=img.ok_or(Error::Conflict)?;
      // The same size commit_in counts: the stored image plus the new one.
      let n=2*img.wkb.len()+img.attributes.to_string().len()+attributes.to_string().len();
      if step.len()==MAX_STEP_EDITS||(!step.is_empty()&&bytes+n>MAX_STEP_BYTES){self.commit_in(&tx,Uuid::new_v4(),&std::mem::take(&mut step))?;bytes=0;}
      bytes+=n;step.push(Edit{feature_id:id,expected_revision:rev,wkb:Some(img.wkb),attributes});
    }
    self.commit_in(&tx,Uuid::new_v4(),&step)?;tx.commit()?;Ok(())
 }
 /// `edits` carry geometry in the store CRS.
 fn commit_in(&self,tx:&Transaction<'_>,command:Uuid,edits:&[Edit])->Result<(),Error>{
    if command.is_nil()||edits.is_empty()||edits.len()>MAX_STEP_EDITS{return Err(Error::Invalid);}
    if tx.query_row("SELECT 1 FROM ovg_edit_command WHERE command_id=?1",[command.to_string()],|r|r.get::<_,i32>(0)).optional()?.is_some(){return Err(Error::Reused);}
    let mut ids=std::collections::HashSet::new();let mut before=Vec::new();let mut after=Vec::new();let mut bytes=0usize;
    for e in edits{
      if !ids.insert(e.feature_id)||e.feature_id.is_nil(){return Err(Error::Invalid);}
      let (rev,img)=read(tx,self.srid,e.feature_id)?;
      if rev!=e.expected_revision{return Err(Error::Conflict);}
      if let Some(w)=&e.wkb{self.validate_edit(w)?;}
      bytes+=img.as_ref().map_or(0,|i|i.wkb.len()+i.attributes.to_string().len())+e.wkb.as_ref().map_or(0,Vec::len)+e.attributes.to_string().len();
      if bytes>MAX_STEP_BYTES{return Err(Error::Limit);}
      before.push(Change{id:e.feature_id,image:img});
      let m=Mutation{operation_id:Uuid::new_v4(),feature_id:e.feature_id,expected_revision:rev,wkb:e.wkb.clone(),attributes:e.attributes.clone()};
      self.apply_in(tx,&m)?;
      after.push(Change{id:e.feature_id,image:read(tx,self.srid,e.feature_id)?.1});
    }
    tx.execute("INSERT INTO ovg_edit_command(command_id) VALUES(?1)",[command.to_string()])?;
    tx.execute("DELETE FROM ovg_edit_history WHERE applied=0",[])?;
    tx.execute("INSERT INTO ovg_edit_history(command_id,before_json,after_json,applied) VALUES(?1,?2,?3,1)",params![command.to_string(),serde_json::to_string(&before).map_err(|_|Error::Invalid)?,serde_json::to_string(&after).map_err(|_|Error::Invalid)?])?;
    tx.execute("DELETE FROM ovg_edit_history WHERE seq NOT IN (SELECT seq FROM ovg_edit_history ORDER BY seq DESC LIMIT 64)",[])?;
    Ok(())
 }
 /// Replace geometry without changing attributes, geometry type or optimistic revision.
 pub fn replace_geometry_json(&self,id:Uuid,expected:u64,geometry:&Value)->Result<(),Error>{
    if geometry.to_string().len()>512*1024{return Err(Error::Limit);}
    if geometry.as_object().ok_or(Error::Invalid)?.keys().any(|k|!matches!(k.as_str(),"type"|"coordinates")){return Err(Error::Invalid);}
    super::vector::strict_coords(&geometry["coordinates"],0)?;
    let (revision,image)={let mut db=self.lock()?;let tx=db.transaction()?;read(&tx,self.srid,id)?};
    if revision!=expected{return Err(Error::Conflict);}
    let image=image.ok_or(Error::Conflict)?;
    let limits=ovg_spatial::ValidationLimits{max_vertices:4096,max_rings_per_polygon:128,max_nesting_depth:4};
    let before=ovg_spatial::parse_xy_wkb(&image.wkb,&limits).map_err(|_|Error::Invalid)?;
    if ovg_spatial::to_geojson(&before.geometry)["type"]!=geometry["type"]{return Err(Error::Invalid);}
    let after=ovg_spatial::parse_geojson(geometry,&limits).map_err(|_|Error::Invalid)?;
    let wkb=ovg_spatial::encode_wkb(&after,None).map_err(|_|Error::Invalid)?;
    edit::validate(&wkb).map_err(|_|Error::Invalid)?;
    self.commit_edit(Uuid::new_v4(),&[Edit{feature_id:id,expected_revision:expected,wkb:Some(wkb),attributes:image.attributes}])
 }
 /// Update attributes only, preserving authoritative geometry and requiring the displayed revision.
 pub fn update_attributes(&self,id:Uuid,expected:u64,attrs:Value)->Result<(),Error>{
    let (revision,image)={let mut db=self.lock()?;let tx=db.transaction()?;read(&tx,self.srid,id)?};
    if revision!=expected{return Err(Error::Conflict);}
    let image=image.ok_or(Error::Conflict)?;
    self.commit_stored(Uuid::new_v4(),&[Edit{feature_id:id,expected_revision:expected,wkb:Some(image.wkb),attributes:attrs}])
 }
 /// Both children are committed atomically; source retains its ID.
 pub fn split_feature(&self,id:Uuid,expected:u64,index:usize)->Result<Uuid,Error>{
    let (revision,image)={let mut db=self.lock()?;let tx=db.transaction()?;read(&tx,self.srid,id)?};
    if revision!=expected{return Err(Error::Conflict);}
    let image=image.ok_or(Error::Conflict)?;
    // Line rules are in WGS 84; a store in another CRS works on the map image, and every
    // output vertex is an input vertex, so it returns to its stored coordinates exactly.
    let (a,b)=if self.srid==4326{edit::split_line(&image.wkb,index).map_err(|_|Error::Invalid)?}else{
      let (a,b)=edit::split_line(&super::to_wgs84(self.srid,&image.wkb)?,index).map_err(|_|Error::Invalid)?;
      let back=|g:&[u8]|ovg_mobile_engine::crs::edit_to_layer_crs(g,self.srid,&[image.wkb.as_slice()]).map_err(|_|Error::Invalid);
      (back(&a)?,back(&b)?)
    };
    let child=Uuid::new_v4();
    self.commit_stored(Uuid::new_v4(),&[
        Edit{feature_id:id,expected_revision:expected,wkb:Some(a),attributes:image.attributes.clone()},
        Edit{feature_id:child,expected_revision:0,wkb:Some(b),attributes:image.attributes}
    ])?;
    Ok(child)
 }
 /// Explicitly choose survivor ID and reject unequal attributes rather than lose fields.
 pub fn merge_features(&self,a:Uuid,ar:u64,b:Uuid,br:u64)->Result<(),Error>{
    if a==b{return Err(Error::Invalid);}
    let ((ra,ia),(rb,ib))={let mut db=self.lock()?;let tx=db.transaction()?;(read(&tx,self.srid,a)?,read(&tx,self.srid,b)?)};
    if ra!=ar||rb!=br{return Err(Error::Conflict);}
    let ia=ia.ok_or(Error::Conflict)?;let ib=ib.ok_or(Error::Conflict)?;
    if ia.attributes!=ib.attributes{return Err(Error::Conflict);}
    let wkb=if self.srid==4326{edit::merge_lines(&ia.wkb,&ib.wkb).map_err(|_|Error::Invalid)?}else{
      let m=edit::merge_lines(&super::to_wgs84(self.srid,&ia.wkb)?,&super::to_wgs84(self.srid,&ib.wkb)?).map_err(|_|Error::Invalid)?;
      ovg_mobile_engine::crs::edit_to_layer_crs(&m,self.srid,&[ia.wkb.as_slice(),ib.wkb.as_slice()]).map_err(|_|Error::Invalid)?
    };
    self.commit_stored(Uuid::new_v4(),&[
        Edit{feature_id:a,expected_revision:ar,wkb:Some(wkb),attributes:ia.attributes},
        Edit{feature_id:b,expected_revision:br,wkb:None,attributes:json!({})}
    ])
 }
 pub fn history_step(&self,redo:bool)->Result<bool,Error>{
    let mut db=self.lock()?;let tx=db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let sql=if redo{"SELECT seq,before_json,after_json FROM ovg_edit_history WHERE applied=0 ORDER BY seq ASC LIMIT 1"}else{"SELECT seq,before_json,after_json FROM ovg_edit_history WHERE applied=1 ORDER BY seq DESC LIMIT 1"};
    let row=tx.query_row(sql,[],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?))).optional()?;
    let Some((seq,b,a))=row else{return Ok(false)};
    let b:Vec<Change>=serde_json::from_str(&b).map_err(|_|Error::Invalid)?;let a:Vec<Change>=serde_json::from_str(&a).map_err(|_|Error::Invalid)?;
    let (from,to)=if redo{(b,a)}else{(a,b)};
    if from.len()!=to.len(){return Err(Error::Invalid);}
    for (f,t) in from.iter().zip(to.iter()){
      let (rev,current)=read(&tx,self.srid,f.id)?;
      if f.id!=t.id||current!=f.image{return Err(Error::Conflict);}
      if current==t.image{continue;}
      if let Some(img)=&t.image{self.validate_edit(&img.wkb)?;}
      self.apply_in(&tx,&Mutation{operation_id:Uuid::new_v4(),feature_id:f.id,expected_revision:rev,wkb:t.image.as_ref().map(|i|i.wkb.clone()),attributes:t.image.as_ref().map(|i|i.attributes.clone()).unwrap_or_else(||json!({}))})?;
    }
    tx.execute("UPDATE ovg_edit_history SET applied=?1 WHERE seq=?2",params![redo,seq])?;
    tx.commit()?;Ok(true)
 }
 pub fn snap_local(&self,x:f64,y:f64,tolerance_m:f64)->Result<String,Error>{
    self.snap_local_excluding(x,y,tolerance_m,None)
 }
 pub fn snap_local_excluding(&self,x:f64,y:f64,tolerance_m:f64,exclude:Option<Uuid>)->Result<String,Error>{
    if !x.is_finite()||!y.is_finite()||x.abs()>180.||y.abs()>85.||!tolerance_m.is_finite()||tolerance_m<=0.||tolerance_m>100.{return Err(Error::Invalid);}
    let dx=tolerance_m/(110000.*y.to_radians().cos());let dy=tolerance_m/110000.;
    let bbox=[x-dx,y-dy,x+dx,y+dy];
    if bbox[0]< -180.||bbox[2]>180.{return Err(Error::Unsupported);}
    let mut db=self.lock()?;let tx=db.transaction()?;
    let rows=self.query_in(&tx,bbox,0,257)?;let last=rows.last().map_or(0,|r|r.0);
    if rows.len()>256||!self.query_in(&tx,bbox,last,1)?.is_empty(){return Err(Error::Limit);}
    let mut best:Option<(Uuid,u64,edit::Snap)>=None;
    for (_,f) in rows{
      if exclude==Some(f.feature_id){continue;}
      if let Some(hit)=edit::snap(&f.wkb,x,y,tolerance_m).map_err(|_|Error::Invalid)?{
        if best.as_ref().is_none_or(|(_,_,b)|hit.distance_m<b.distance_m-1e-9||((hit.distance_m-b.distance_m).abs()<=1e-9&&hit.vertex&&!b.vertex)){
          best=Some((f.feature_id,f.revision,hit));
        }
      }
    }
    Ok(match best{Some((id,rev,s))=>json!({"feature_id":id,"revision":rev,"x":s.x,"y":s.y,"distance_m":s.distance_m,"vertex":s.vertex}),None=>Value::Null}.to_string())
 }
}
