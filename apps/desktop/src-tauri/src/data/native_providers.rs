//! Native provider commands. Default build fails closed when drivers are absent.
use super::*;
use unified::{Unified,work};
#[tauri::command]
pub fn native_provider_status(window:WebviewWindow)->Reply<Value>{
 trusted(&window)?;
 Ok(serde_json::json!({"ogr_linked":cfg!(feature="native-ogr"),"analytics_linked":cfg!(feature="native-analytics"),"analytics_provider":if cfg!(feature="native-analytics"){"datafusion"}else{"unavailable"},"mlt_candidate_linked":cfg!(feature="native-mlt-candidate"),"gpu_preview_linked":cfg!(feature="native-vello"),"cubecl_linked":cfg!(all(feature="native-ogr",feature="native-cubecl")),"plugin_sandbox_linked":cfg!(feature="native-sandbox"),"qualification":"candidate","spatial":if cfg!(feature="native-analytics"){"GeoDataFusion point summary"}else{"unavailable"},"parquet":"requires GDAL Parquet driver"}))
}
#[tauri::command]
pub async fn native_import_ogr(window:WebviewWindow,u:State<'_,Unified>,handle:Uuid,layer:Uuid,index:usize,expected:String)->Reply<Option<Value>>{
 #[cfg(feature="native-ogr")]{
  if index>=64{return Err("INVALID_LAYER".into())}
  let app=window.app_handle().clone();
  work(window,u.inner().clone(),move|s|{
   s.with(handle,|_|Ok(()))?;
   let Some(file)=app.dialog().file().add_filter("Shapefile / FlatGeobuf / GeoParquet",&["shp","fgb","parquet"]).blocking_pick_file() else{return Ok(None)};
   let path=file.into_path().map_err(|_|"INVALID_STORAGE")?;
   s.import_ogr(handle,layer,&path,index,expected).map(Some)
  }).await
 }
 #[cfg(not(feature="native-ogr"))]{let _=(u,handle,layer,index,expected);trusted(&window)?;Err("NATIVE_OGR_NOT_LINKED".into())}
}
#[tauri::command]
pub async fn native_proj(window:WebviewWindow,u:State<'_,Unified>,handle:Uuid,source:u32,target:u32,xy:Vec<[f64;2]>)->Reply<Vec<[f64;2]>>{
 #[cfg(feature="native-ogr")]{
  work(window,u.inner().clone(),move|s|s.with(handle,|_|ovg_native_providers::ogr::transform(source,target,&xy))).await
 }
 #[cfg(not(feature="native-ogr"))]{let _=(u,handle,source,target,xy);trusted(&window)?;Err("NATIVE_PROJ_NOT_LINKED".into())}
}
#[tauri::command]
pub async fn native_point_summary(window:WebviewWindow,u:State<'_,Unified>,handle:Uuid,layer:Uuid,expected:String,spatial:bool,request_id:Uuid)->Reply<Value>{
 #[cfg(feature="native-analytics")]{
  trusted(&window)?;
  let read=ReadPermit::acquire(request_id)?;
  // The shared read lane bounds concurrent query memory pools.
  let slot=tokio::select!{p=READ_SLOTS.get_or_init(||tokio::sync::Semaphore::new(4)).acquire()=>p.map_err(|_|"SESSION_FAILED".to_owned())?,_=read.token.notify.notified()=>return Err("CANCELLED".into())};
  work(window,u.inner().clone(),move|s|{
   let _slot=slot;
   let rev=unified::number(&expected)?;
   // Read a bounded snapshot using the existing project/revision authority.
   // The project mutex is held one page at a time; each page rechecks the revision.
   let mut pts=Vec::new();let mut after=0;
   loop{
    if read.token.flag.load(Ordering::Acquire){return Err("CANCELLED")}
    let p=s.with(handle,|store|store.query(layer,[-180.,-90.,180.,90.],after,200,rev).map_err(|e|if e==ovg_project_store::Error::Conflict{"STALE_REVISION"}else{"STORE_QUERY_FAILED"}))?;
    for r in p.rows{
     let g=ovg_spatial::parse_xy_wkb(&r.image.wkb,&ovg_spatial::ValidationLimits::default()).map_err(|_|"INVALID_GEOMETRY")?;
     let geo::Geometry::Point(point)=g.geometry else{return Err("POINT_LAYER_REQUIRED")};
     if pts.len()>=ovg_native_providers::analytics::MAX_POINTS{return Err("RESOURCE_LIMIT")}
     pts.push([point.x(),point.y()]);
    }
    match p.next{Some(n) if n>after=>after=n,Some(_)=>return Err("INVALID_CURSOR"),None=>break}
   }
   let report=ovg_native_accelerator_candidates::columnar::summarize_columnar(&pts,spatial,&read.token.flag)?;
   s.with(handle,|store|{
    if store.revision().map_err(|_|"STORE_QUERY_FAILED")?!=rev{return Err("STALE_REVISION")}
    Ok(())
   })?;
   if read.token.flag.load(Ordering::Acquire){return Err("CANCELLED")}
   serde_json::to_value(report).map_err(|_|"INVALID_REPORT")
  }).await
 }
 #[cfg(not(feature="native-analytics"))]{let _=(u,handle,layer,expected,spatial,request_id);trusted(&window)?;Err("NATIVE_ANALYTICS_NOT_LINKED".into())}
}

#[cfg(feature="native-ogr")]
fn raster_preview_file(path: &std::path::Path, band: usize) -> Result<Value, &'static str> {
    let raster = ovg_native_providers::ogr::raster_preview(path, band)?;
    let report = serde_json::to_value(&raster).map_err(|_| "INVALID_RASTER")?;
    #[cfg(feature="native-cubecl")]
    let report = {
        let mut report = report;
        // Keep the original raster values when display computation is unavailable.
        if let Ok(display) = ovg_native_accelerator_candidates::raster_compute::stretch_preview(&raster.values) {
            report["display_samples"] = serde_json::to_value(display.samples).map_err(|_| "INVALID_RASTER")?;
            report["display_compute"] = serde_json::json!(if display.used_gpu { "cubecl-wgpu" } else { "cpu" });
        }
        report
    };
    Ok(report)
}

#[cfg(all(test, windows, feature="native-cubecl"))]
mod raster_preview_tests {
    use super::raster_preview_file;
    use std::path::PathBuf;

    #[test]
    #[ignore = "requires a Windows GPU and the local QA GeoTIFF"]
    fn geotiff_preview_preserves_nodata_on_cubecl() {
        let input = PathBuf::from(std::env::var_os("OVG_TEST_GEOTIFF").expect("absolute QA GeoTIFF"));
        assert!(input.is_absolute());
        let report = raster_preview_file(&input, 1).unwrap();
        assert_eq!(report["epsg"], 4326);
        assert_eq!(report["display_compute"], "cubecl-wgpu");
        assert_eq!(report["values"], serde_json::json!([
            100.0, 101.0, 102.0, 103.0, 104.0, 105.0, 106.0, 107.0,
            108.0, 109.0, 110.0, 111.0, 112.0, 113.0, 114.0, null
        ]));
        let samples = report["display_samples"].as_array().unwrap();
        assert_eq!(samples.len(), 16);
        for (index, sample) in samples[..15].iter().enumerate() {
            let value = sample.as_f64().unwrap();
            let expected = index as f64 / 14.0;
            assert!((value - expected).abs() <= f64::from(f32::EPSILON));
        }
        assert!(samples[15].is_null());
    }
}

#[tauri::command]
pub async fn native_raster_preview(window:WebviewWindow,u:State<'_,Unified>,handle:Uuid,band:usize)->Reply<Option<Value>>{
 #[cfg(feature="native-ogr")]{
  let app=window.app_handle().clone();
  work(window,u.inner().clone(),move|s|{
   s.with(handle,|_|Ok(()))?;
   let Some(file)=app.dialog().file().add_filter("Local GeoTIFF",&["tif","tiff"]).blocking_pick_file() else{return Ok(None)};
   let p=file.into_path().map_err(|_|"INVALID_STORAGE")?;
   raster_preview_file(&p, band).map(Some)
  }).await
 }
 #[cfg(not(feature="native-ogr"))]{let _=(u,handle,band);trusted(&window)?;Err("NATIVE_OGR_NOT_LINKED".into())}
}

#[tauri::command]
pub async fn native_export_parquet(window:WebviewWindow,u:State<'_,Unified>,handle:Uuid,layer:Uuid,expected:String)->Reply<Option<u64>>{
 #[cfg(feature="native-ogr")]{
  let app=window.app_handle().clone();
  work(window,u.inner().clone(),move|s|{
   s.with(handle,|_|Ok(()))?;
   let Some(file)=app.dialog().file().add_filter("GeoParquet",&["parquet"]).set_file_name("layer.parquet").blocking_save_file() else{return Ok(None)};
   let p=file.into_path().map_err(|_|"INVALID_STORAGE")?;
   if p.extension().and_then(|x|x.to_str())!=Some("parquet"){return Err("UNSUPPORTED_FORMAT")}
   s.export_parquet(handle,layer,&p,unified::number(&expected)?).map(Some)
  }).await
 }
 #[cfg(not(feature="native-ogr"))]{let _=(u,handle,layer,expected);trusted(&window)?;Err("NATIVE_OGR_NOT_LINKED".into())}
}

#[tauri::command]
pub async fn native_import_ogr_stream(window:WebviewWindow,u:State<'_,Unified>,handle:Uuid,index:usize,name:String,expected:String,request_id:Uuid)->Reply<Option<Value>>{
 #[cfg(feature="native-ogr")]{
  trusted(&window)?;
  if index>=64||name.trim().is_empty()||name.len()>256{return Err("INVALID_LAYER".into())}
  let read=ReadPermit::acquire(request_id)?;
  let app=window.app_handle().clone();
  work(window,u.inner().clone(),move|s|{
   let Some(file)=app.dialog().file().add_filter("Stream SHP / FGB / GeoParquet",&["shp","fgb","parquet"]).blocking_pick_file() else{return Ok(None)};
   let path=file.into_path().map_err(|_|"INVALID_STORAGE")?;
   let r=s.import_ogr_stream(handle,&path,index,&name,unified::number(&expected)?,&read.token.flag)?;
   Ok(Some(serde_json::json!({"layer":r.layer,"revision":r.revision.to_string(),"count":r.count,"digest":r.digest})))
  }).await
 }
 #[cfg(not(feature="native-ogr"))]{let _=(u,handle,index,name,expected,request_id);trusted(&window)?;Err("NATIVE_OGR_NOT_LINKED".into())}
}
