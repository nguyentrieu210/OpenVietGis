//! Mobile host bridge. The private directory is supplied only by the trusted app,
//! never by a downloaded plugin. No managed data or credentials are accepted.
use ovg_local_storage::{LocalStore, Mutation};
use ovg_mobile_engine::{Engine, Session, Workspace, Job};
use std::{fs, path::{Path, PathBuf}, sync::Mutex};
use uuid::Uuid;

const QUOTA: u64 = 512 * 1024 * 1024;
const MAX_LOCAL_WORKSPACES: usize = 128;
#[flutter_rust_bridge::frb(init)]
pub fn init_app() { flutter_rust_bridge::setup_default_user_utils(); }

/// Read-only field measurement. Use the shared ellipsoidal kernel, not a UI approximation.
pub fn measure_survey_wgs84(kind:String,mut xy:Vec<f64>)->Result<String,String>{
    use ovg_mobile_engine::{edit,measure};
    let value=match kind.as_str(){
        "line"=>{
            let segments=measure::segments(4326,&xy).map_err(|e|e.to_string())?;
            let distance:f64=segments.iter().map(|s|s.metres).sum();
            serde_json::json!({"distance_m":distance,"segments":segments})
        },
        "polygon"=>{
            edit::draft("polygon",&xy).map_err(|e|e.to_string())?;
            if xy[..2]!=xy[xy.len()-2..]{let first=[xy[0],xy[1]];xy.extend(first);}
            serde_json::to_value(measure::ring(4326,&xy).map_err(|e|e.to_string())?).map_err(|_|"MEASURE_SERIALIZE".to_owned())?
        },
        _=>return Err("INVALID_MEASURE_KIND".into())
    };
    Ok(value.to_string())
}
/// Decode a manually supplied GGA sentence; caller-provided time is not a receiver date.
pub fn inspect_survey_gga(line:String,utc_ms:String)->Result<String,String>{
    let utc=utc_ms.parse::<i64>().map_err(|_|"INVALID_UTC".to_owned())?;
    let fix=ovg_mobile_engine::survey::parse_gga(&line,utc).map_err(|e|e.to_string())?;
    serde_json::to_string(&fix).map_err(|_|"FIX_SERIALIZE".to_owned())
}
pub fn read_live_survey_gga(line:String,received_ms:String)->Result<String,String>{
    let utc=received_ms.parse::<i64>().map_err(|_|"INVALID_UTC".to_owned())?;
    let fix=ovg_mobile_engine::survey::parse_live_gga(&line,utc).map_err(|e|e.to_string())?;
    serde_json::to_string(&fix).map_err(|_|"FIX_SERIALIZE".to_owned())
}
pub fn survey_vn2000_catalog()->String{
    ovg_mobile_engine::crs::native_vn2000_catalog().to_string()
}
pub fn project_survey_vn2000(source_epsg:u32,target_epsg:u32,x:f64,y:f64)->Result<Vec<f64>,String>{
    ovg_mobile_engine::crs::vn2000_native(source_epsg,target_epsg,x,y).map(|p|p.to_vec()).map_err(|e|e.to_string())
}
pub fn survey_crs_profile(epsg:u32)->Result<String,String>{
    ovg_mobile_engine::crs::profile(epsg).map(|v|v.to_string()).map_err(|e|e.to_string())
}

/// Read-only private raster PMTiles lease. Only uncompressed PNG/JPEG supported.
pub struct NativeRasterArchive {
    archive: Mutex<Option<ovg_mobile_engine::pmtiles::Archive>>,
}
pub fn open_raster_archive(root_path:String,archive_id:String)->Result<NativeRasterArchive,String>{
    let path=root(&root_path)?.join(format!("{}.pmtiles",id(&archive_id)?));
    let archive=ovg_mobile_engine::pmtiles::Archive::open(&path).map_err(|e|e.to_string())?;
    if archive.tile_compression!=1||!matches!(archive.tile_type,2|3)||archive.max_zoom>22{return Err("UNSUPPORTED_RASTER_PROFILE".into());}
    Ok(NativeRasterArchive{archive:Mutex::new(Some(archive))})
}
impl NativeRasterArchive{
    pub fn metadata(&self)->Result<String,String>{
        let guard=self.archive.lock().map_err(|_|"ARCHIVE_LOCK".to_owned())?;
        let a=guard.as_ref().ok_or_else(||"ARCHIVE_CLOSED".to_owned())?;
        Ok(serde_json::json!({"format":if a.tile_type==2{"png"}else{"jpeg"},"attribution":a.attribution,"min_zoom":a.min_zoom,"max_zoom":a.max_zoom}).to_string())
    }
    pub fn raster_tile(&self,z:u8,x:u32,y:u32)->Result<Vec<u8>,String>{
        let mut guard=self.archive.lock().map_err(|_|"ARCHIVE_LOCK".to_owned())?;
        let a=guard.as_mut().ok_or_else(||"ARCHIVE_CLOSED".to_owned())?;
        let Some(bytes)=a.tile(z,x,y).map_err(|e|e.to_string())? else{return Ok(vec![])};
        // Reject mismatched payload types before handing bytes to the renderer.
        let valid=if a.tile_type==2{bytes.starts_with(b"\x89PNG\r\n\x1a\n")}else{bytes.starts_with(&[0xff,0xd8,0xff])};
        if !valid{return Err("INVALID_RASTER_TILE".into())}
        Ok(bytes)
    }
    pub fn close(&self)->Result<(),String>{
        self.archive.lock().map_err(|_|"ARCHIVE_LOCK".to_owned())?.take();
        Ok(())
    }
}

fn root(path: &str)->Result<PathBuf,String>{
    let p=Path::new(path);
    if !p.is_absolute() {return Err("INVALID_PRIVATE_ROOT".into());}
    fs::create_dir_all(p).map_err(|_|"PRIVATE_ROOT_UNAVAILABLE".to_owned())?;
    if !fs::symlink_metadata(p).map_err(|_|"PRIVATE_ROOT_UNAVAILABLE".to_owned())?.is_dir(){return Err("INVALID_PRIVATE_ROOT".into());}
    p.canonicalize().map_err(|_|"PRIVATE_ROOT_UNAVAILABLE".into())
}
fn id(value:&str)->Result<Uuid,String>{Uuid::parse_str(value).ok().filter(|id|!id.is_nil()&&id.to_string()==value).ok_or_else(||"INVALID_WORKSPACE_ID".into())}
pub fn list_local_workspaces(root_path:String)->Result<Vec<String>,String>{
    let mut ids=Vec::new();
    for entry in fs::read_dir(root(&root_path)?).map_err(|_|"PRIVATE_ROOT_UNAVAILABLE".to_owned())? {
        let entry=entry.map_err(|_|"PRIVATE_ROOT_UNAVAILABLE".to_owned())?;
        let name=entry.file_name().to_string_lossy().into_owned();
        if id(&name).is_ok() && entry.file_type().map_err(|_|"PRIVATE_ROOT_UNAVAILABLE".to_owned())?.is_dir()
            && fs::symlink_metadata(entry.path().join("workspace.gpkg")).is_ok_and(|m|m.file_type().is_file()){
            if ids.len()>=MAX_LOCAL_WORKSPACES{return Err("WORKSPACE_LIMIT".into());}
            ids.push(name);
        }
    }
    ids.sort();Ok(ids)
}
pub fn create_local_workspace(root_path:String)->Result<String,String>{
    if list_local_workspaces(root_path.clone())?.len()>=MAX_LOCAL_WORKSPACES{return Err("WORKSPACE_LIMIT".into());}
    let workspace_id=Uuid::new_v4().to_string();
    let dir=root(&root_path)?.join(&workspace_id);
    fs::create_dir(&dir).map_err(|_|"CREATE_WORKSPACE_FAILED".to_owned())?;
    match LocalStore::open(&dir.join("workspace.gpkg"),QUOTA){
        Ok(store)=>{drop(store);Ok(workspace_id)}
        Err(e)=>{let _=fs::remove_dir_all(&dir);Err(e.to_string())}
    }
}
/// Publish a completed standalone WGS84 result to a new private workspace.
/// Projected results remain explicit CRS-tagged WKB export, not mislabeled GPKG.
pub fn publish_processing_result(root_path:String,result_json:String)->Result<String,String>{
    if result_json.len()>20*1024*1024{return Err("RESOURCE_LIMIT".into());}
    let r:ovg_mobile_engine::processing::ResultSet=serde_json::from_str(&result_json).map_err(|_|"INVALID_RESULT".to_owned())?;
    if r.epsg!=4326||r.rows.len()>4096||r.adapter!="geo-0.31-mobile-bounded-v1"{return Err("UNSUPPORTED_OUTPUT_CRS_OR_PROFILE".into());}
    if list_local_workspaces(root_path.clone())?.len()>=MAX_LOCAL_WORKSPACES{return Err("WORKSPACE_LIMIT".into());}
    let root=root(&root_path)?;let id=Uuid::new_v4().to_string();let stage=root.join(format!(".processing-{id}"));let dst=root.join(&id);
    fs::create_dir(&stage).map_err(|_|"CREATE_WORKSPACE_FAILED".to_owned())?;
    let result=(||->Result<(),String>{
        let store=LocalStore::open(&stage.join("workspace.gpkg"),QUOTA).map_err(|e|e.to_string())?;
        let mut mutations=Vec::new();
        for row in r.rows{
            ovg_mobile_engine::edit::validate(&row.wkb).map_err(|e|e.to_string())?;
            mutations.push(Mutation{operation_id:Uuid::new_v4(),feature_id:Uuid::new_v4(),expected_revision:0,wkb:Some(row.wkb),attributes:serde_json::json!({"attributes":row.attributes,"provenance":{"algorithm":r.algorithm,"parameters":r.parameters,"source_ids":row.source_ids,"overlay_ids":row.overlay_ids,"adapter":r.adapter}})});
        }
        if !mutations.is_empty(){store.apply_batch(&mutations).map_err(|e|e.to_string())?;}
        store.checkpoint().map_err(|e|e.to_string())?;drop(store);
        fs::File::open(stage.join("workspace.gpkg")).and_then(|f|f.sync_all()).map_err(|_|"SYNC_FAILED".to_owned())?;
        fs::File::open(&stage).and_then(|f|f.sync_all()).map_err(|_|"SYNC_FAILED".to_owned())?;
        if dst.exists(){return Err("WORKSPACE_EXISTS".into());}
        fs::rename(&stage,&dst).map_err(|_|"PUBLISH_FAILED".to_owned())?;
        fs::File::open(&root).and_then(|f|f.sync_all()).map_err(|_|"PUBLISH_OUTCOME_UNKNOWN".to_owned())?;
        Ok(())
    })();
    if result.is_err(){let _=fs::remove_dir_all(&stage);}result?;Ok(id)
}
struct State { engine:Engine, session:Session, workspace:Workspace, store:LocalStore }
impl Drop for State {fn drop(&mut self){let _=self.engine.close_session(self.session);}}
#[flutter_rust_bridge::frb(opaque)]
pub struct NativeWorkspace { state:Mutex<Option<State>> }
pub fn open_local_workspace(root_path:String,workspace_id:String)->Result<NativeWorkspace,String>{
    id(&workspace_id)?;
    let dir=root(&root_path)?.join(&workspace_id);
    if !fs::symlink_metadata(&dir).is_ok_and(|m|m.is_dir()) || !fs::symlink_metadata(dir.join("workspace.gpkg")).is_ok_and(|m|m.file_type().is_file()){return Err("WORKSPACE_NOT_FOUND".into());}
    let store=LocalStore::open(&dir.join("workspace.gpkg"),QUOTA).map_err(|e|e.to_string())?;
    // SPEC 101 FR-013: Mobile stores are WGS 84; a Desktop layer file in another CRS is refused.
    if store.srid()!=4326{return Err(ovg_local_storage::Error::Unsupported.to_string());}
    let engine=Engine::default();
    let session=engine.open_session().map_err(|e|e.to_string())?;
    let workspace=engine.open_workspace(session).map_err(|e|e.to_string())?;
    Ok(NativeWorkspace{state:Mutex::new(Some(State{engine,session,workspace,store}))})
}
impl NativeWorkspace {
    fn with_state<T>(&self,f:impl FnOnce(&State)->Result<T,String>)->Result<T,String>{
        let mut state=self.state.lock().map_err(|_|"SESSION_FAILED".to_owned())?;
        let s=state.as_ref().ok_or_else(||"STALE_HANDLE".to_owned())?;
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(||f(s))){
            Ok(v)=>v,Err(_)=>{state.take();Err("SESSION_FAILED".into())}
        }
    }
    pub fn close(&self)->Result<(),String>{
        self.state.lock().map_err(|_|"SESSION_FAILED".to_owned())?.take();Ok(())
    }
    pub fn migrate_unified_copy(&self,unified_root:String,layer_id:String,name:String)->Result<String,String>{
        self.with_state(|s|ovg_project_store::mobile::migrate_local_store(Path::new(&unified_root),&s.store,id(&layer_id)?,&name).map_err(unified_error))
    }
    pub fn apply_local(&self,operation_id:String,feature_id:String,expected_revision:u64,wkb:Option<Vec<u8>>,attributes_json:String)->Result<u64,String>{
        if attributes_json.len()>256*1024 || wkb.as_ref().is_some_and(|b|b.len()>4*1024*1024){return Err("RESOURCE_LIMIT".into());}
        let m=Mutation{operation_id:id(&operation_id)?,feature_id:id(&feature_id)?,expected_revision,wkb,attributes:serde_json::from_str(&attributes_json).map_err(|_|"INVALID_ATTRIBUTES".to_owned())?};
        self.with_state(|s|s.store.apply(&m).map(|r|r.revision).map_err(|e|e.to_string()))
    }
    pub fn preview_edit(&self,kind:String,xy:Vec<f64>)->Result<Vec<u8>,String>{
        self.with_state(|_|ovg_mobile_engine::edit::draft(&kind,&xy).map_err(|e|e.to_string()))
    }
    pub fn commit_drawing(&self,kind:String,xy:Vec<f64>,attributes_json:String)->Result<String,String>{
        if attributes_json.len()>256*1024{return Err("RESOURCE_LIMIT".into());}
        self.with_state(|s|{
            let wkb=ovg_mobile_engine::edit::draft(&kind,&xy).map_err(|e|e.to_string())?;
            let feature_id=Uuid::new_v4();
            let e=ovg_local_storage::editing::Edit{feature_id,expected_revision:0,wkb:Some(wkb),attributes:serde_json::from_str(&attributes_json).map_err(|_|"INVALID_ATTRIBUTES".to_owned())?};
            s.store.commit_edit(Uuid::new_v4(),&[e]).map_err(|e|e.to_string())?;
            Ok(feature_id.to_string())
        })
    }
    /// Replace a simple XY geometry with an optimistic revision, preserving attributes.
    pub fn replace_drawing(&self,feature_id:String,expected_revision:String,kind:String,xy:Vec<f64>)->Result<(),String>{
        self.with_state(|s|{
            let feature_id=id(&feature_id)?;
            let rev:u64=expected_revision.parse().map_err(|_|"INVALID_REVISION".to_owned())?;
            let detail:serde_json::Value=serde_json::from_str(&s.store.feature_json(feature_id).map_err(|e|e.to_string())?).map_err(|_|"INVALID_FEATURE".to_owned())?;
            let original_type=detail["geometry"]["type"].as_str().ok_or_else(||"INVALID_FEATURE".to_owned())?;
            let expected_type=match kind.as_str(){"point"=>"Point","line"=>"LineString","polygon"=>"Polygon",_=>return Err("INVALID_KIND".into())};
            if original_type!=expected_type{return Err("GEOMETRY_TYPE_MISMATCH".into())}
            if kind=="polygon"&&detail["geometry"]["coordinates"].as_array().is_none_or(|rings|rings.len()!=1){return Err("MULTIRING_REQUIRES_UNIFIED_EDITOR".into())}
            let wkb=ovg_mobile_engine::edit::draft(&kind,&xy).map_err(|e|e.to_string())?;
            let e=ovg_local_storage::editing::Edit{feature_id,expected_revision:rev,wkb:Some(wkb),attributes:detail["attributes"].clone()};
            s.store.commit_edit(Uuid::new_v4(),&[e]).map_err(|e|e.to_string())
        })
    }
    pub fn replace_local_geometry(&self,feature_id:String,expected_revision:String,geometry_json:String)->Result<(),String>{
        if geometry_json.len()>512*1024{return Err("RESOURCE_LIMIT".into())}
        let geometry=serde_json::from_str(&geometry_json).map_err(|_|"INVALID_GEOMETRY".to_owned())?;
        self.with_state(|s|s.store.replace_geometry_json(id(&feature_id)?,expected_revision.parse().map_err(|_|"INVALID_REVISION".to_owned())?,&geometry).map_err(|e|e.to_string()))
    }
    pub fn delete_local_feature(&self,feature_id:String,expected_revision:String)->Result<(),String>{
        self.with_state(|s|{
            let feature_id=id(&feature_id)?;
            let rev:u64=expected_revision.parse().map_err(|_|"INVALID_REVISION".to_owned())?;
            if rev==0{return Err("INVALID_REVISION".into())}
            let detail:serde_json::Value=serde_json::from_str(&s.store.feature_json(feature_id).map_err(|e|e.to_string())?).map_err(|_|"INVALID_FEATURE".to_owned())?;
            let e=ovg_local_storage::editing::Edit{feature_id,expected_revision:rev,wkb:None,attributes:detail["attributes"].clone()};
            s.store.commit_edit(Uuid::new_v4(),&[e]).map_err(|e|e.to_string())
        })
    }
    pub fn undo_redo(&self,redo:bool)->Result<bool,String>{
        self.with_state(|s|s.store.history_step(redo).map_err(|e|e.to_string()))
    }
    pub fn snap_local(&self,x:f64,y:f64,tolerance_m:f64)->Result<String,String>{
        self.with_state(|s|s.store.snap_local(x,y,tolerance_m).map_err(|e|e.to_string()))
    }
    pub fn snap_excluding(&self,x:f64,y:f64,tolerance_m:f64,exclude_id:String)->Result<String,String>{
        self.with_state(|s|s.store.snap_local_excluding(x,y,tolerance_m,Some(id(&exclude_id)?)).map_err(|e|e.to_string()))
    }
    pub fn attribute_page(&self,after:String,limit:u32,contains:String)->Result<String,String>{
        self.with_state(|s|s.store.attribute_page(after.parse().map_err(|_|"INVALID_CURSOR".to_owned())?,limit,&contains).map_err(|e|e.to_string()))
    }
    pub fn search_features(&self,query:String,after:String,limit:u32)->Result<String,String>{
        self.with_state(|s|s.store.search_features(&query,after.parse().map_err(|_|"INVALID_CURSOR".to_owned())?,limit).map_err(|e|e.to_string()))
    }
    pub fn feature_json(&self,feature_id:String)->Result<String,String>{
        self.with_state(|s|s.store.feature_json(id(&feature_id)?).map_err(|e|e.to_string()))
    }
    pub fn update_attributes(&self,feature_id:String,expected_revision:String,attributes_json:String)->Result<(),String>{
        if attributes_json.len()>256*1024{return Err("RESOURCE_LIMIT".into());}
        self.with_state(|s|s.store.update_attributes(id(&feature_id)?,expected_revision.parse().map_err(|_|"INVALID_REVISION".to_owned())?,serde_json::from_str(&attributes_json).map_err(|_|"INVALID_ATTRIBUTES".to_owned())?).map_err(|e|e.to_string()))
    }
    pub fn split_feature(&self,feature_id:String,expected_revision:String,vertex_index:u32)->Result<String,String>{
        self.with_state(|s|s.store.split_feature(id(&feature_id)?,expected_revision.parse().map_err(|_|"INVALID_REVISION".to_owned())?,vertex_index as usize).map(|v|v.to_string()).map_err(|e|e.to_string()))
    }
    pub fn merge_features(&self,first_id:String,first_revision:String,second_id:String,second_revision:String)->Result<(),String>{
        self.with_state(|s|s.store.merge_features(id(&first_id)?,first_revision.parse().map_err(|_|"INVALID_REVISION".to_owned())?,id(&second_id)?,second_revision.parse().map_err(|_|"INVALID_REVISION".to_owned())?).map_err(|e|e.to_string()))
    }
    pub fn attribute_schema_json(&self)->Result<String,String>{
        self.with_state(|s|s.store.attribute_schema_json().map_err(|e|e.to_string()))
    }
    pub fn set_attribute_schema(&self,fields_json:String)->Result<(),String>{
        if fields_json.len()>256*1024{return Err("RESOURCE_LIMIT".into());}
        self.with_state(|s|{
            let fields:Vec<ovg_mobile_engine::attributes::Field>=serde_json::from_str(&fields_json).map_err(|_|"INVALID_SCHEMA".to_owned())?;
            s.store.set_attribute_schema(&fields).map_err(|e|e.to_string())
        })
    }
    pub fn list_tracks(&self)->Result<String,String>{
        self.with_state(|s|s.store.list_tracks().map_err(|e|e.to_string()))
    }
    pub fn create_track(&self,name:String)->Result<String,String>{
        self.with_state(|s|s.store.create_track(&name).map(|v|v.to_string()).map_err(|e|e.to_string()))
    }
    pub fn track_state(&self,track_id:String,action:String)->Result<(),String>{
        self.with_state(|s|s.store.track_state(id(&track_id)?,&action).map_err(|e|e.to_string()))
    }
    pub fn append_fix(&self,track_id:String,fix_json:String)->Result<u64,String>{
        if fix_json.len()>4096{return Err("RESOURCE_LIMIT".into());}
        let fix=serde_json::from_str(&fix_json).map_err(|_|"INVALID_FIX".to_owned())?;
        self.with_state(|s|s.store.append_fix(id(&track_id)?,&fix).map_err(|e|e.to_string()))
    }
    pub fn recover_tracks(&self)->Result<u32,String>{
        self.with_state(|s|s.store.recover_tracks().map(|v|v as u32).map_err(|e|e.to_string()))
    }
    pub fn track_gpx(&self,track_id:String)->Result<String,String>{
        self.with_state(|s|s.store.track_gpx(id(&track_id)?).map_err(|e|e.to_string()))
    }
    pub fn viewport_styled(&self,west:f64,south:f64,east:f64,north:f64,filter_field:Option<String>,filter_json:Option<String>,label:Option<String>,category:Option<String>)->Result<String,String>{
        let value:Option<serde_json::Value>=match filter_json{
            Some(raw)=>{if raw.len()>4096{return Err("RESOURCE_LIMIT".into())}Some(serde_json::from_str(&raw).map_err(|_|"INVALID_FILTER".to_owned())?)},
            None=>None,
        };
        let filter=match (filter_field.as_deref(),value.as_ref()){(Some(k),Some(v))=>Some((k,v)),(None,None)=>None,_=>return Err("INVALID_FILTER".into())};
        self.with_state(|s|s.store.viewport_styled([west,south,east,north],filter,label.as_deref(),category.as_deref()).map_err(|e|e.to_string()))
    }
    pub fn viewport_filtered(&self,west:f64,south:f64,east:f64,north:f64,field:String,value_json:String)->Result<String,String>{
        if value_json.len()>4096{return Err("RESOURCE_LIMIT".into())}
        let value=serde_json::from_str(&value_json).map_err(|_|"INVALID_FILTER".to_owned())?;
        self.with_state(|s|s.store.viewport_filtered([west,south,east,north],&field,&value).map_err(|e|e.to_string()))
    }
    pub fn viewport_geojson(&self,west:f64,south:f64,east:f64,north:f64)->Result<String,String>{
        self.with_state(|s|s.store.viewport_geojson([west,south,east,north]).map_err(|e|e.to_string()))
    }
    pub fn import_geojson(&self,bytes:Vec<u8>)->Result<u32,String>{
        self.with_state(|s|s.store.import_geojson(&bytes).map_err(|e|e.to_string()))
    }
    pub fn import_csv(&self,bytes:Vec<u8>,x:String,y:String,epsg:u32,delimiter:u8)->Result<u32,String>{
        self.with_state(|s|s.store.import_csv(&bytes,&x,&y,epsg,delimiter).map_err(|e|e.to_string()))
    }
    pub fn export_geojson(&self)->Result<String,String>{
        self.with_state(|s|s.store.export_geojson().map_err(|e|e.to_string()))
    }
    pub fn checkpoint(&self)->Result<(),String>{
        self.with_state(|s|s.store.checkpoint().map_err(|e|e.to_string()))
    }
    pub fn start_local_processing(&self,algorithm:String,input_ids:Vec<String>,overlay_ids:Vec<String>,parameters_json:String)->Result<NativeProcessingJob,String>{
        if parameters_json.len()>65536||input_ids.len()>128||overlay_ids.len()>128{return Err("RESOURCE_LIMIT".into());}
        let algorithm=serde_json::from_value::<ovg_mobile_engine::AlgorithmId>(serde_json::Value::String(algorithm)).map_err(|_|"UNKNOWN_ALGORITHM".to_owned())?;
        let params=serde_json::from_str(&parameters_json).map_err(|_|"INVALID_PARAMETERS".to_owned())?;
        let input_ids=input_ids.iter().map(|v|id(v)).collect::<Result<Vec<_>,_>>()?;
        let overlay_ids=overlay_ids.iter().map(|v|id(v)).collect::<Result<Vec<_>,_>>()?;
        self.with_state(|s|{
            let (mut a,mut b)=s.store.processing_inputs(&input_ids,&overlay_ids).map_err(|e|e.to_string())?;
            let epsg=if algorithm==ovg_mobile_engine::AlgorithmId::Buffer{
                let projected=ovg_mobile_engine::processing::run(ovg_mobile_engine::AlgorithmId::Reproject,4326,&a,&[],&serde_json::json!({"target_srid":3857}),||false,|_|{}).map_err(|e|e.to_string())?;
                a=projected.rows.into_iter().map(|row|ovg_mobile_engine::processing::Input{id:row.source_ids[0].clone(),wkb:row.wkb,attributes:row.attributes}).collect();3857
            }else{4326};
            let handle=s.engine.start_processing(s.workspace,algorithm,epsg,std::mem::take(&mut a),std::mem::take(&mut b),params).map_err(|e|e.to_string())?;
            Ok(NativeProcessingJob{engine:s.engine.clone(),handle})
        })
    }
    pub fn start_transform(&self,source_epsg:u32,target_epsg:u32,xy:Vec<f64>)->Result<NativeJob,String>{
        self.with_state(|s|{
            let handle=s.engine.start_transform(s.workspace,source_epsg,target_epsg,xy).map_err(|e|e.to_string())?;
            Ok(NativeJob{engine:s.engine.clone(),handle})
        })
    }
}
#[flutter_rust_bridge::frb(opaque)]
pub struct NativeJob {engine:Engine,handle:Job}
impl NativeJob {
    pub fn is_finished(&self)->Result<bool,String>{self.engine.is_finished(self.handle).map_err(|e|e.to_string())}
    pub fn take_result(&self)->Result<Vec<f64>,String>{self.engine.take_result(self.handle).map_err(|e|e.to_string())}
    pub fn cancel(&self)->Result<(),String>{self.engine.cancel(self.handle).map_err(|e|e.to_string())}
    pub fn close(&self)->Result<(),String>{self.engine.dispose_job(self.handle).map_err(|e|e.to_string())}
}
impl Drop for NativeJob {fn drop(&mut self){let _=self.engine.dispose_job(self.handle);}}

#[flutter_rust_bridge::frb(opaque)]
pub struct NativeProcessingJob{engine:Engine,handle:Job}
impl NativeProcessingJob{
    pub fn is_finished(&self)->Result<bool,String>{self.engine.is_finished(self.handle).map_err(|e|e.to_string())}
    pub fn progress(&self)->Result<u32,String>{self.engine.progress(self.handle).map_err(|e|e.to_string())}
    pub fn cancel(&self)->Result<(),String>{self.engine.cancel(self.handle).map_err(|e|e.to_string())}
    pub fn take_processing_json(&self)->Result<String,String>{
        let r=self.engine.take_processing(self.handle).map_err(|e|e.to_string())?;
        serde_json::to_string(&r).map_err(|_|"SERIALIZE_RESULT".into())
    }
    pub fn close(&self)->Result<(),String>{self.engine.dispose_job(self.handle).map_err(|e|e.to_string())}
}
impl Drop for NativeProcessingJob{fn drop(&mut self){let _=self.engine.dispose_job(self.handle);}}

// Shared standalone Unified Store candidate. No automatic replacement of legacy or managed data.
use ovg_project_store::mobile as unified;
fn unified_error(e:ovg_project_store::Error)->String{format!("UNIFIED_{e:?}")}
#[flutter_rust_bridge::frb(opaque)]
pub struct NativeUnifiedProject{inner:unified::NativeProject}
pub fn list_unified_projects(root_path:String)->Result<Vec<String>,String>{unified::list_projects(Path::new(&root_path)).map_err(unified_error)}
pub fn create_unified_project(root_path:String)->Result<String,String>{unified::create_project(Path::new(&root_path)).map_err(unified_error)}
pub fn open_unified_project(root_path:String,project_id:String)->Result<NativeUnifiedProject,String>{
 Ok(NativeUnifiedProject{inner:unified::open_project(Path::new(&root_path),&project_id).map_err(unified_error)?})
}
pub fn restore_unified_project(root_path:String,exchange_root:String,name:String)->Result<String,String>{
 unified::restore_project(Path::new(&root_path),Path::new(&exchange_root),&name).map_err(unified_error)
}
impl NativeUnifiedProject{
 pub fn close(&self)->Result<(),String>{crate::media_transfer::cancel(id(&self.inner.project_id())?);self.inner.close().map_err(unified_error)}
 pub fn catalog(&self)->Result<String,String>{self.inner.catalog().map_err(unified_error)}
 pub fn add_layer(&self,layer_id:String,name:String,expected:String)->Result<String,String>{
  self.inner.add_layer(&layer_id,&name,&expected).map_err(unified_error)
 }
 pub fn apply_batch(&self,batch_json:String)->Result<String,String>{self.inner.apply(&batch_json).map_err(unified_error)}
 pub fn draw_point(&self,layer_id:String,feature_id:String,operation_id:String,expected:String,lon:f64,lat:f64,attributes_json:String)->Result<String,String>{
  if attributes_json.len()>256*1024{return Err("RESOURCE_LIMIT".into())}
  let layer=id(&layer_id)?;let feature=id(&feature_id)?;let operation=id(&operation_id)?;
  let rev=expected.parse::<u64>().map_err(|_|"INVALID_REVISION".to_owned())?;
  let wkb=ovg_mobile_engine::edit::draft("point",&[lon,lat]).map_err(|e|e.to_string())?;
  let attributes:serde_json::Value=serde_json::from_str(&attributes_json).map_err(|_|"INVALID_ATTRIBUTES".to_owned())?;
  let b=serde_json::json!({"operation":operation,"expected_project":rev,"edits":[{"layer":layer,"feature":feature,"expected":0,"image":{"wkb":wkb,"attributes":attributes}}],"links":[]});
  self.inner.apply(&b.to_string()).map_err(unified_error)
 }
 pub fn viewport(&self,layer_id:String,west:f64,south:f64,east:f64,north:f64,expected:String)->Result<String,String>{
  self.inner.viewport(&layer_id,[west,south,east,north],&expected).map_err(unified_error)
 }
 pub fn snap_unified(&self,layers:Vec<String>,x:f64,y:f64,tolerance_m:f64,expected:String,exclude_layer:Option<String>,exclude_feature:Option<String>)->Result<String,String>{
  let exclude=match (&exclude_layer,&exclude_feature){(Some(l),Some(f))=>Some((l.as_str(),f.as_str())),(None,None)=>None,_=>return Err("INVALID_EXCLUSION".into())};
  self.inner.snap(&layers,x,y,tolerance_m,&expected,exclude).map_err(unified_error)
 }
 pub fn feature_detail(&self,layer_id:String,feature_id:String,expected:String)->Result<String,String>{
  self.inner.feature(&layer_id,&feature_id,&expected).map_err(unified_error)
 }
 pub fn edit_attributes(&self,layer_id:String,feature_id:String,operation_id:String,expected:String,feature_revision:String,attributes_json:String)->Result<String,String>{
  self.inner.edit_attributes(&layer_id,&feature_id,&operation_id,&expected,&feature_revision,&attributes_json).map_err(unified_error)
 }
 pub fn create_survey(&self,layer_id:String,track_id:String,name:String,expected:String)->Result<String,String>{
  self.inner.create_survey(&layer_id,&track_id,&name,&expected).map_err(unified_error)
 }
 pub fn survey_state(&self,layer_id:String,track_id:String,action:String,expected:String)->Result<String,String>{
  self.inner.survey_state(&layer_id,&track_id,&action,&expected).map_err(unified_error)
 }
 pub fn recover_surveys(&self,expected:String)->Result<String,String>{
  self.inner.recover_surveys(&expected).map_err(unified_error)
 }
 pub fn append_survey(&self,layer_id:String,track_id:String,fix_json:String,expected:String)->Result<String,String>{
  self.inner.append_survey(&layer_id,&track_id,&fix_json,&expected).map_err(unified_error)
 }
 // Native key service: no key material enters or leaves Flutter.
 pub fn capture_media_preview(&self,layer_id:String,feature_id:String,attachment_id:String,expected:String)->Result<String,String>{
  use ovg_project_store::media::MediaKeys;
  use crate::media_keys::PlatformKeys;
  if !PlatformKeys::camera_available(){return Err("NATIVE_CAMERA_UNAVAILABLE".into())}
  let layer=id(&layer_id)?;let feature=id(&feature_id)?;let attachment=id(&attachment_id)?;
  // Validate owner and expected revision before opening the external camera.
  self.inner.feature(&layer_id,&feature_id,&expected).map_err(unified_error)?;
  let inventory:serde_json::Value=serde_json::from_str(&self.inner.media_inventory(&layer_id,"",&expected).map_err(unified_error)?).map_err(|_|"INVALID_INVENTORY".to_owned())?;
  let raw=PlatformKeys::capture_preview().map_err(unified_error)?;
  let scope=match inventory["scope"].as_str(){
   Some(s)=>{let d=id(s)?;PlatformKeys.key_for(d).map_err(unified_error)?;d},
   None=>{let d=id(&self.inner.project_id())?;PlatformKeys::provision(d).map_err(unified_error)?;d}
  };
  self.inner.capture_jpeg_native(scope,layer,feature,attachment,&raw,&expected,&PlatformKeys).map_err(unified_error)
 }
 pub fn view_media_native(&self,attachment_id:String,expected:String)->Result<bool,String>{
  if !crate::media_keys::PlatformKeys::camera_available(){return Err("NATIVE_VIEWER_UNAVAILABLE".into())}
  let raw=self.inner.read_media_native(id(&attachment_id)?,&expected,&crate::media_keys::PlatformKeys).map_err(unified_error)?;
  crate::media_keys::PlatformKeys::show_preview(&raw).map_err(unified_error)
 }
 pub fn begin_media_key_transfer(&self,layer_id:String,expected:String)->Result<String,String>{
  use crate::media_keys::PlatformKeys;
  if !PlatformKeys::available(){return Err("NATIVE_KEY_PROVIDER_UNAVAILABLE".into())}
  let v:serde_json::Value=serde_json::from_str(&self.inner.media_inventory(&layer_id,"",&expected).map_err(unified_error)?).map_err(|_|"INVALID_INVENTORY".to_owned())?;
  let scope=id(v["scope"].as_str().ok_or("NO_MEDIA_DOMAIN")?)?;
  let req=crate::media_transfer::begin(id(&self.inner.project_id())?,scope).map_err(unified_error)?;
  let fp=crate::media_transfer::fingerprint(&req).map_err(unified_error)?;
  Ok(serde_json::json!({"request":req,"fingerprint":fp,"ttl_seconds":300}).to_string())
 }
 pub fn media_transfer_fingerprint(&self,request:String)->Result<String,String>{
  crate::media_transfer::fingerprint(&request).map_err(unified_error)
 }
 pub fn seal_media_key_transfer(&self,layer_id:String,expected:String,request:String,confirmed_fingerprint:String)->Result<String,String>{
  use ovg_project_store::media::MediaKeys;
  let v:serde_json::Value=serde_json::from_str(&self.inner.media_inventory(&layer_id,"",&expected).map_err(unified_error)?).map_err(|_|"INVALID_INVENTORY".to_owned())?;
  let scope=id(v["scope"].as_str().ok_or("NO_MEDIA_DOMAIN")?)?;
  let key=crate::media_keys::PlatformKeys.key_for(scope).map_err(unified_error)?;
  crate::media_transfer::seal(scope,&request,&confirmed_fingerprint,&key).map_err(unified_error)
 }
 pub fn receive_media_key_transfer(&self,layer_id:String,attachment_id:String,expected:String,envelope:String)->Result<bool,String>{
  use ovg_project_store::{Error,media::MediaKeys};
  use zeroize::Zeroizing;
  struct Trial{scope:Uuid,key:Zeroizing<[u8;32]>}
  impl MediaKeys for Trial{fn key_for(&self,scope:Uuid)->Result<Zeroizing<[u8;32]>,Error>{if scope!=self.scope{return Err(Error::Invalid)}Ok(Zeroizing::new(*self.key))}}
  let v:serde_json::Value=serde_json::from_str(&self.inner.media_inventory(&layer_id,"",&expected).map_err(unified_error)?).map_err(|_|"INVALID_INVENTORY".to_owned())?;
  let scope=id(v["scope"].as_str().ok_or("NO_MEDIA_DOMAIN")?)?;
  let raw=crate::media_transfer::open(id(&self.inner.project_id())?,scope,&envelope).map_err(unified_error)?;
  let trial=Trial{scope,key:raw};
  // The restored attachment provides the AEAD oracle. Reject a wrong
  // transferred key before touching permanent platform key storage.
  let proof=self.inner.read_media_native(id(&attachment_id)?,&expected,&trial).map_err(unified_error)?;
  drop(proof);
  crate::media_keys::PlatformKeys::install(scope,&trial.key).map_err(unified_error)?;
  Ok(true)
 }
 pub fn cancel_media_key_transfer(&self)->Result<(),String>{crate::media_transfer::cancel(id(&self.inner.project_id())?);Ok(())}
 pub fn media_key_status(&self,layer_id:String,expected:String)->Result<String,String>{
  use ovg_project_store::media::MediaKeys;
  let v:serde_json::Value=serde_json::from_str(&self.inner.media_inventory(&layer_id,"",&expected).map_err(unified_error)?).map_err(|_|"INVALID_INVENTORY".to_owned())?;
  let scope=v["scope"].as_str().map(id).transpose()?;
  let available=crate::media_keys::PlatformKeys::available();
  let unlocked=scope.is_some_and(|s|crate::media_keys::PlatformKeys.key_for(s).is_ok());
  Ok(serde_json::json!({"provider_available":available,"scope":scope,"key_available":unlocked,"native_camera":crate::media_keys::PlatformKeys::camera_available()}).to_string())
 }
 /// Explicit reference manifest, private legacy workspace vault only.
 /// Source scope must already have a registered key; never provision a source.
 pub fn migrate_media_manifest(&self,legacy_root:String,manifest_json:String,expected:String)->Result<String,String>{
  use ovg_project_store::media::{ImportRef,MediaKeys};
  use ovg_local_storage::media::BlobRef;
  if manifest_json.len()>64*1024{return Err("RESOURCE_LIMIT".into())}
  let v:serde_json::Value=serde_json::from_str(&manifest_json).map_err(|_|"INVALID_MANIFEST".to_owned())?;
  if v["version"]!=1{return Err("INVALID_MANIFEST_VERSION".into())}
  let parse=|v:&serde_json::Value|id(v.as_str().ok_or("INVALID_MANIFEST_ID")?);
  let source=parse(&v["source_scope"])?;
  let items=v["items"].as_array().ok_or("INVALID_MANIFEST")?;
  if items.is_empty()||items.len()>16{return Err("RESOURCE_LIMIT".into())}
  let mut refs=Vec::new();
  for r in items{
   let sha=r["ciphertext_sha256"].as_str().ok_or("INVALID_DIGEST")?;
   if sha.len()!=64||!sha.bytes().all(|c|c.is_ascii_hexdigit()){return Err("INVALID_DIGEST".into())}
   let mut hash=[0u8;32];for (i,b) in hash.iter_mut().enumerate(){*b=u8::from_str_radix(&sha[2*i..2*i+2],16).map_err(|_|"INVALID_DIGEST".to_owned())?;}
   refs.push(ImportRef{layer:parse(&r["layer"])?,feature:parse(&r["feature"])?,blob:BlobRef{id:parse(&r["blob_id"])?,ciphertext_sha256:hash}});
  }
  let root=root(&legacy_root)?;
  let workspace=root.join(source.to_string());let vault=workspace.join("media");
  for p in [&workspace,&vault]{if !fs::symlink_metadata(p).is_ok_and(|m|m.is_dir()){return Err("LEGACY_VAULT_UNAVAILABLE".into())}}
  let keys=crate::media_keys::PlatformKeys;
  keys.key_for(source).map_err(unified_error)?;
  let inventory:serde_json::Value=serde_json::from_str(&self.inner.media_inventory(&refs[0].layer.to_string(),"",&expected).map_err(unified_error)?).map_err(|_|"INVALID_INVENTORY".to_owned())?;
  let dest=match inventory["scope"].as_str(){
   Some(s)=>{let d=id(s)?;keys.key_for(d).map_err(unified_error)?;d},
   None=>{let d=id(&self.inner.project_id())?;if d==source{return Err("INVALID_SCOPE".into())}crate::media_keys::PlatformKeys::provision(d).map_err(unified_error)?;d}
  };
  let (revision,items)=self.inner.migrate_media_native(&vault,source,dest,&refs,&keys,&expected,&std::sync::atomic::AtomicBool::new(false)).map_err(unified_error)?;
  Ok(serde_json::json!({"revision":revision.to_string(),"count":items.len()}).to_string())
 }
 pub fn verify_media_unlock(&self,attachment_id:String,expected:String)->Result<bool,String>{
  let plain=self.inner.read_media_native(id(&attachment_id)?,&expected,&crate::media_keys::PlatformKeys).map_err(unified_error)?;
  // Verification only: zeroizing plaintext is dropped in Rust, never exported.
  Ok(!plain.is_empty())
 }
 // Locked metadata only. No secret keys or decrypted media cross FRB.
 pub fn media_inventory(&self,layer_id:String,after:String,expected:String)->Result<String,String>{
  self.inner.media_inventory(&layer_id,&after,&expected).map_err(unified_error)
 }
 pub fn vector_tile(&self,layer_id:String,z:u8,x:u32,y:u32,expected:String)->Result<Vec<u8>,String>{
  self.inner.vector_tile(&layer_id,z,x,y,&expected).map_err(unified_error)
 }
 pub fn tile_archive(&self,layers:Vec<String>,west:f64,south:f64,east:f64,north:f64,z:u8,expected:String,cache_root:String)->Result<String,String>{
  self.inner.tile_archive(&layers,[west,south,east,north],z,&expected,Path::new(&cache_root)).map_err(unified_error)
 }
 pub fn release_tile_archive(&self,lease:String)->Result<(),String>{
  self.inner.release_tile_archive(&lease).map_err(unified_error)
 }
 pub fn survey_tracks(&self,layer_id:String,after:String,expected:String)->Result<String,String>{
  self.inner.survey_tracks(&layer_id,&after,&expected).map_err(unified_error)
 }
 pub fn survey_fixes(&self,layer_id:String,track_id:String,after:String,expected:String)->Result<String,String>{
  self.inner.survey_fixes(&layer_id,&track_id,&after,&expected).map_err(unified_error)
 }
 pub fn commit_geojson(&self,layer_id:String,feature_id:String,operation_id:String,expected:String,feature_revision:String,geometry_json:String,attributes_json:String)->Result<String,String>{
  self.inner.commit_geojson(&layer_id,&feature_id,&operation_id,&expected,&feature_revision,&geometry_json,&attributes_json).map_err(unified_error)
 }
 pub fn commit_geometry(&self,layer_id:String,feature_id:String,operation_id:String,expected:String,feature_revision:String,kind:String,xy:Vec<f64>,attributes_json:String)->Result<String,String>{
  if attributes_json.len()>256*1024||xy.len()>8192{return Err("RESOURCE_LIMIT".into())}
  let layer=id(&layer_id)?;let feature=id(&feature_id)?;let operation=id(&operation_id)?;
  let rev=expected.parse::<u64>().map_err(|_|"INVALID_REVISION".to_owned())?;
  let fr=feature_revision.parse::<u64>().map_err(|_|"INVALID_REVISION".to_owned())?;
  let wkb=ovg_mobile_engine::edit::draft(&kind,&xy).map_err(|e|e.to_string())?;
  let attributes:serde_json::Value=serde_json::from_str(&attributes_json).map_err(|_|"INVALID_ATTRIBUTES".to_owned())?;
  self.inner.apply(&serde_json::json!({"operation":operation,"expected_project":rev,"edits":[{"layer":layer,"feature":feature,"expected":fr,"image":{"wkb":wkb,"attributes":attributes}}],"links":[]}).to_string()).map_err(unified_error)
 }
 pub fn delete_feature(&self,layer_id:String,feature_id:String,operation_id:String,expected:String,feature_revision:String)->Result<String,String>{
  let layer=id(&layer_id)?;let feature=id(&feature_id)?;let operation=id(&operation_id)?;
  let rev=expected.parse::<u64>().map_err(|_|"INVALID_REVISION".to_owned())?;
  let fr=feature_revision.parse::<u64>().map_err(|_|"INVALID_REVISION".to_owned())?;
  self.inner.apply(&serde_json::json!({"operation":operation,"expected_project":rev,"edits":[{"layer":layer,"feature":feature,"expected":fr,"image":null}],"links":[]}).to_string()).map_err(unified_error)
 }
 pub fn compensate(&self,operation_id:String,expected:String)->Result<String,String>{self.inner.compensate(&operation_id,&expected).map_err(unified_error)}
 pub fn query(&self,layer_id:String,west:f64,south:f64,east:f64,north:f64,after:String,limit:u32,expected:String)->Result<String,String>{
  self.inner.query(&layer_id,[west,south,east,north],&after,limit,&expected).map_err(unified_error)
 }
 pub fn integrity(&self)->Result<bool,String>{self.inner.integrity().map_err(unified_error)}
 pub fn backup(&self,exchange_root:String,expected:String)->Result<String,String>{
  self.inner.backup(Path::new(&exchange_root),&expected).map_err(unified_error)
 }
}

#[cfg(test)]
mod unified_bridge_tests{
 use super::*;
 struct Fixture(std::path::PathBuf);
 impl Drop for Fixture{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
 #[test]fn unified_bridge_backup_replay_and_legacy_isolation(){
  let fixture=Fixture(std::env::temp_dir().join(format!("ovg-unified-test-{}",Uuid::new_v4())));
  let root=fixture.0.join("unified");let exchange=fixture.0.join("exchange");let legacy=fixture.0.join("legacy");
  let r=root.to_string_lossy().to_string();let x=exchange.to_string_lossy().to_string();let l=legacy.to_string_lossy().to_string();
  let legacy_id=create_local_workspace(l.clone()).unwrap();
  let project=create_unified_project(r.clone()).unwrap();
  let w=open_unified_project(r.clone(),project).unwrap();
  let c:serde_json::Value=serde_json::from_str(&w.catalog().unwrap()).unwrap();
  let layer=c["layers"][0]["id"].as_str().unwrap().to_owned();
  let f=Uuid::new_v4().to_string();let op=Uuid::new_v4().to_string();
  let draw=||w.draw_point(layer.clone(),f.clone(),op.clone(),"1".into(),106.,11.,r#"{"name":"mobile"}"#.into());
  let receipt=draw().unwrap();assert_eq!(draw().unwrap(),receipt);
  let b=w.backup(x.clone(),"2".into()).unwrap();
  w.close().unwrap();assert!(w.catalog().is_err());
  let restored=restore_unified_project(r.clone(),x,b).unwrap();let z=open_unified_project(r,restored).unwrap();
  let q:serde_json::Value=serde_json::from_str(&z.query(layer,105.,10.,107.,12.,"0".into(),20,"2".into()).unwrap()).unwrap();
  assert_eq!(q["rows"][0]["id"],f);
  assert!(z.integrity().unwrap());z.close().unwrap();
  assert_eq!(list_local_workspaces(l).unwrap(),vec![legacy_id]);
 }
}

#[cfg(test)]
mod unified_map_tests{
 use super::*;
 #[test]fn local_workspace_opens_wgs84_stores_only(){
  let dir=std::env::temp_dir().join(format!("ovg-mobile-crs-{}",Uuid::new_v4()));std::fs::create_dir_all(&dir).unwrap();
  let root=dir.to_string_lossy().to_string();
  let id=create_local_workspace(root.clone()).unwrap();
  drop(open_local_workspace(root.clone(),id.clone()).unwrap());
  let file=dir.join(&id).join("workspace.gpkg");std::fs::remove_file(&file).unwrap();
  drop(LocalStore::create(&file,QUOTA,5897).unwrap());
  assert_eq!(open_local_workspace(root,id).err(),Some("UNSUPPORTED_DATABASE".to_owned()));
  std::fs::remove_dir_all(dir).unwrap();
 }
 #[test]fn viewport_edit_delete_and_stale_revision(){
  let dir=std::env::temp_dir().join(format!("ovg-unified-map-{}",Uuid::new_v4()));
  let root=dir.to_string_lossy().to_string();
  let p=create_unified_project(root.clone()).unwrap();let w=open_unified_project(root,p).unwrap();
  let c:serde_json::Value=serde_json::from_str(&w.catalog().unwrap()).unwrap();
  let l=c["layers"][0]["id"].as_str().unwrap().to_owned();let f=Uuid::new_v4().to_string();
  let op=||Uuid::new_v4().to_string();
  w.commit_geometry(l.clone(),f.clone(),op(),"1".into(),"0".into(),"line".into(),vec![106.,11.,106.1,11.1],"{}".into()).unwrap();
  let view=|r:&str|w.viewport(l.clone(),105.,10.,108.,12.,r.into());
  let a:serde_json::Value=serde_json::from_str(&view("2").unwrap()).unwrap();
  assert_eq!(a["data"]["features"][0]["geometry"]["type"],"LineString");
  assert!(view("1").is_err());
  let detail:serde_json::Value=serde_json::from_str(&w.feature_detail(l.clone(),f.clone(),"2".into()).unwrap()).unwrap();
  assert_eq!(detail["revision"],"1");
  assert!(w.edit_attributes(l.clone(),f.clone(),op(),"2".into(),"0".into(),"{}".into()).is_err());
  assert_eq!(w.edit_attributes(l.clone(),f.clone(),op(),"2".into(),"1".into(),r#"{"name":"road"}"#.into()).unwrap(),"3");
  assert!(w.delete_feature(l.clone(),f.clone(),op(),"3".into(),"1".into()).is_err());
  w.delete_feature(l.clone(),f.clone(),op(),"3".into(),"2".into()).unwrap();
  let empty:serde_json::Value=serde_json::from_str(&view("4").unwrap()).unwrap();assert_eq!(empty["data"]["features"].as_array().unwrap().len(),0);
  w.compensate(op(),"4".into()).unwrap();
  let restored:serde_json::Value=serde_json::from_str(&view("5").unwrap()).unwrap();assert_eq!(restored["data"]["features"][0]["properties"]["attributes"]["name"],"road");
  assert!(w.integrity().unwrap());w.close().unwrap();drop(w);fs::remove_dir_all(dir).unwrap();
 }
}

#[cfg(test)]
mod unified_snap_tests{
 use super::*;
 #[test]fn snap_across_layers_exclusion_and_vertex_move(){
  let dir=std::env::temp_dir().join(format!("ovg-unified-snap-{}",Uuid::new_v4()));let root=dir.to_string_lossy().to_string();
  let p=create_unified_project(root.clone()).unwrap();let w=open_unified_project(root,p).unwrap();
  let c:serde_json::Value=serde_json::from_str(&w.catalog().unwrap()).unwrap();
  let l=c["layers"][0]["id"].as_str().unwrap().to_owned();let other=Uuid::new_v4().to_string();
  let op=||Uuid::new_v4().to_string();let f=op();let g=op();
  w.add_layer(other.clone(),"reference".into(),"1".into()).unwrap();
  w.commit_geometry(l.clone(),f.clone(),op(),"2".into(),"0".into(),"line".into(),vec![106.,11.,106.001,11.],"{}".into()).unwrap();
  w.draw_point(other.clone(),g.clone(),op(),"3".into(),106.0005,11.0001,"{}".into()).unwrap();
  let snap=|r:&str,exclude:bool|w.snap_unified(vec![l.clone(),other.clone()],106.0005,11.,30.,r.into(),exclude.then(||l.clone()),exclude.then(||f.clone()));
  let hit:serde_json::Value=serde_json::from_str(&snap("4",false).unwrap()).unwrap();assert_eq!(hit["feature"],f);assert_eq!(hit["vertex"],false);
  let hit:serde_json::Value=serde_json::from_str(&snap("4",true).unwrap()).unwrap();assert_eq!(hit["feature"],g);assert_eq!(hit["layer"],other);assert_eq!(hit["vertex"],true);
  assert!(snap("3",true).is_err());
  w.commit_geometry(l.clone(),f.clone(),op(),"4".into(),"1".into(),"line".into(),vec![106.,11.,106.0005,11.0001,106.001,11.],"{}".into()).unwrap();
  let view:serde_json::Value=serde_json::from_str(&w.feature_detail(l,f,"5".into()).unwrap()).unwrap();
  assert_eq!(view["geometry"]["coordinates"].as_array().unwrap().len(),3);
  assert_eq!(view["revision"],"2");assert!(w.integrity().unwrap());w.close().unwrap();drop(w);fs::remove_dir_all(dir).unwrap();
 }
}

#[cfg(test)]
mod active_unified_survey_tests{
 use super::*;
 #[test]fn unified_capture_bridge_roundtrip(){
  let dir=std::env::temp_dir().join(format!("ovg-active-survey-{}",Uuid::new_v4()));
  let root=dir.to_string_lossy().to_string();
  let p=create_unified_project(root.clone()).unwrap();let w=open_unified_project(root.clone(),p.clone()).unwrap();
  let c:serde_json::Value=serde_json::from_str(&w.catalog().unwrap()).unwrap();
  let l=c["layers"][0]["id"].as_str().unwrap().to_owned();let t=Uuid::new_v4().to_string();
  w.create_survey(l.clone(),t.clone(),"GPS".into(),"1".into()).unwrap();
  w.survey_state(l.clone(),t.clone(),"resume".into(),"2".into()).unwrap();
  let fix=r#"{"lon":106.7,"lat":11.0,"accuracy_m":4.0,"altitude_m":null,"utc_ms":1700000000000,"provider":"os","quality":"unknown","satellites":null}"#.to_owned();
  let r:serde_json::Value=serde_json::from_str(&w.append_survey(l.clone(),t.clone(),fix,"3".into()).unwrap()).unwrap();
  assert_eq!(r["revision"],"4");assert_eq!(r["seq"],1);
  w.close().unwrap();drop(w);
  let w=open_unified_project(root,p).unwrap();
  assert_eq!(w.recover_surveys("4".into()).unwrap(),"5");
  let tracks:serde_json::Value=serde_json::from_str(&w.survey_tracks(l.clone(),"".into(),"5".into()).unwrap()).unwrap();assert_eq!(tracks[0]["state"],"paused");
  let page:serde_json::Value=serde_json::from_str(&w.survey_fixes(l,t,"0".into(),"5".into()).unwrap()).unwrap();
  assert_eq!(page["rows"][0]["fix"]["quality"],"unknown");assert!(w.integrity().unwrap());
  w.close().unwrap();drop(w);fs::remove_dir_all(dir).unwrap();
 }
}

#[cfg(test)]
mod unified_tile_bridge_tests{
 use super::*;
 #[test]fn binary_tile_revision_and_archive_lease(){
  let dir=std::env::temp_dir().join(format!("ovg-tile-bridge-{}",Uuid::new_v4()));let root=dir.join("projects").to_string_lossy().to_string();
  let cache=dir.join("cache").to_string_lossy().to_string();let p=create_unified_project(root.clone()).unwrap();let w=open_unified_project(root,p).unwrap();
  let c:serde_json::Value=serde_json::from_str(&w.catalog().unwrap()).unwrap();let l=c["layers"][0]["id"].as_str().unwrap().to_owned();
  w.draw_point(l.clone(),Uuid::new_v4().to_string(),Uuid::new_v4().to_string(),"1".into(),106.,11.,"{}".into()).unwrap();
  assert!(!w.vector_tile(l.clone(),0,0,0,"2".into()).unwrap().is_empty());
  assert!(w.vector_tile(l.clone(),0,0,0,"1".into()).is_err());
  let create=||w.tile_archive(vec![l.clone()],105.99,10.99,106.01,11.01,8,"2".into(),cache.clone());
  let first:serde_json::Value=serde_json::from_str(&create().unwrap()).unwrap();let second:serde_json::Value=serde_json::from_str(&create().unwrap()).unwrap();
  let path=std::path::PathBuf::from(first["archive"]["path"].as_str().unwrap());assert!(path.exists());
  assert!(create().is_err());w.release_tile_archive(first["lease"].as_str().unwrap().into()).unwrap();assert!(!path.exists());
  let path=std::path::PathBuf::from(second["archive"]["path"].as_str().unwrap());assert!(path.exists());
  w.close().unwrap();assert!(!path.exists());drop(w);fs::remove_dir_all(dir).unwrap();
 }
}


/// Native managed cache status. The default build has no enrolled authority.
/// This read-only bridge cannot accept credentials, keys, clocks or leases.
pub fn managed_sync_status(scope_json:String,after:Option<String>,limit:u32)->Result<String,String>{
    if scope_json.len()>4096||!(1..=100).contains(&limit)||after.as_ref().is_some_and(|s|s.is_empty()||s.len()>128){return Err("INVALID_QUEUE_PAGE".into());}
    #[cfg(feature="managed-sync-candidate")]
    {
        let scope:ovg_managed_mobile::Scope=serde_json::from_str(&scope_json).map_err(|_|"INVALID_SCOPE".to_owned())?;
        scope.validate().map_err(|e|e.to_string())?;
        return match crate::managed_host::with_active(|host|{
            if !host.matches_scope(&scope){return Err(ovg_managed_mobile::Error::Scope);}
            let cursor=host.cursor()?;
            let rows=host.status(after.as_deref(),limit as usize)?;
            Ok(serde_json::json!({"state":"active","cursor":cursor.to_string(),"items":rows,"can_edit":host.edit_allowed()?}).to_string())
        }) {
            Ok(value)=>Ok(value),
            Err(ovg_managed_mobile::Error::Locked|ovg_managed_mobile::Error::Reset|ovg_managed_mobile::Error::Scope)=>Ok(serde_json::json!({"state":"locked","items":[]}).to_string()),
            Err(e)=>Err(e.to_string()),
        };
    }
    #[cfg(not(feature="managed-sync-candidate"))]
    Ok(serde_json::json!({"state":"unavailable","items":[]}).to_string())
}

/// Closing managed authority never affects a standalone local workspace.
pub fn managed_sync_lock()->Result<(),String>{
    #[cfg(feature="managed-sync-candidate")]
    crate::managed_host::detach().map_err(|e|e.to_string())?;
    Ok(())
}

pub fn managed_offline_begin(scope_json:String)->Result<String,String>{
 #[cfg(feature="managed-sync-candidate")]
 {
  if scope_json.len()>4096{return Err("INVALID_SCOPE".into());}
  let scope=serde_json::from_str(&scope_json).map_err(|_|"INVALID_SCOPE".to_owned())?;
  return crate::managed_host::begin_enrollment(scope).map_err(|e|e.to_string());
 }
 #[cfg(not(feature="managed-sync-candidate"))]
 {let _=scope_json;Err("OFFLINE_PROFILE_UNAVAILABLE".into())}
}
pub fn managed_offline_install(root_path:String,scope_json:String,lease:Vec<u8>,signature:Vec<u8>,challenge_signature:Vec<u8>,package:Vec<u8>)->Result<(),String>{
 #[cfg(feature="managed-sync-candidate")]
 {
  if scope_json.len()>4096{return Err("INVALID_SCOPE".into());}
  let scope=serde_json::from_str(&scope_json).map_err(|_|"INVALID_SCOPE".to_owned())?;
  return crate::managed_host::install_enrollment(Path::new(&root_path),&scope,&lease,&signature,&challenge_signature,&package).map_err(|e|e.to_string());
 }
 #[cfg(not(feature="managed-sync-candidate"))]
 {let _=(root_path,scope_json,lease,signature,challenge_signature,package);Err("OFFLINE_PROFILE_UNAVAILABLE".into())}
}

pub fn managed_offline_features(scope_json:String,layer_id:String,after:Option<String>)->Result<String,String>{
 #[cfg(feature="managed-sync-candidate")]
 {
  if scope_json.len()>4096{return Err("INVALID_SCOPE".into());}
  let scope:ovg_managed_mobile::Scope=serde_json::from_str(&scope_json).map_err(|_|"INVALID_SCOPE".to_owned())?;
  scope.validate().map_err(|e|e.to_string())?;
  let layer=id(&layer_id)?;
  return crate::managed_host::with_active(|host|{
   if !host.matches_scope(&scope){return Err(ovg_managed_mobile::Error::Scope);}
   host.pinned_feature_page(layer,after.as_deref(),50).map(|v|v.to_string())
  }).map_err(|e|e.to_string());
 }
 #[cfg(not(feature="managed-sync-candidate"))]
 {let _=(scope_json,layer_id,after);Err("OFFLINE_PROFILE_UNAVAILABLE".into())}
}

pub fn preview_survey_dxf(bytes:Vec<u8>)->Result<String,String>{
 let strokes=ovg_mobile_engine::cad_preview::preview_bytes(&bytes).map_err(str::to_owned)?;
 serde_json::to_string(&strokes).map_err(|_|"CAD_SERIALIZE".to_owned())
}
pub fn preview_survey_point_cloud(bytes:Vec<u8>)->Result<String,String>{
 ovg_mobile_engine::survey_assets::point_cloud(&bytes).map(|v|v.to_string()).map_err(str::to_owned)
}

pub fn edit_survey_dxf(bytes:Vec<u8>,handle:String,operation_json:String)->Result<Vec<u8>,String>{
 if operation_json.len()>256*1024{return Err("CAD_EDIT_LIMIT".into());}
 let operation=serde_json::from_str(&operation_json).map_err(|_|"CAD_EDIT_INVALID".to_owned())?;
 ovg_mobile_engine::cad_preview::edit_bytes(&bytes,&handle,&operation).map_err(str::to_owned)
}

#[cfg(feature="managed-sync-candidate")]
fn scoped_managed<T>(scope_json:&str,action:impl FnOnce(&crate::managed_host::ManagedHost)->Result<T,ovg_managed_mobile::Error>)->Result<T,String>{
 if scope_json.len()>4096{return Err("INVALID_SCOPE".into());}
 let scope:ovg_managed_mobile::Scope=serde_json::from_str(scope_json).map_err(|_|"INVALID_SCOPE".to_owned())?;
 scope.validate().map_err(|e|e.to_string())?;
 crate::managed_host::with_active(|host|{if !host.matches_scope(&scope){return Err(ovg_managed_mobile::Error::Scope);}action(host)}).map_err(|e|e.to_string())
}
/// Offline candidate edit intent only; does not mutate canonical cache geometry.
pub fn managed_stage_edit(scope_json:String,intent_json:String)->Result<(),String>{
 #[cfg(feature="managed-sync-candidate")]
 {
  if intent_json.len()>8192{return Err("EDIT_LIMIT".into());}
  let c:ovg_managed_mobile::sync::Commit=serde_json::from_str(&intent_json).map_err(|_|"INVALID_EDIT".to_owned())?;
  if c.allow_deletes||c.operations.len()!=1||c.operations[0]["op_type"]!="update"||!c.operation_id.starts_with(&format!("mobile-{}-",c.session_id)){return Err("EDIT_PROFILE_DENIED".into());}
  scoped_managed(&scope_json,|host|host.enqueue(intent_json.as_bytes()))
 }
 #[cfg(not(feature="managed-sync-candidate"))]
 {let _=(scope_json,intent_json);Err("OFFLINE_PROFILE_UNAVAILABLE".into())}
}
pub fn managed_outbox_intent(scope_json:String,operation_id:String)->Result<String,String>{
 #[cfg(feature="managed-sync-candidate")]
 {scoped_managed(&scope_json,|host|host.inspect_intent(&operation_id).map(|v|v.to_string()))}
 #[cfg(not(feature="managed-sync-candidate"))]
 {let _=(scope_json,operation_id);Err("OFFLINE_PROFILE_UNAVAILABLE".into())}
}
pub fn managed_begin_send(scope_json:String,operation_id:String)->Result<String,String>{
 #[cfg(feature="managed-sync-candidate")]
 {scoped_managed(&scope_json,|host|String::from_utf8(host.begin_send(&operation_id)?).map_err(|_|ovg_managed_mobile::Error::Invalid))}
 #[cfg(not(feature="managed-sync-candidate"))]
 {let _=(scope_json,operation_id);Err("OFFLINE_PROFILE_UNAVAILABLE".into())}
}
pub fn managed_mark_outcome(scope_json:String,operation_id:String,conflict:bool)->Result<(),String>{
 #[cfg(feature="managed-sync-candidate")]
 {scoped_managed(&scope_json,|host|if conflict{host.conflict(&operation_id)}else{host.unknown(&operation_id)})}
 #[cfg(not(feature="managed-sync-candidate"))]
 {let _=(scope_json,operation_id,conflict);Err("OFFLINE_PROFILE_UNAVAILABLE".into())}
}
pub fn managed_discard_edit(scope_json:String,operation_id:String)->Result<(),String>{
 #[cfg(feature="managed-sync-candidate")]
 {scoped_managed(&scope_json,|host|host.discard(&operation_id))}
 #[cfg(not(feature="managed-sync-candidate"))]
 {let _=(scope_json,operation_id);Err("OFFLINE_PROFILE_UNAVAILABLE".into())}
}
pub fn managed_accept_signed_receipt(scope_json:String,payload:Vec<u8>,signature:Vec<u8>)->Result<(),String>{
 #[cfg(feature="managed-sync-candidate")]
 {scoped_managed(&scope_json,|host|host.signed_receipt(&payload,&signature))}
 #[cfg(not(feature="managed-sync-candidate"))]
 {let _=(scope_json,payload,signature);Err("OFFLINE_PROFILE_UNAVAILABLE".into())}
}

// Connection controller and sync plan, shared with Desktop. Local-only: none of these performs network I/O,
// accepts a credential, key, clock or source selection, or changes the lease.
/// Explicit user Unlink of the managed workspace. `UNLINK_BLOCKED` while any queued, uncertain, conflict,
/// awaiting-delta, historical or draft work remains. Never deletes data and never touches a Standalone workspace.
pub fn managed_unlink(scope_json:String)->Result<(),String>{
 #[cfg(feature="managed-sync-candidate")]
 {
  if scope_json.len()>4096{return Err("INVALID_SCOPE".into());}
  let scope:ovg_managed_mobile::Scope=serde_json::from_str(&scope_json).map_err(|_|"INVALID_SCOPE".to_owned())?;
  scope.validate().map_err(|e|e.to_string())?;
  return crate::managed_host::unlink(&scope);
 }
 #[cfg(not(feature="managed-sync-candidate"))]
 {let _=scope_json;Err("OFFLINE_PROFILE_UNAVAILABLE".into())}
}
/// Transport-failure report: `offline`, `server_unavailable` or `protocol_error` only (the shared link-state enum;
/// anything else is INVALID). It never marks the link Online, needs no open tick and grants no authority.
pub fn managed_report_link(scope_json:String,state:String)->Result<String,String>{
 #[cfg(feature="managed-sync-candidate")]
 {
  if state.len()>32{return Err("INVALID".into());}
  let state:ovg_managed_mobile::connection::LinkState=serde_json::from_value(serde_json::Value::String(state)).map_err(|_|"INVALID".to_owned())?;
  scoped_managed(&scope_json,|host|host.report_link(state).and_then(|s|serde_json::to_string(&s).map_err(|_|ovg_managed_mobile::Error::Invalid)))
 }
 #[cfg(not(feature="managed-sync-candidate"))]
 {let _=(scope_json,state);Err("OFFLINE_PROFILE_UNAVAILABLE".into())}
}
/// Read-only plan over the installed snapshot's own sources.
pub fn managed_sync_plan(scope_json:String)->Result<String,String>{
 #[cfg(feature="managed-sync-candidate")]
 {scoped_managed(&scope_json,|host|host.sync_plan(false).map(|p|crate::managed_host::plan_json(&p).to_string()))}
 #[cfg(not(feature="managed-sync-candidate"))]
 {let _=scope_json;Err("OFFLINE_PROFILE_UNAVAILABLE".into())}
}
pub fn managed_connection_status(scope_json:String)->Result<String,String>{
 #[cfg(feature="managed-sync-candidate")]
 {scoped_managed(&scope_json,|host|host.connection_status().and_then(|s|serde_json::to_string(&s).map_err(|_|ovg_managed_mobile::Error::Invalid)))}
 #[cfg(not(feature="managed-sync-candidate"))]
 {let _=scope_json;Err("OFFLINE_PROFILE_UNAVAILABLE".into())}
}
/// Manual offline forces Manual mode and never clears a review hold.
pub fn managed_set_offline(scope_json:String,offline:bool)->Result<String,String>{
 #[cfg(feature="managed-sync-candidate")]
 {scoped_managed(&scope_json,|host|host.set_offline(offline).and_then(|s|serde_json::to_string(&s).map_err(|_|ovg_managed_mobile::Error::Invalid)))}
 #[cfg(not(feature="managed-sync-candidate"))]
 {let _=(scope_json,offline);Err("OFFLINE_PROFILE_UNAVAILABLE".into())}
}
/// Explicit consent: upload needs sync enabled and a lease that allows editing; it never survives a new session.
pub fn managed_configure_sync(scope_json:String,enabled:bool,allow_upload:bool)->Result<String,String>{
 #[cfg(feature="managed-sync-candidate")]
 {scoped_managed(&scope_json,|host|host.configure_sync(enabled,allow_upload).and_then(|s|serde_json::to_string(&s).map_err(|_|ovg_managed_mobile::Error::Invalid)))}
 #[cfg(not(feature="managed-sync-candidate"))]
 {let _=(scope_json,enabled,allow_upload);Err("OFFLINE_PROFILE_UNAVAILABLE".into())}
}
/// \`outcome=None\` asks whether a tick is due and returns its single bounded step; the caller runs the existing
/// authority/receipt/send path and then reports \`progress|idle|retry|review|local_error\`. A report without an open
/// tick is refused.
pub fn managed_sync_tick(scope_json:String,outcome:Option<String>)->Result<String,String>{
 #[cfg(feature="managed-sync-candidate")]
 {scoped_managed(&scope_json,|host|{
  let status_json=|s:&ovg_managed_mobile::connection::ConnectionStatus|serde_json::to_value(s).map_err(|_|ovg_managed_mobile::Error::Invalid);
  match outcome.as_deref(){
   None=>{let t=host.tick_begin()?;Ok(serde_json::json!({"status":status_json(&t.status)?,"due":t.plan.is_some(),"allow_upload":t.allow_upload,"plan":t.plan.as_ref().map(crate::managed_host::plan_json)}).to_string())}
   Some(result)=>{let s=host.tick_finish(crate::managed_host::parse_tick_result(result)?)?;Ok(serde_json::json!({"status":status_json(&s)?,"due":false,"allow_upload":false,"plan":null}).to_string())}
  }
 })}
 #[cfg(not(feature="managed-sync-candidate"))]
 {let _=(scope_json,outcome);Err("OFFLINE_PROFILE_UNAVAILABLE".into())}
}
