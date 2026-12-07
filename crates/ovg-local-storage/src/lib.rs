//! Independent local GeoPackage only. Managed data must never enter this plaintext adapter.
use ovg_spatial::{encode_wkb, parse_xy_wkb, validate_geometry, BBox, ValidationLimits};
use rusqlite::{functions::FunctionFlags, params, Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fs, path::Path, sync::Mutex, time::Duration};
use uuid::Uuid;

const APP_ID: i32 = 0x47504b47;
const VERSION: i32 = 10300;
const MAX_GEOMETRY: usize = 4 * 1024 * 1024;
const MAX_ATTRIBUTES: usize = 256 * 1024;
const MIN_QUOTA: u64 = 4 * 1024 * 1024;
const MAX_QUOTA: u64 = 64 * 1024 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("INVALID_LOCAL_DATA")] Invalid,
    #[error("REVISION_CONFLICT")] Conflict,
    #[error("OPERATION_ID_REUSED")] Reused,
    #[error("UNSUPPORTED_DATABASE")] Unsupported,
    #[error("STORAGE_LIMIT")] Limit,
    #[error("STORAGE_UNAVAILABLE")] Unavailable,
    /// A vertex outside the area of use of the national route to the store CRS (SPEC 101).
    #[error("TRANSFORMATION_OUT_OF_AREA")] OutOfArea,
    #[error("DATABASE_ERROR")] Db(#[from] rusqlite::Error),
    #[error("IO_ERROR")] Io(#[from] std::io::Error),
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Mutation {
    pub operation_id: Uuid,
    pub feature_id: Uuid,
    pub expected_revision: u64,
    pub wkb: Option<Vec<u8>>,
    pub attributes: serde_json::Value,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipt { pub revision: u64, pub replayed: bool }
#[derive(Debug)]
pub struct Feature { pub feature_id: Uuid, pub revision: u64, pub wkb: Vec<u8>, pub attributes: serde_json::Value }
/// One layer store in one storage CRS (ADR-016). Mobile and every store opened by `open`
/// on an empty file use EPSG:4326; Desktop `create` may choose another exchange CRS.
/// Storage writes (`apply`, `apply_batch`) take WKB in the store CRS. Display and
/// interactive edits (`query`, viewport, `feature_json`, `commit_edit`, snapping)
/// speak WGS 84, and the store converts on the national route.
pub struct LocalStore { db: Mutex<Connection>, srid: u32 }

pub mod vector;
pub mod mbtiles;
pub mod editing;
pub mod survey;
pub mod media;
mod exchange;
const GPKG_CORE: &str = include_str!("geopackage_core.sql");
const SCHEMA: &str = concat!(include_str!("geopackage_core.sql"), include_str!("schema.sql"));
fn wkb_bbox(wkb:&[u8])->Result<BBox,Error>{
    if wkb.len()>MAX_GEOMETRY {return Err(Error::Limit);}
    let geom=parse_xy_wkb(wkb,&ValidationLimits::default()).map_err(|_|Error::Invalid)?;
    Ok(validate_geometry(&geom.geometry,&ValidationLimits::default()).map_err(|_|Error::Invalid)?.bbox)
}
fn parse_geometry(srid:u32,blob:&[u8]) -> Result<(Vec<u8>,BBox),Error> {
    if blob.len()>MAX_GEOMETRY {return Err(Error::Limit);}
    let geom=parse_xy_wkb(blob,&ValidationLimits::default()).map_err(|_|Error::Invalid)?;
    if geom.srid.is_some_and(|s|s!=srid){return Err(Error::Invalid);}
    let report=validate_geometry(&geom.geometry,&ValidationLimits::default()).map_err(|_|Error::Invalid)?;
    let b=report.bbox;
    if srid==4326 && (b.min_x < -180. || b.max_x > 180. || b.min_y < -90. || b.max_y > 90.) {return Err(Error::Invalid);}
    // Re-encode as plain ISO WKB: SRID is stored in the standard GPKG header.
    let wkb=encode_wkb(&geom.geometry,None).map_err(|_|Error::Invalid)?;
    // Every vertex of another CRS must reach WGS 84 on the national route, so display never fails.
    if srid!=4326 {ovg_mobile_engine::crs::transform_wkb(&wkb,srid,4326).map_err(|_|Error::Invalid)?;}
    Ok((wkb,b))
}
/// WKB in WGS 84, the CRS of every display and edit boundary.
fn to_wgs84(srid:u32,wkb:&[u8])->Result<Vec<u8>,Error>{
    if srid==4326 {return Ok(wkb.to_vec());}
    ovg_mobile_engine::crs::transform_wkb(wkb,srid,4326).map_err(|_|Error::Invalid)
}
/// Envelope in the store CRS of a WGS 84 rectangle, or None when it misses the route area.
/// The rectangle's boundary is sampled a little inside the area (the datum shift moves
/// points by up to ~300 m) and the envelope padded beyond that margin; callers filter
/// the rows exactly in WGS 84 afterwards.
fn native_envelope(srid:u32,b:[f64;4])->Result<Option<[f64;4]>,Error>{
    if srid==4326 {return Ok(Some(b));}
    let [ax0,ay0,ax1,ay1]=ovg_mobile_engine::crs::route_area(srid).ok_or(Error::Unsupported)?;
    if b[2]<ax0||b[0]>ax1||b[3]<ay0||b[1]>ay1 {return Ok(None);}
    const MARGIN:f64=0.005;
    let (cx,cy)=(|x:f64|x.clamp(ax0+MARGIN,ax1-MARGIN),|y:f64|y.clamp(ay0+MARGIN,ay1-MARGIN));
    let (x0,y0,x1,y1)=(cx(b[0]),cy(b[1]),cx(b[2]),cy(b[3]));
    let mut e=[f64::INFINITY,f64::INFINITY,f64::NEG_INFINITY,f64::NEG_INFINITY];
    // An edge sample about every 0.25° (at most 16 segments): between samples an edge sags
    // less than 7 m at 23.4°N (L²·tanφ/8N for L = 28 km), inside the pad below.
    let n=((x1-x0).max(y1-y0)/0.25).ceil().clamp(1.,16.) as u32;
    for i in 0..=n {
        let t=f64::from(i)/f64::from(n);let (x,y)=(x0+(x1-x0)*t,y0+(y1-y0)*t);
        for (px,py) in [(x,y0),(x,y1),(x0,y),(x1,y)] {
            let p=ovg_spatial::transform_national(4326,srid,ovg_spatial::Coord2D::new(px,py)).map_err(|_|Error::Invalid)?;
            e=[e[0].min(p.x),e[1].min(p.y),e[2].max(p.x),e[3].max(p.y)];
        }
    }
    // Covers the sag of sampled edges (1 %) and float noise, plus MARGIN (~550 m or 0.005°)
    // when the box was clamped to the route area.
    let clamped=[x0,y0,x1,y1]!=b;
    let pad=match (srid==4756,clamped) {(true,true)=>0.01,(true,false)=>1e-4,(false,true)=>1000.,(false,false)=>10.};
    let (px,py)=((e[2]-e[0])*0.01+pad,(e[3]-e[1])*0.01+pad);
    Ok(Some([e[0]-px,e[1]-py,e[2]+px,e[3]+py]))
}
fn pack(srid:u32,wkb:&[u8])->Vec<u8>{
    let mut v=Vec::with_capacity(8+wkb.len());
    v.extend(b"GP"); v.extend([0,1]); v.extend(srid.to_le_bytes()); v.extend(wkb); v
}
fn unpack(srid:u32,blob:&[u8])->Result<&[u8],Error>{
    // This adapter writes only standard little-endian XY header without envelope.
    if blob.len()<9 || &blob[..4]!=b"GP\x00\x01" || blob[4..8]!=srid.to_le_bytes(){return Err(Error::Invalid);}
    Ok(&blob[8..])
}
/// R-tree extent of a stored blob. `apply_in` validated it fully (CRS area included) before
/// writing; a 4326 blob keeps its full check here as before.
fn index_bbox(blob:&[u8])->Result<BBox,Error>{
    if blob.len()<9 || &blob[..4]!=b"GP\x00\x01" {return Err(Error::Invalid);}
    if blob[4..8]==4326_u32.to_le_bytes() {return parse_geometry(4326,&blob[8..]).map(|r|r.1);}
    wkb_bbox(&blob[8..])
}
fn install_functions(db:&Connection)->Result<(),Error>{
    let flags=FunctionFlags::SQLITE_UTF8|FunctionFlags::SQLITE_DETERMINISTIC;
    for (name, axis) in [("ST_MinX",0),("ST_MaxX",1),("ST_MinY",2),("ST_MaxY",3)] {
        db.create_scalar_function(name,1,flags,move|ctx|{
            let bytes=ctx.get::<Vec<u8>>(0)?;
            let b=index_bbox(&bytes).map_err(|e|rusqlite::Error::UserFunctionError(Box::new(e)))?;
            Ok(match axis {0=>b.min_x,1=>b.max_x,2=>b.min_y,_=>b.max_y})
        })?;
    }
    Ok(())
}
/// Adds the EPSG definition of `srid` to `gpkg_spatial_ref_sys` (4326 is already in the core rows).
fn register_srs(db:&Connection,srid:u32)->Result<(),Error>{
    if srid==4326 {return Ok(());}
    let (name,wkt)=ovg_mobile_engine::crs::definition(srid).ok_or(Error::Unsupported)?;
    db.execute("INSERT INTO gpkg_spatial_ref_sys VALUES(?1,?2,'EPSG',?2,?3,?1)",params![name,srid,wkt])?;
    Ok(())
}
/// Registers `srid` for the feature table of a freshly created store and marks it schema 4,
/// which builds before SPEC 101 refuse (FR-012).
fn set_crs(tx:&rusqlite::Transaction<'_>,srid:u32)->Result<(),Error>{
    register_srs(tx,srid)?;
    tx.execute("UPDATE gpkg_contents SET srs_id=?1 WHERE table_name='features'",[srid])?;
    tx.execute("UPDATE gpkg_geometry_columns SET srs_id=?1 WHERE table_name='features'",[srid])?;
    tx.execute("UPDATE ovg_local_metadata SET schema_version=4 WHERE singleton=1",[])?;
    Ok(())
}
impl LocalStore {
    /// Creates a new app-owned workspace or opens one with this exact schema.
    /// Call only with a path resolved inside the app's private local workspace directory.
    pub fn open(path:&Path,quota:u64)->Result<Self,Error>{Self::open_with(path,quota,None)}
    /// Creates a new, empty store in `srid`, one of the Desktop layer CRSs (SPEC 101 FR-001).
    /// Refuses an existing database. Same path rules as `open`.
    pub fn create(path:&Path,quota:u64,srid:u32)->Result<Self,Error>{
        if !ovg_mobile_engine::crs::is_layer_crs(srid){return Err(Error::Unsupported);}
        Self::open_with(path,quota,Some(srid))
    }
    /// Storage CRS of every geometry in this store.
    pub fn srid(&self)->u32{self.srid}
    fn open_with(path:&Path,quota:u64,create:Option<u32>)->Result<Self,Error>{
        if !(MIN_QUOTA..=MAX_QUOTA).contains(&quota){return Err(Error::Limit);}
        if let Ok(meta)=fs::symlink_metadata(path){if !meta.file_type().is_file(){return Err(Error::Invalid);}}
        let mut db=Connection::open(path)?;
        db.busy_timeout(Duration::from_secs(3))?;
        db.pragma_update(None,"foreign_keys","ON")?;
        install_functions(&db)?;
        let app:i32=db.pragma_query_value(None,"application_id",|r|r.get(0))?;
        let version:i32=db.pragma_query_value(None,"user_version",|r|r.get(0))?;
        let tables:i64=db.query_row("SELECT count(*) FROM sqlite_master WHERE type='table'",[],|r|r.get(0))?;
        if app==0 && version==0 && tables==0 {
            let tx=db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            tx.execute_batch(SCHEMA)?;
            if let Some(srid)=create.filter(|s|*s!=4326){
                // One transaction: a non-4326 store is never visible below schema 4.
                tx.execute_batch(include_str!("migration_002.sql"))?;
                tx.execute_batch(include_str!("migration_003.sql"))?;
                set_crs(&tx,srid)?;
            }
            tx.pragma_update(None,"application_id",APP_ID)?;
            tx.pragma_update(None,"user_version",VERSION)?;
            tx.commit()?;
        } else if create.is_some() {
            return Err(Error::Invalid);
        } else if app!=APP_ID || version!=VERSION || !matches!(db.query_row("SELECT schema_version FROM ovg_local_metadata WHERE singleton=1",[],|r|r.get::<_,i32>(0)).ok(),Some(1|2|3|4)) {
            return Err(Error::Unsupported);
        }
        let integrity:String=db.pragma_query_value(None,"quick_check",|r|r.get(0))?;
        if integrity!="ok"{return Err(Error::Invalid);}
        let tx=db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let schema:i32=tx.query_row("SELECT schema_version FROM ovg_local_metadata WHERE singleton=1",[],|r|r.get(0))?;
        if schema==1{
            tx.execute_batch(include_str!("migration_002.sql"))?;
        }
        if schema<=2{tx.execute_batch(include_str!("migration_003.sql"))?;}
        // The GeoPackage tables are the CRS authority; schema 4 marks exactly the non-4326 stores.
        let srid:u32=tx.query_row("SELECT g.srs_id FROM gpkg_geometry_columns g JOIN gpkg_contents c ON c.table_name=g.table_name AND c.srs_id=g.srs_id JOIN gpkg_spatial_ref_sys s ON s.srs_id=g.srs_id AND upper(s.organization)='EPSG' AND s.organization_coordsys_id=g.srs_id WHERE g.table_name='features' AND g.column_name='geom'",[],|r|r.get(0)).optional()?.ok_or(Error::Invalid)?;
        if !(srid==4326||ovg_mobile_engine::crs::is_layer_crs(srid))||(schema==4)!=(srid!=4326){return Err(Error::Unsupported);}
        tx.commit()?;
        db.pragma_update(None,"journal_mode","WAL")?;
        db.pragma_update(None,"synchronous","FULL")?;
        db.pragma_update(None,"wal_autocheckpoint",128)?;
        db.pragma_update(None,"journal_size_limit",2*1024*1024)?;
        let page_size:u64=db.pragma_query_value(None,"page_size",|r|r.get(0))?;
        let actual:u64=db.pragma_query_value(None,"page_count",|r|r.get(0))?;
        if actual>quota/page_size{return Err(Error::Limit);}
        db.pragma_update(None,"max_page_count",quota/page_size)?;
        Ok(Self{db:Mutex::new(db),srid})
    }
    fn lock(&self)->Result<std::sync::MutexGuard<'_,Connection>,Error>{self.db.lock().map_err(|_|Error::Unavailable)}
    /// Single ACID transaction for feature, spatial index, revision and local journal.
    /// Local journal never grants server permissions and is never automatically uploaded.
    pub fn apply(&self,m:&Mutation)->Result<Receipt,Error>{
        let mut db=self.lock()?;
        let tx=db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let result=self.apply_in(&tx,m)?;
        if !result.replayed{tx.execute("DELETE FROM ovg_edit_history",[])?;}
        tx.commit()?;
        Ok(result)
    }
    /// Bounded import transaction. No partial feature/journal mutation on failure.
    pub fn apply_batch(&self, mutations:&[Mutation])->Result<Vec<Receipt>,Error>{
        if mutations.is_empty() || mutations.len()>4096 {return Err(Error::Limit);}
        let mut bytes=0usize;
        for m in mutations {
            bytes=bytes.checked_add(m.wkb.as_ref().map_or(0,Vec::len)).and_then(|n|n.checked_add(m.attributes.to_string().len())).ok_or(Error::Limit)?;
            if bytes>16*1024*1024{return Err(Error::Limit);}
        }
        let mut db=self.lock()?;
        let tx=db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut out=Vec::with_capacity(mutations.len());
        for m in mutations {out.push(self.apply_in(&tx,m)?);}
        if out.iter().any(|r|!r.replayed){tx.execute("DELETE FROM ovg_edit_history",[])?;}
        tx.commit()?;
        Ok(out)
    }
    /// `m.wkb` is in the store CRS.
    fn apply_in(&self,tx:&rusqlite::Transaction<'_>,m:&Mutation)->Result<Receipt,Error>{
        if m.feature_id.is_nil()||m.operation_id.is_nil()||m.expected_revision>=i64::MAX as u64||!m.attributes.is_object(){return Err(Error::Invalid);}
        if m.wkb.is_some(){Self::validate_attributes_in(tx,&m.attributes)?;}
        let attrs=serde_json::to_string(&m.attributes).map_err(|_|Error::Invalid)?;
        if attrs.len()>MAX_ATTRIBUTES{return Err(Error::Limit);}
        let geometry=match &m.wkb{Some(w)=>Some(pack(self.srid,&parse_geometry(self.srid,w)?.0)),None=>None};
        let payload=serde_json::to_vec(m).map_err(|_|Error::Invalid)?;
        let digest=Sha256::digest(&payload).to_vec();
        // Cached statements: this runs once per row of a batch of up to 4096.
        let previous:Option<(Vec<u8>,u64)>=tx.prepare_cached("SELECT payload_hash,revision FROM ovg_journal WHERE operation_id=?1")?.query_row([m.operation_id.to_string()],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
        if let Some((old,revision))=previous{
            if old!=digest{return Err(Error::Reused);}
            return Ok(Receipt{revision,replayed:true});
        }
        let id=m.feature_id.to_string();
        let prior:Option<(u64,bool)>=tx.prepare_cached("SELECT revision,deleted FROM ovg_feature_revision WHERE stable_id=?1")?.query_row([&id],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
        let current=prior.map_or(0,|x|x.0);
        if current!=m.expected_revision || (geometry.is_none() && prior.is_none_or(|x|x.1)){return Err(Error::Conflict);}
        let rev=current+1;
        if let Some(geometry)=geometry{
            tx.prepare_cached("INSERT INTO features(stable_id,revision,geom,attributes) VALUES(?1,?2,?3,?4) ON CONFLICT(stable_id) DO UPDATE SET revision=excluded.revision,geom=excluded.geom,attributes=excluded.attributes")?.execute(params![id,rev,geometry,attrs])?;
        }else{tx.prepare_cached("DELETE FROM features WHERE stable_id=?1")?.execute([&id])?;}
        tx.prepare_cached("INSERT INTO ovg_feature_revision(stable_id,revision,deleted) VALUES(?1,?2,?3) ON CONFLICT(stable_id) DO UPDATE SET revision=excluded.revision,deleted=excluded.deleted")?.execute(params![id,rev,m.wkb.is_none()])?;
        tx.prepare_cached("INSERT INTO ovg_journal(operation_id,stable_id,payload_hash,revision,payload) VALUES(?1,?2,?3,?4,?5)")?.execute(params![m.operation_id.to_string(),id,digest,rev,payload])?;
        tx.prepare_cached("UPDATE gpkg_contents SET last_change=strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE table_name='features'")?.execute([])?;
        Ok(Receipt{revision:rev,replayed:false})
    }
    /// WGS 84 bbox in, WGS 84 geometries out, whatever the store CRS.
    pub fn query(&self,bbox:[f64;4],after_fid:i64,limit:u32)->Result<Vec<(i64,Feature)>,Error>{
        let db=self.lock()?;
        self.query_in(&db,bbox,after_fid,limit)
    }
    fn query_in(&self,db:&Connection,bbox:[f64;4],after_fid:i64,limit:u32)->Result<Vec<(i64,Feature)>,Error>{
        let [minx,miny,maxx,maxy]=bbox;
        if !bbox.iter().all(|n|n.is_finite())||minx>maxx||miny>maxy||after_fid<0||limit==0||limit>4096{return Err(Error::Invalid);}
        let Some([nminx,nminy,nmaxx,nmaxy])=native_envelope(self.srid,bbox)? else{return Ok(Vec::new())};
        let mut stmt=db.prepare("SELECT f.fid,f.stable_id,f.revision,f.geom,f.attributes FROM rtree_features_geom r JOIN features f ON f.fid=r.id WHERE r.maxx>=?1 AND r.minx<=?2 AND r.maxy>=?3 AND r.miny<=?4 AND f.fid>?5 AND ST_MaxX(f.geom)>=?1 AND ST_MinX(f.geom)<=?2 AND ST_MaxY(f.geom)>=?3 AND ST_MinY(f.geom)<=?4 ORDER BY f.fid LIMIT ?6")?;
        let mut out=Vec::new();let mut bytes=0usize;let mut cursor=after_fid;
        // The index box is wider than the request (RTree float rounding; the native envelope of
        // another CRS). Read on in fid order, in SQL chunks of at least 512 rows, until `limit`
        // rows pass the exact WGS 84 test: a one-row probe never misses a later feature, and a
        // page is short only at the end or at the 4 MiB bound, which counts passing rows only.
        let chunk=limit.max(512);
        loop{
            let mut rows=stmt.query(params![nminx,nmaxx,nminy,nmaxy,cursor,chunk])?;let mut seen=0u32;
            while let Some(row)=rows.next()?{
                seen+=1;cursor=row.get(0)?;
                let blob:Vec<u8>=row.get(3)?;
                let (wkb,b)=if self.srid==4326{let wkb=unpack(4326,&blob)?.to_vec();let b=parse_geometry(4326,&wkb)?.1;(wkb,b)}
                    else{
                        // One parse per row: the WGS 84 image's checks and bbox come from the same geometry.
                        let limits=ValidationLimits::default();
                        let native=parse_xy_wkb(unpack(self.srid,&blob)?,&limits).map_err(|_|Error::Invalid)?.geometry;
                        let image=ovg_mobile_engine::crs::transform_geometry(&native,self.srid,4326).map_err(|_|Error::Invalid)?;
                        let b=validate_geometry(&image,&limits).map_err(|_|Error::Invalid)?.bbox;
                        (encode_wkb(&image,None).map_err(|_|Error::Invalid)?,b)
                    };
                if b.max_x<minx||b.min_x>maxx||b.max_y<miny||b.min_y>maxy{continue;}
                let attr:String=row.get(4)?;
                if bytes+blob.len()+attr.len()>4*1024*1024 {if out.is_empty(){return Err(Error::Limit);}return Ok(out);}
                bytes+=blob.len()+attr.len();
                out.push((cursor,Feature{feature_id:Uuid::parse_str(&row.get::<_,String>(1)?).map_err(|_|Error::Invalid)?,revision:row.get(2)?,wkb,attributes:serde_json::from_str(&attr).map_err(|_|Error::Invalid)?}));
                if out.len()==limit as usize{return Ok(out);}
            }
            if seen<chunk{return Ok(out);}
        }
    }
    /// Whole-layer page in fid order, geometry in the store CRS, for streaming copies
    /// such as Reproject (SPEC 101 FR-009).
    pub fn page_native(&self,after_fid:i64,limit:u32)->Result<Vec<(i64,Feature)>,Error>{
        if after_fid<0||limit==0||limit>4096{return Err(Error::Invalid);}
        let db=self.lock()?;
        let mut stmt=db.prepare("SELECT fid,stable_id,revision,geom,attributes FROM features WHERE fid>?1 ORDER BY fid LIMIT ?2")?;
        let mut rows=stmt.query(params![after_fid,limit])?;
        let mut out=Vec::new();let mut bytes=0usize;
        while let Some(row)=rows.next()?{
            let blob:Vec<u8>=row.get(3)?;let attr:String=row.get(4)?;
            if bytes+blob.len()+attr.len()>4*1024*1024 {if out.is_empty(){return Err(Error::Limit);}break;}
            bytes+=blob.len()+attr.len();
            out.push((row.get(0)?,Feature{feature_id:Uuid::parse_str(&row.get::<_,String>(1)?).map_err(|_|Error::Invalid)?,revision:row.get(2)?,wkb:unpack(self.srid,&blob)?.to_vec(),attributes:serde_json::from_str(&attr).map_err(|_|Error::Invalid)?}));
        }
        Ok(out)
    }
    pub fn feature_count(&self)->Result<u64,Error>{
        Ok(self.lock()?.query_row("SELECT count(*) FROM features",[],|r|r.get(0))?)
    }
    /// Grows with every feature write (the journal is append-only), so equal values
    /// before and after a multi-page read prove the pages come from one state.
    pub fn change_marker(&self)->Result<i64,Error>{
        Ok(self.lock()?.query_row("SELECT coalesce(max(rowid),0) FROM ovg_journal",[],|r|r.get(0))?)
    }
    /// Consistent revision-pinned input from the standalone workspace only. Geometry is in the store CRS.
    pub fn processing_inputs(&self,ids:&[Uuid],overlay:&[Uuid])->Result<(Vec<ovg_mobile_engine::processing::Input>,Vec<ovg_mobile_engine::processing::Input>),Error>{
        if ids.is_empty()||ids.len()>128||overlay.len()>128{return Err(Error::Limit);}
        let mut db=self.lock()?;let tx=db.transaction()?;
        let read=|ids:&[Uuid]|->Result<Vec<ovg_mobile_engine::processing::Input>,Error>{
            let mut out=Vec::new();let mut seen=std::collections::HashSet::new();let mut bytes=0;
            for id in ids{
                if id.is_nil()||!seen.insert(id){return Err(Error::Invalid);}
                let (revision,blob,attrs):(u64,Vec<u8>,String)=tx.query_row("SELECT revision,geom,attributes FROM features WHERE stable_id=?1",[id.to_string()],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?.ok_or(Error::Conflict)?;
                bytes+=blob.len()+attrs.len();if bytes>4*1024*1024{return Err(Error::Limit);}
                out.push(ovg_mobile_engine::processing::Input{id:format!("{id}@{revision}"),wkb:unpack(self.srid,&blob)?.to_vec(),attributes:serde_json::from_str(&attrs).map_err(|_|Error::Invalid)?});
            }Ok(out)
        };
        let a=read(ids)?;let b=read(overlay)?;tx.commit()?;Ok((a,b))
    }
    pub fn search_features(&self,query:&str,after:i64,limit:u32)->Result<String,Error>{
        if query.trim().is_empty()||query.len()>256||after<0||limit==0||limit>100{return Err(Error::Invalid);}
        let db=self.lock()?;let mut stmt=db.prepare("SELECT fid,stable_id,revision,geom,attributes FROM features WHERE fid>?1 AND (instr(lower(stable_id),lower(?2))>0 OR instr(lower(attributes),lower(?2))>0) ORDER BY fid LIMIT ?3")?;
        let mut rows=stmt.query(params![after,query,limit])?;let mut out=Vec::new();let mut bytes=0usize;
        while let Some(r)=rows.next()?{
            let blob:Vec<u8>=r.get(3)?;let attributes:String=r.get(4)?;
            // The bbox is for the map, so WGS 84.
            let b=if self.srid==4326{parse_geometry(4326,unpack(4326,&blob)?)?.1}else{wkb_bbox(&to_wgs84(self.srid,unpack(self.srid,&blob)?)?)?};
            bytes+=attributes.len()+128;if bytes>1024*1024{if out.is_empty(){return Err(Error::Limit);}break;}
            out.push(serde_json::json!({"fid":r.get::<_,i64>(0)?,"id":r.get::<_,String>(1)?,"revision":r.get::<_,u64>(2)?,"bbox":[b.min_x,b.min_y,b.max_x,b.max_y],"attributes":serde_json::from_str::<serde_json::Value>(&attributes).map_err(|_|Error::Invalid)?}));
        }
        Ok(serde_json::Value::Array(out).to_string())
    }
    pub fn checkpoint(&self)->Result<(),Error>{
        let db=self.lock()?;
        let busy:i32=db.query_row("PRAGMA wal_checkpoint(TRUNCATE)",[],|r|r.get(0))?;
        if busy!=0{return Err(Error::Unavailable);} Ok(())
    }
    /// Durable snapshot. Never replaces an existing destination. Caller owns destination policy.
    pub fn export_snapshot(&self,destination:&Path)->Result<(),Error>{
        Self::publish_gpkg(destination, |temp| {
            let db=self.lock()?;
            let mut copy=Connection::open(temp)?;
            {let backup=rusqlite::backup::Backup::new(&db,&mut copy)?;
             backup.run_to_completion(128,Duration::from_millis(5),None)?;}
            copy.pragma_update(None,"journal_mode","DELETE")?;
            Ok(())
        })
    }
    fn publish_gpkg(destination:&Path, write:impl FnOnce(&Path)->Result<(),Error>)->Result<(),Error>{
        let parent=destination.parent().ok_or(Error::Invalid)?;
        let temp=parent.join(format!(".ovg-export-{}.tmp",Uuid::new_v4()));
        fs::OpenOptions::new().create_new(true).write(true).open(&temp)?;
        let result=(||->Result<(),Error>{
            write(&temp)?;
            fs::OpenOptions::new().write(true).open(&temp)?.sync_all()?;
            fs::hard_link(&temp,destination)?; // same directory, atomic no-clobber publication
            // Directory fsync is supported on Unix; Windows FlushFileBuffers
            // requires a writable file handle and does not flush directories.
            #[cfg(unix)]
            fs::File::open(parent)?.sync_all()?;
            Ok(())
        })();
        let _=fs::remove_file(&temp);
        result
    }
}
