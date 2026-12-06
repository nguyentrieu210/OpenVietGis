import type {AnalysisAlgorithm} from "../workbenches/features/platform/processing-request";
export type Capabilities = {protocol_version:number; standalone:boolean; managed:boolean; cloud:boolean; local_tiles:boolean; transform:boolean;local_edit:boolean;viewport:boolean;raster_archive:boolean;native_window:boolean;photo_sparse?:boolean;photo_dense?:boolean;photo_sparse_import?:boolean;photo_readiness?:boolean;photo_reference?:boolean;photo_quality_presets?:boolean;photo_quick_ortho?:boolean};
export type ViewState={lon:number;lat:number;zoom:number;bearing:number;pitch:number};
export type LayerStyle={color:string;opacity:number;size?:number;stroke?:string};
/** `view` is the Web `LayerView` style document (SPEC 088); old project files have none. */
export type ProjectLayer={id:string;visible:boolean;style:LayerStyle;view?:Record<string,unknown>};
export type Bookmark={name:string;view:ViewState};
export type ProjectState={version:1;revision:number;view:ViewState;active:string;layers:ProjectLayer[];bookmarks?:Bookmark[]};
export type AttributeField={name:string;kind:"text"|"integer"|"number"|"boolean";required:boolean;max_length:number|null;min:number|null;max:number|null};
/** `crs` is the layer storage CRS (SPEC 101; absent in files written before it, which are EPSG:4326). */
export type LayerInfo={id:string;name:string;source_epsg:number|null;source_table:string|null;crs?:number;provenance?:Record<string,unknown>};
export type Project = {id:string};
// Pure-Rust vector exchange; "zip" is a Shapefile archive.
export type VectorFileFormat="zip"|"kml"|"kmz"|"csv"|"fgb"|"parquet"|"dxf";
export type Opened = {id:string; handle:string};
export type Poll = {status:"pending"} | {status:"complete";xy:number[]};
export type AssetInfo={id:string;kind:"cad"|"las"|"laz"|"copc"|"glb";count:number;epsg:number|null};
export type Attributes = Record<string,unknown>;
export type FeatureRow = {fid:string;id:string;revision:string;attributes:Attributes};
/** `native`: the stored geometry of a layer kept in another CRS (SPEC 101). */
export type FeatureRecord = {id:string;revision:string;attributes:Attributes;geometry:unknown;fields?:AttributeField[]|null;native?:{crs:number;geometry:unknown}};
export type Viewport = {generation:string;data:GeoJSON.FeatureCollection;truncated:boolean};
export type EditInput = {command:string;id:string;revision:string;kind:"point"|"line"|"polygon"|null;xy:number[];attributes:Attributes};
type Unlisten = () => void;
type Host = {core:{invoke:<T>(command:string,args?:Record<string,unknown>)=>Promise<T>};event?:{listen:<T>(event:string,fn:(event:{payload:T})=>void)=>Promise<Unlisten>}};
function host():Host {
  const h=(window as unknown as {__TAURI__?:Host}).__TAURI__;
  if(!h?.core?.invoke)throw new Error("DESKTOP_HOST_REQUIRED");
  return h;
}
// Deliberately not a general invoke facade. All exposed calls are typed and bounded by Rust.
export type PhotoGcpDraft={version:1;model_sha256:string;epsg:string;datum:string;threshold:string;marks:{id:string;role:"control"|"checkpoint";target:[number|null,number|null,number|null];sigma_m:number|null;images:{view_id:number;pixel:[number,number];sigma_px:number}[]}[]};
export type PhotoCamera={id:number;name:string;width:number;height:number};
// SPEC 100: a dense product comes from a GCP alignment or a "Tối ưu camera" run (optimized_id, its georef.json digest and the cloud origin).
export type PhotoProduct={job_id:string;alignment_id:string|null;optimized_id?:string|null;georef_sha256?:string|null;cloud_offset?:[number,number,number]|null;cameras_sha256?:string|null;model_sha256:string;epsg:number;vertical_datum:string;grid:PhotoDenseGrid;cloud_sha256:string;cloud_bytes:number;points:number;dsm_sha256:string};
export type PhotoCloudPreview={frame:string;points:[number,number,number,number,number,number][];total:number};
export type PhotoDenseGrid={origin_x:number;origin_y:number;gsd:number;width:number;height:number;min_coverage:number};
export type PhotoCheckpointResidual={id:string;delta_m:[number,number,number];distance_m:number};
export type PhotoAlignmentReceipt={job_id:string;sparse_id:string;model_sha256:string;epsg:number;vertical_datum:string;control_count:number;check_count:number;xy_rmse:number;z_rmse:number;max_3d:number;rejected_controls:string[];checkpoint_residuals?:PhotoCheckpointResidual[]};
export type PhotoSparseProgress={phase:number;completed:number;total:number};
export type PhotoSparseReceipt={job_id:string;input_sha256:string;model_sha256:string;registered:number;total:number};
export type PhotoInventory={count:number;bytes:number;pixels:number;gps_count:number;metadata_errors:number;non_default_orientation:number;min_width:number;max_width:number;min_height:number;max_height:number};
export type PhotoDataset={count:number;bytes:number;manifest_sha256:string;referenced?:boolean;inventory?:PhotoInventory};
export type PhotoQuality='quick'|'fast'|'balanced'|'high'|'highest';
export type PhotoReadiness={available_memory_bytes:number;free_disk_bytes:number;required_memory_bytes:number;required_disk_bytes:number|null;can_align:boolean;reason:string|null;quality?:PhotoQuality;max_image_side?:number;keypoints?:number;threads?:number;gps_neighbors?:number};
export type PhotoProgress={phase?:number;completed:number;copied:number;total_files:number;total_bytes:number};
export type PhotoRenderProgress={completed_tiles:number;total_tiles:number;cancelling:boolean};
export type PhotoQuickReceipt={version:number;input_sha256:string;model_sha256:string;epsg:number;gps_cameras:number;fit_cameras:number;gps_xy_fit_rmse_m:number;gps_z_fit_rmse_m:number;sparse_points:number;origin_x:number;origin_y:number;gsd:number;width:number;height:number;dem_covered:number;ortho_covered:number;pixels:number;tiles:number;revision:number;written_bytes:number;ortho_sha256:string;dem_sha256:string;vertical_datum:string;method:string;source_mode?:string;original_width?:number;original_height?:number;decoded_width?:number;decoded_height?:number;images_used?:number;estimated_native_gsd?:number};
export type PhotoRenderReceipt={job_id:string;result:{revision:number;tiles:number;pixels:number;covered:number;written_bytes:number;epsg:number};quick?:PhotoQuickReceipt};
export type PhotoOverview={width:number;height:number;corners:[[number,number],[number,number],[number,number],[number,number]];rgba:Uint8ClampedArray};
// SPEC 099 ReportModel (schema openvietgis.photo.report.v1); null = stage not run or value not recorded.
export type PhotoRmse={x:number|null;y:number|null;z:number|null;xy:number|null;total:number|null};
export type PhotoReportModel={schema:string;created_utc:string;sparse_id:string;input_sha256:string;model_sha256:string;optimized_id?:string|null;
 summary:{images_total:number;images_aligned:number;images_with_gps:number;flying_altitude_m:number|null;gsd_m:number|null;coverage_area_m2:number|null};
 cameras:{id:number;model:string;width:number;height:number;images:number|null;params:{name:string;value:number;sigma:number|null}[]}[];
 camera_locations:{source:string;compared:number;rmse_m:PhotoRmse;errors:{image:string;position:[number,number,number];delta_m:[number,number];dz_m:number|null}[]}|null;
 control:{alignment_id:string;marks:{id:string;role:string;target:[number,number,number];sigma_m:number;images:number}[];rejected_controls:string[];control_residuals:PhotoCheckpointResidual[]|null;control_rmse_m:PhotoRmse|null;check_count:number;check_xy_rmse_m:number;check_z_rmse_m:number;check_max_3d_m:number;check_residuals:PhotoCheckpointResidual[]|null;check_rmse_m:PhotoRmse|null}|null;
 tie_points:{points:number;observations:number;per_point:number;per_image:number;reprojection_mean_px:number;reprojection_rms_px:number;reprojection_max_px:number;bundle_rmse_px:number|null};
 parameters:{stage:string;name:string;value:string}[];timings:{stage:string;seconds:number}[]|null;
 crs:{epsg:number;name:string;vertical_datum:string;geoid:string|null}|null;
 products:{id:string;kind:string;epsg:number|null;vertical_datum:string;gsd_m:number|null;size_px:[number,number]|null;extent:[number,number,number,number]|null;points:number|null;bytes:number|null}[]|null;
 mesh:{vertices:number;faces:number;texture_px:[number,number]|null}|null;
 overlap:{frame:string;origin:[number,number];cell:number;width:number;height:number;counts:number[];cameras:[number,number][]}};
export type PhotoModelArtifact={path:string;bytes:number;sha256:string};
export type PhotoModelReceipt={version:1;job_id:string;product_id:string;parent_model:string|null;surface:"height_field";epsg:number;vertical_datum:string;origin:[number,number,number];target_faces:number;triangles:number;vertices:number;dsm_step:number;holes_filled_cells:number;max_quadric_error_m:number;mapping:{min_x:number;max_y:number;texel_m:number;width:number;height:number};texture_mm_per_px:number;texels_inside:number;texels_covered:number;views_used:number;views_total:number;scene:{anchor:[number,number,number];triangles:number;sha256:string}|null;tiles:number;mesh_sha256:string;files:PhotoModelArtifact[]};
export type PhotoModelProgress={stage:number;completed:number;total:number};
export type PhotoProductOptions={dsm_gsd:number;ortho_gsd:number|null;dtm:boolean;contour_interval_m:number|null;las:boolean;ply:boolean};
export type PhotoProductFile={kind:string;file:string;bytes:number;sha256:string;gsd?:number;width?:number;height?:number;extent:[number,number,number,number];coverage?:number;points?:number;features?:number};
export type PhotoProductRun={job_id:string;product_id:string;manifest:{version:number;epsg:number;vertical_datum:string;crs_wkt:string;options:PhotoProductOptions;products:PhotoProductFile[];contours_geojson:boolean;optimized?:{id:string;georef_sha256:string}}};
export type DisplayKey={x:number;y:number;width:number;height:number};
export type WorkspaceDisplay={key:DisplayKey;name:string;scale:number;current:boolean};
export type DetachedPayload={title:string;project:string;mode:string;status:string};
export type LocalPluginManifest={extension_key:string;version:string;api_compatibility:string;display_name:string;description:string;permissions:string[];commands:{id:string;label:string;required_permission:string}[];capabilities:string[]};
export type ConnectedStatus={managed:boolean;cloud:boolean;reason:string;standalone_fallback:boolean;plugin_catalog:string;managed_candidate?:{isolated_sqlcipher:boolean;pkce_candidate:boolean;sync_coordinator:boolean;network_transport:boolean;os_keystore:boolean;identity_routes:boolean;real_two_client:boolean}};
export const localPlugins={
 catalog:()=>host().core.invoke<LocalPluginManifest[]>("desktop_plugin_catalog"),
 status:()=>host().core.invoke<ConnectedStatus>("desktop_connected_status"),
 manifest:(handle:string)=>host().core.invoke<LocalPluginManifest>("desktop_plugin_manifest",{handle}),
 run:(handle:string,expected:string,key:string,version:string,command:string,consent:boolean)=>host().core.invoke<{revision:string;data:unknown}>("desktop_plugin_run",{handle,expected,key,version,command,consent}),
};
export const desktop={
  photoXYZ:async(handle:string,id:string,z:number,x:number,y:number,signal:AbortSignal):Promise<Uint8ClampedArray>=>{
    if(![z,x,y].every(Number.isSafeInteger)||z<0||z>24||x<0||y<0||x>=2**z||y>=2**z)throw Error("INVALID_TILE");
    if(signal.aborted)throw new DOMException("Aborted","AbortError");
    const requestId=crypto.randomUUID();
    const cancel=()=>{void host().core.invoke<void>("desktop_cancel_resource",{requestId}).catch(()=>{})};
    signal.addEventListener("abort",cancel,{once:true});
    try{
      const raw=await host().core.invoke<ArrayBuffer|number[]>("desktop_photo_xyz",{handle,id,z,x,y,requestId});
      if(signal.aborted)throw new DOMException("Aborted","AbortError");
      const b=raw instanceof ArrayBuffer?new Uint8ClampedArray(raw):Uint8ClampedArray.from(raw);
      if(b.length!==262144)throw Error("INVALID_TILE");
      return b;
    }finally{signal.removeEventListener("abort",cancel)}
  },
  photoOverview:async(handle:string,id:string,signal:AbortSignal):Promise<PhotoOverview>=>{
    const requestId=crypto.randomUUID();
    if(signal.aborted)throw new DOMException("Aborted","AbortError");
    const cancel=()=>{void host().core.invoke<void>("desktop_cancel_resource",{requestId}).catch(()=>{})};
    signal.addEventListener("abort",cancel,{once:true});
    try{
      const raw=await host().core.invoke<ArrayBuffer|number[]>("desktop_photo_overview",{handle,id,requestId});
      if(signal.aborted)throw new DOMException("Aborted","AbortError");
      const b=raw instanceof ArrayBuffer?new Uint8Array(raw):Uint8Array.from(raw);
      if(b.length<4||b.length>4+2048+4194304)throw Error("INVALID_PREVIEW");
      const n=new DataView(b.buffer,b.byteOffset,b.byteLength).getUint32(0,true);
      if(n===0||n>2048||n+4>b.length)throw Error("INVALID_PREVIEW");
      const m=JSON.parse(new TextDecoder("utf-8",{fatal:true}).decode(b.subarray(4,4+n))) as Omit<PhotoOverview,"rgba">;
      if(!Number.isInteger(m.width)||!Number.isInteger(m.height)||m.width<1||m.height<1||m.width>1024||m.height>1024||
        !Array.isArray(m.corners)||m.corners.length!==4||m.corners.some(p=>!Array.isArray(p)||p.length!==2||!p.every(Number.isFinite)||Math.abs(p[0])>180||Math.abs(p[1])>84)||
        b.length-4-n!==4*m.width*m.height)throw Error("INVALID_PREVIEW");
      return {...m,rgba:new Uint8ClampedArray(b.subarray(4+n))};
    }finally{signal.removeEventListener("abort",cancel)}
  },
  photoRenderPrepared:(handle:string,id:string)=>host().core.invoke<PhotoRenderReceipt|null>("desktop_photo_render_prepared",{handle,id}),
  photoQuickOrtho:(handle:string,id:string,sparseId:string,gsd=0,originalResolution=false)=>host().core.invoke<PhotoRenderReceipt>("desktop_photo_quick_ortho",{handle,id,sparseId,gsd,originalResolution}),
  photoQuickStatus:(handle:string,id:string)=>host().core.invoke<PhotoSparseProgress|null>("desktop_photo_quick_status",{handle,id}),
  photoExportQuick:(handle:string,id:string,previewId:string)=>host().core.invoke<string|null>("desktop_photo_export_quick",{handle,id,previewId}),
  photoRenderStatus:(handle:string,id:string)=>host().core.invoke<PhotoRenderProgress|null>("desktop_photo_render_status",{handle,id}),
  photoPreviews:(handle:string)=>host().core.invoke<PhotoRenderReceipt[]>("desktop_photo_previews",{handle}),
  photoDataset:(handle:string)=>host().core.invoke<PhotoDataset|null>("desktop_photo_dataset",{handle}),
  photoReadiness:(handle:string,quality?:PhotoQuality)=>host().core.invoke<PhotoReadiness|null>("desktop_photo_readiness",{handle,...(quality?{quality}:{})}),
  photoGcpDraft:(handle:string,sparseId:string)=>host().core.invoke<PhotoGcpDraft|null>("desktop_photo_gcp_draft",{handle,sparseId}),
  photoSaveGcpDraft:(handle:string,sparseId:string,draft:PhotoGcpDraft)=>host().core.invoke<void>("desktop_photo_save_gcp_draft",{handle,sparseId,draft}),
  photoCameras:(handle:string,sparseId:string)=>host().core.invoke<PhotoCamera[]>("desktop_photo_cameras",{handle,sparseId}),
  photoCameraImage:async(handle:string,sparseId:string,viewId:number)=>{const b=await host().core.invoke<ArrayBuffer|number[]>("desktop_photo_camera_image",{handle,sparseId,viewId});return b instanceof ArrayBuffer?new Uint8Array(b):Uint8Array.from(b);},
  photoProducts:(handle:string)=>host().core.invoke<PhotoProduct[]>("desktop_photo_products",{handle}),
  photoReport:(handle:string,id:string,sparseId:string,alignmentId:string|null,productId:string|null,optimizedId:string|null,pdf:boolean)=>host().core.invoke<PhotoReportModel|null>("desktop_photo_report",{handle,id,sparseId,alignmentId,productId,optimizedId,pdf}),
  photoExportProducts:(handle:string,id:string,productId:string,dtm:boolean,tiles=false)=>host().core.invoke<string|null>("desktop_photo_export_products",{handle,id,productId,dtm,tiles}),
  photoTerrainScene:async(handle:string,productId:string)=>{const b=await host().core.invoke<ArrayBuffer|number[]>("desktop_photo_terrain_scene",{handle,productId});return b instanceof ArrayBuffer?b:Uint8Array.from(b).buffer;},
  photoCloudPreview:(handle:string,productId:string)=>host().core.invoke<PhotoCloudPreview>("desktop_photo_cloud_preview",{handle,productId}),
  photoAlignments:(handle:string)=>host().core.invoke<PhotoAlignmentReceipt[]>("desktop_photo_alignments",{handle}),
  // SPEC 100: exactly one of alignmentId (GCP) and optimizedId ("Tối ưu camera" run).
  photoDense:(handle:string,id:string,alignmentId:string|null,optimizedId:string|null,grid:PhotoDenseGrid)=>host().core.invoke<PhotoRenderReceipt>("desktop_photo_dense",{handle,id,alignmentId,optimizedId,grid}),
  photoDenseStatus:(handle:string,id:string)=>host().core.invoke<PhotoSparseProgress|null>("desktop_photo_dense_status",{handle,id}),
  photoSparseList:(handle:string)=>host().core.invoke<PhotoSparseReceipt[]>("desktop_photo_sparse_list",{handle}),
  photoAlign:(handle:string,id:string,sparseId:string)=>host().core.invoke<PhotoAlignmentReceipt|null>("desktop_photo_align",{handle,id,sparseId}),
  photoSparse:(handle:string,id:string,ordered:boolean,quality?:PhotoQuality)=>host().core.invoke<PhotoSparseReceipt>("desktop_photo_sparse",{handle,id,ordered,...(quality?{quality}:{})}),
  photoImportSparse:(handle:string,id:string)=>host().core.invoke<PhotoSparseReceipt|null>("desktop_photo_import_sparse",{handle,id}),
  photoSparseStatus:(handle:string,id:string)=>host().core.invoke<PhotoSparseProgress|null>("desktop_photo_sparse_status",{handle,id}),
  photoStage:(handle:string,id:string)=>host().core.invoke<PhotoDataset|null>("desktop_photo_stage",{handle,id}),
  photoStatus:(handle:string,id:string)=>host().core.invoke<PhotoProgress|null>("desktop_photo_status",{handle,id}),
  photoCancel:(handle:string,id:string)=>host().core.invoke<void>("desktop_photo_cancel",{handle,id}),
  photoInspect:(handle:string)=>host().core.invoke<PhotoInventory|null>("desktop_photo_inspect",{handle}),
  photoModelBuild:(handle:string,id:string,productId:string,faces:number,atlas:4096|8192)=>host().core.invoke<PhotoModelReceipt>("desktop_photo_model_build",{handle,id,productId,faces,atlas}),
  photoModelDecimate:(handle:string,id:string,modelId:string,faces:number)=>host().core.invoke<PhotoModelReceipt>("desktop_photo_model_decimate",{handle,id,modelId,faces}),
  photoModelStatus:(handle:string,id:string)=>host().core.invoke<PhotoModelProgress|null>("desktop_photo_model_status",{handle,id}),
  photoModelCancel:(handle:string,id:string)=>host().core.invoke<void>("desktop_photo_model_cancel",{handle,id}),
  photoModels:(handle:string)=>host().core.invoke<PhotoModelReceipt[]>("desktop_photo_models",{handle}),
  photoModelDelete:(handle:string,modelId:string)=>host().core.invoke<void>("desktop_photo_model_delete",{handle,modelId}),
  photoModelScene:async(handle:string,modelId:string)=>{const b=await host().core.invoke<ArrayBuffer|number[]>("desktop_photo_model_scene",{handle,modelId});return b instanceof ArrayBuffer?b:Uint8Array.from(b).buffer;},
  photoModelExport:(handle:string,id:string,modelId:string)=>host().core.invoke<string|null>("desktop_photo_model_export",{handle,id,modelId}),
  displays:()=>host().core.invoke<WorkspaceDisplay[]>("desktop_displays"),
  moveDisplay:(target:DisplayKey)=>host().core.invoke<void>("desktop_move_display",{target}),
  openDetached:(payload:DetachedPayload)=>host().core.invoke<string>("desktop_open_detached",{payload}),
  detachedSnapshot:()=>host().core.invoke<DetachedPayload>("desktop_detached_snapshot"),
  updateDetached:(label:string,payload:DetachedPayload)=>host().core.invoke<boolean>("desktop_update_detached",{label,payload}),
  closeDetached:()=>host().core.invoke<void>("desktop_close_detached"),
  capabilities:()=>host().core.invoke<Capabilities>("desktop_capabilities"),
  providers:()=>host().core.invoke<{id:string;format:string;modes:string[];profile:string;candidate:boolean}[]>("desktop_providers"),
  integrity:(handle:string)=>host().core.invoke<Record<string,unknown>>("desktop_integrity",{handle}),
  directOpen:(handle:string)=>host().core.invoke<{id:string;layers:{table:string;column:string;epsg:number;z:number;m:number}[]}|null>("desktop_direct_open",{handle}),
  directPage:(handle:string,grant:string,table:string,bbox:[number,number,number,number],after="")=>host().core.invoke<{data:GeoJSON.FeatureCollection;next:string|null}>("desktop_direct_page",{handle,grant,table,bbox,after}),
  directClose:(handle:string,grant:string)=>host().core.invoke<void>("desktop_direct_close",{handle,grant}),
  projectState:(handle:string)=>host().core.invoke<ProjectState>("desktop_project_state",{handle}),
  saveProjectState:(handle:string,state:ProjectState)=>host().core.invoke<ProjectState>("desktop_save_project_state",{handle,state,expected:state.revision}),
  attributeSchema:(handle:string)=>host().core.invoke<AttributeField[]|null>("desktop_attribute_schema",{handle}),
  setSchema:(handle:string,fields:AttributeField[],confirmed:boolean)=>host().core.invoke<void>("desktop_set_schema",{handle,fields,confirmed}),
  listLayers:(handle:string)=>host().core.invoke<LayerInfo[]>("desktop_list_layers",{handle}),
  createLayer:(handle:string,name:string,grant:string|null=null,table:string|null=null,preserveSchema?:boolean)=>host().core.invoke<LayerInfo>("desktop_create_layer",{handle,name,grant,table,...(preserveSchema===undefined?{}:{preserveSchema})}),
  openLayer:(handle:string,layer:string)=>host().core.invoke<Opened>("desktop_open_layer",{handle,layer}),
  renameLayer:(handle:string,layer:string,name:string)=>host().core.invoke<LayerInfo>("desktop_rename_layer",{handle,layer,name}),
  /** Moves a closed layer aside; `restoreDeletedLayer` brings back the latest one. */
  deleteLayer:(handle:string,layer:string,confirmed:boolean)=>host().core.invoke<void>("desktop_delete_layer",{handle,layer,confirmed}),
  restoreDeletedLayer:(handle:string)=>host().core.invoke<LayerInfo|null>("desktop_restore_deleted_layer",{handle}),
  list:()=>host().core.invoke<Project[]>("desktop_list"),
  exportUnifiedCandidate:(handle:string)=>host().core.invoke<{layer:string;live:number;tombstones:number;journal:number;history:number;sha256:string}[]|null>("desktop_export_unified_candidate",{handle}),
  backupProject:(handle:string)=>host().core.invoke<boolean>("desktop_backup_project",{handle}),
  restoreProject:()=>host().core.invoke<Project|null>("desktop_restore_project"),
  restoreSnapshot:()=>host().core.invoke<Project|null>("desktop_restore_snapshot"),
  create:()=>host().core.invoke<Project>("desktop_create"),
  open:(id:string)=>host().core.invoke<Opened>("desktop_open",{id}),
  close:(handle:string)=>host().core.invoke<void>("desktop_close",{handle}),
  transform:(handle:string,source:number,target:number,xy:number[])=>{
    if(!xy.length||xy.length>8192||xy.length%2||xy.some(v=>!Number.isFinite(v)))throw new Error("INVALID_BATCH");
    return host().core.invoke<string>("desktop_start_transform",{handle,source,target,xy});
  },
  poll:(handle:string,id:string)=>host().core.invoke<Poll>("desktop_poll",{handle,id}),
  cancel:(handle:string,id:string)=>host().core.invoke<void>("desktop_cancel",{handle,id}),
  /** `fields` (≤16) names scalar attributes styling and labels need; omitted, features carry no properties. */
  viewport:async(handle:string,bbox:[number,number,number,number],fields:string[]=[]):Promise<Viewport>=>{
    const raw=await host().core.invoke<ArrayBuffer|number[]>("desktop_viewport",{handle,bbox,...(fields.length?{fields}:{})});
    const bytes=raw instanceof ArrayBuffer?new Uint8Array(raw):new Uint8Array(raw);
    if(bytes.byteLength>2*1024*1024)throw new Error("RESOURCE_LIMIT");
    const v=JSON.parse(new TextDecoder("utf-8",{fatal:true}).decode(bytes)) as Viewport;
    if(v.data?.type!=="FeatureCollection"||!Array.isArray(v.data.features)||v.data.features.length>512||typeof v.generation!=="string"||typeof v.truncated!=="boolean")throw new Error("INVALID_VIEWPORT");
    return v;
  },
  attributes:(handle:string,after="0",limit=100,contains="")=>host().core.invoke<{generation:string;rows:FeatureRow[];next:string|null}>("desktop_attributes",{handle,after,limit,contains}),
  feature:(handle:string,id:string)=>host().core.invoke<FeatureRecord>("desktop_feature",{handle,id}),
  edit:(handle:string,edit:EditInput)=>host().core.invoke<void>("desktop_edit",{handle,edit}),
  reshape:(handle:string,id:string,revision:string,geometry:unknown)=>host().core.invoke<void>("desktop_reshape",{handle,id,revision,geometry}),
  updateFeature:(handle:string,id:string,revision:string,geometry:unknown,attributes:Attributes)=>host().core.invoke<void>("desktop_update_feature",{handle,id,revision,geometry,attributes}),
  updateAttributes:(handle:string,id:string,revision:string,attributes:Attributes)=>host().core.invoke<void>("desktop_update_attributes",{handle,id,revision,attributes}),
  /** Field calculator and join writes: ≤2000 rows, checked against their revisions first; each 32-row chunk is one undo step. */
  updateAttributesBatch:(handle:string,rows:{id:string;revision:string;attributes:Attributes}[])=>host().core.invoke<number>("desktop_update_attributes_batch",{handle,rows}),
  /** Splits a line at inner vertex `index`; returns the new feature ID. */
  splitFeature:(handle:string,id:string,revision:string,index:number)=>host().core.invoke<string>("desktop_split_feature",{handle,id,revision,index}),
  /** Joins line `b` onto line `a` at a shared endpoint; `a` survives and attributes must be equal. */
  mergeFeatures:(handle:string,a:string,aRevision:string,b:string,bRevision:string)=>host().core.invoke<void>("desktop_merge_features",{handle,a,aRevision,b,bRevision}),
  history:(handle:string,redo:boolean)=>host().core.invoke<boolean>("desktop_history",{handle,redo}),
  checkpoint:(handle:string)=>host().core.invoke<void>("desktop_checkpoint",{handle}),
  generation:(handle:string)=>host().core.invoke<string>("desktop_generation",{handle}),
  inspectGPKG:(handle:string)=>host().core.invoke<{id:string;layers:{table:string;column:string;epsg:number;z:number;m:number}[]}|null>("desktop_inspect_gpkg",{handle}),
  importLayer:(handle:string,grant:string,table:string)=>host().core.invoke<number>("desktop_import_layer",{handle,grant,table}),
  importGPKG:(handle:string)=>host().core.invoke<number|null>("desktop_import_gpkg",{handle}),
  importCSV:(handle:string,options:{x:string;y:string;epsg:number;delimiter:","|";"|"tab"})=>host().core.invoke<number|null>("desktop_import_csv",{handle,options}),
  compactLayer:(handle:string)=>host().core.invoke<boolean>("desktop_compact_layer",{handle}),
  // Shared registry algorithms on open GeoPackage project layers; handle is the project root.
  processingRegistry:()=>host().core.invoke<ProcessingCapability[]>("desktop_processing_registry"),
  process:(handle:string,request:ProcessingRequest,publish:boolean,requestId:string)=>host().core.invoke<Omit<ProcessingResult,"revision">>("desktop_process",{handle,request,publish,requestId}),
  onProcessingProgress:(fn:(progress:ProcessingProgress)=>void)=>host().event?.listen<ProcessingProgress>("desktop-processing-progress",e=>fn(e.payload))??Promise.resolve(()=>{}),
  importGeoJSON:(handle:string)=>host().core.invoke<number|null>("desktop_import_geojson",{handle}),
  exportFile:(handle:string,format:"geojson"|"gpkg"|"gpkg_layer"|"shp")=>host().core.invoke<boolean>("desktop_export",{handle,format}),
  exportLayoutPdf:(handle:string,layers:[string,string][],jpeg:number[])=>host().core.invoke<boolean>("desktop_export_layout_pdf",{handle,layers,jpeg}),
  openAsset:(handle:string,kind:"cad"|"las"|"laz"|"copc"|"glb",epsg:number|null)=>host().core.invoke<AssetInfo|null>("desktop_open_asset",{handle,kind,epsg}),
  cadViewport:async(handle:string,id:string,bbox:[number,number,number,number]):Promise<GeoJSON.FeatureCollection>=>{
    const raw=await host().core.invoke<ArrayBuffer|number[]>("desktop_cad_viewport",{handle,id,bbox});
    const b=raw instanceof ArrayBuffer?new Uint8Array(raw):Uint8Array.from(raw);
    if(b.byteLength>2*1024*1024)throw Error("RESOURCE_LIMIT");
    const v=JSON.parse(new TextDecoder("utf-8",{fatal:true}).decode(b)) as GeoJSON.FeatureCollection;
    if(v.type!=="FeatureCollection"||!Array.isArray(v.features)||v.features.length>512)throw Error("INVALID_VIEWPORT");
    return v;
  },
  copcQuery:async(handle:string,id:string,bounds:[number,number,number,number,number,number],level:number)=>{
    const raw=await host().core.invoke<ArrayBuffer|number[]>("desktop_copc_query",{handle,id,bounds,level});
    const b=raw instanceof ArrayBuffer?raw:Uint8Array.from(raw).buffer;
    if(b.byteLength>2048*24||b.byteLength%24)throw Error("INVALID_POINT_CHUNK");
    return b;
  },
  closeAsset:(handle:string,id:string)=>host().core.invoke<void>("desktop_close_asset",{handle,id}),
  openRaster:(handle:string)=>host().core.invoke<{id:string;attribution:string}|null>("desktop_open_raster",{handle}),
  closeRaster:(handle:string)=>host().core.invoke<void>("desktop_close_raster",{handle}),
  resource:async(uri:string,signal?:AbortSignal):Promise<ArrayBuffer>=>{
    if(uri.length>512||!uri.startsWith("ovg://v1/"))throw Error("INVALID_RESOURCE");
    if(signal?.aborted)throw new DOMException("Aborted","AbortError");
    const requestId=crypto.randomUUID();
    const cancel=()=>{void host().core.invoke<void>("desktop_cancel_resource",{requestId}).catch(()=>{})};
    signal?.addEventListener("abort",cancel,{once:true});
    let raw:ArrayBuffer|number[];
    try{raw=await host().core.invoke<ArrayBuffer|number[]>("desktop_resource",{uri,requestId});}
    finally{signal?.removeEventListener("abort",cancel)}
    if(signal?.aborted)throw new DOMException("Aborted","AbortError");
    const b=raw instanceof ArrayBuffer?raw:Uint8Array.from(raw).buffer;
    if(b.byteLength>4*1024*1024)throw Error("RESOURCE_LIMIT");
    return b;
  },
  menu:(fn:(id:string)=>void)=>host().event?.listen<string>("desktop-menu",e=>fn(e.payload))??Promise.resolve(()=>{}),
  photoBuildProducts:(handle:string,id:string,productId:string,options:PhotoProductOptions,laz:boolean)=>host().core.invoke<PhotoProductRun>("desktop_photo_build_products",{handle,id,productId,options,laz}),
  photoProductsStatus:(handle:string,id:string)=>host().core.invoke<PhotoSparseProgress|null>("desktop_photo_products_status",{handle,id}),
  photoProductRuns:(handle:string)=>host().core.invoke<PhotoProductRun[]>("desktop_photo_product_runs",{handle}),
  photoExportRun:(handle:string,id:string,runId:string)=>host().core.invoke<string|null>("desktop_photo_export_run",{handle,id,runId}),
  photoAddContours:(handle:string,runId:string)=>host().core.invoke<LayerInfo>("desktop_photo_add_contours",{handle,runId}),
  photoDeleteRun:(handle:string,id:string,runId:string)=>host().core.invoke<void>("desktop_photo_delete_run",{handle,id,runId}),
};

export type UnifiedFilter={op:"exists";field:string}|{op:"eq";field:string;value:unknown}|{op:"contains";field:string;text:string}|{op:"number_range";field:string;min:number;max:number};
export type UnifiedPlan={layer:string;bbox:[number,number,number,number];filters:UnifiedFilter[];relation:{relation:string;source:string}|null};
export type UnifiedCursor={revision:string;plan_digest:string;after:string};
export type UnifiedCatalog={revision:string;layers:{id:string;name:string;fields:AttributeField[]|null}[];relations:{id:string;source:string;target:string;kind:string}[]};
export type UnifiedEdit={layer:string;feature:string;expected:string;geometry:GeoJSON.Geometry|null;attributes:Attributes};
export type UnifiedLink={relation:string;source:string;target:string;add:boolean};
export type UnifiedBatch={operation:string;expected_project:string;edits:UnifiedEdit[];links:UnifiedLink[]};
export type NativeProviderStatus={ogr_linked:boolean;analytics_linked:boolean;analytics_provider?:"datafusion"|"unavailable";mlt_candidate_linked?:boolean;gpu_preview_linked?:boolean;cubecl_linked?:boolean;plugin_sandbox_linked?:boolean;qualification:string;spatial:string;parquet:string};
export const nativeProviders={
 importOGRStream:(handle:string,index:number,name:string,expected:string,requestId:string)=>host().core.invoke<{layer:string;revision:string;count:number;digest:string}|null>("native_import_ogr_stream",{handle,index,name,expected,requestId}),
 cancel:(requestId:string)=>host().core.invoke<void>("desktop_cancel_resource",{requestId}),
 status:()=>host().core.invoke<NativeProviderStatus>("native_provider_status"),
 importOGR:(handle:string,layer:string,index:number,expected:string)=>host().core.invoke<{revision:string}|null>("native_import_ogr",{handle,layer,index,expected}),
 transform:(handle:string,source:number,target:number,xy:[number,number][])=>host().core.invoke<[number,number][]>("native_proj",{handle,source,target,xy}),
 pointSummary:(handle:string,layer:string,expected:string,spatial:boolean,requestId:string)=>host().core.invoke<Record<string,unknown>>("native_point_summary",{handle,layer,expected,spatial,requestId}),
 rasterPreview:(handle:string,band:number)=>host().core.invoke<{width:number;height:number;bands:number;epsg:number|null;geotransform:number[];sample_width:number;sample_height:number;values:(number|null)[];display_samples?:(number|null)[];display_compute?:string}|null>("native_raster_preview",{handle,band})
};
export type ProcessingRef={layer:string;feature:string};
export type ProcessingOp="buffer"|"clip"|"union"|"intersect"|"dissolve"|"spatial_join"|"difference"|"intersection"|"reproject"|AnalysisAlgorithm;
/** `parameters` carries SPEC 089/095 registry parameters; the GeoPackage host re-validates them. */
/** `layer`: Reproject only, every feature of that layer instead of set A (SPEC 101 FR-009). */
export type ProcessingRequest={operation:ProcessingOp;left:ProcessingRef[];right:ProcessingRef[];distance:number|null;name:string;field?:string;parameters?:Record<string,number|string>;layer?:string};
export type ProcessingProgress={request_id:string;done:number;total:number};
export type ProcessingCapability={id:string;enabled:boolean;name?:string;input?:string;coordinate_model?:string;reason?:string;max_features?:number;parameters_schema?:Record<string,unknown>};
export type ProcessingResult={revision:string;count:number;layer?:string;data?:GeoJSON.FeatureCollection};
export const unified={
 exportLayoutPdf:(handle:string,expected:string,jpeg:number[])=>host().core.invoke<boolean>("unified_export_layout_pdf",{handle,expected,jpeg}),
 exportLayout:(handle:string,expected:string,png:number[])=>host().core.invoke<boolean>("unified_export_layout",{handle,expected,png}),
 processingRegistry:(handle:string)=>host().core.invoke<ProcessingCapability[]>("unified_processing_registry",{handle}),
 process:(handle:string,expected:string,request:ProcessingRequest,publish:boolean,requestId:string)=>host().core.invoke<ProcessingResult>("unified_process",{handle,expected,request,publish,requestId}),
 snapCandidates:(handle:string,expected:string,layers:string[],bbox:[number,number,number,number],exclude:ProcessingRef|null)=>host().core.invoke<{revision:string;rows:{layer:string;feature:string;geometry:GeoJSON.Geometry}[]}>("unified_snap_candidates",{handle,expected,layers,bbox,exclude}),

 portableTransform:(handle:string,expected:string,source:number,target:number,xy:[number,number][])=>host().core.invoke<{coordinates:[number,number][];operation:string;source:number;target:number}>("unified_portable_transform",{handle,expected,source,target,xy}),
 feature:(handle:string,layer:string,feature:string,expected:string)=>host().core.invoke<GeoJSON.Feature>("unified_feature",{handle,layer,feature,expected}),
 importGeoJSON:(handle:string,layer:string,expected:string)=>host().core.invoke<{revision:string}|null>("unified_import_geojson",{handle,layer,expected}),
 exportGeoJSON:(handle:string,layer:string,expected:string)=>host().core.invoke<number|null>("unified_export_geojson",{handle,layer,expected}),
 importFile:(handle:string,name:string,expected:string,epsg:number|null,encoding:string|null)=>host().core.invoke<{layer:string;revision:string;count:number;digest:string;skipped:number;source_epsg:number}|null>("unified_import_file",{handle,name,expected,epsg,encoding}),
 exportFile:(handle:string,layer:string,expected:string,format:VectorFileFormat,epsg:number|null)=>host().core.invoke<number|null>("unified_export_file",{handle,layer,expected,format,epsg}),
 backup:(handle:string,expected:string)=>host().core.invoke<boolean>("unified_backup",{handle,expected}),
 restore:()=>host().core.invoke<Project|null>("unified_restore"),
 tile:async(handle:string,layer:string,expected:string,z:number,x:number,y:number,signal?:AbortSignal,format:"mvt"|"mlt"="mvt"):Promise<ArrayBuffer>=>{
   if(signal?.aborted)throw new DOMException("Aborted","AbortError");
   const requestId=crypto.randomUUID();
   const cancel=()=>{void host().core.invoke<void>("desktop_cancel_resource",{requestId}).catch(()=>{})};
   signal?.addEventListener("abort",cancel,{once:true});
   try{
    const raw=await host().core.invoke<ArrayBuffer|number[]>("unified_tile",{handle,layer,expected,z,x,y,requestId,...(format==="mlt"?{format}:{})});
    if(signal?.aborted)throw new DOMException("Aborted","AbortError");
    const b=raw instanceof ArrayBuffer?raw:Uint8Array.from(raw).buffer;
    if(b.byteLength>4*1024*1024)throw Error("RESOURCE_LIMIT");return b;
   }finally{signal?.removeEventListener("abort",cancel)}
 },
 list:()=>host().core.invoke<Project[]>("unified_list"),
 create:()=>host().core.invoke<Project>("unified_create"),
 open:(id:string)=>host().core.invoke<Opened>("unified_open",{id}),
 close:(handle:string)=>host().core.invoke<void>("unified_close",{handle}),
 catalog:(handle:string)=>host().core.invoke<UnifiedCatalog>("unified_catalog",{handle}),
 addLayer:(handle:string,name:string,expected:string)=>host().core.invoke<string>("unified_add_layer",{handle,name,expected}),
 addRelation:(handle:string,source:string,target:string,kind:string,expected:string)=>host().core.invoke<string>("unified_add_relation",{handle,source,target,kind,expected}),
 apply:(handle:string,input:UnifiedBatch)=>host().core.invoke<{revision:string;features:[string,string,string][]}>("unified_apply",{handle,input}),
 query:(handle:string,plan:UnifiedPlan,cursor:UnifiedCursor|null,expected:string)=>host().core.invoke<{data:GeoJSON.FeatureCollection;next:UnifiedCursor|null;scanned:number}>("unified_query",{handle,plan,cursor,expected}),
 compensate:(handle:string,operation:string,expected:string)=>host().core.invoke<string>("unified_compensate",{handle,operation,expected}),
 schema:(handle:string,layer:string,fields:AttributeField[],expected:string)=>host().core.invoke<string>("unified_schema",{handle,layer,fields,expected}),
};

export type CopcSceneMetadata={version:1;center:[number,number];zoom:number;has_rgb:boolean;source_epsg:number;max_points:number};
export type CopcSceneRequest={kind:"read";session:string;generation:number;bounds:[number,number,number,number,number,number];width:number;height:number;assert_ellipsoid:true}|{kind:"release";session:string};
export type UnifiedAssetKind="cad"|"las"|"laz"|"copc"|"glb"|"mbtiles"|"tiff"|"tiles3d";
export type UnifiedAsset={id:string;kind:UnifiedAssetKind;count:number;epsg:number|null;metadata:{width:number;height:number;bands:number;epsg:number|null;geotransform:number[];tileset?:unknown;copc_scene?:CopcSceneMetadata}|null};
export type AssetRead={chunk?:number;bbox?:[number,number,number,number];bounds?:[number,number,number,number,number,number];level?:number;tile?:[number,number,number];band?:number;pixel?:[number,number,number,number];shape?:[number,number]};
export type PersistentAsset={id:string;kind:UnifiedAssetKind|"cad-native-dwg"|"cad-native-dxf";epsg:number|null;bytes:number;sha256:string};
export type PointGroundRequest={gsd:number;tolerance:number;object:number;dtm:boolean;las:boolean};
export type PointGroundReceipt={points:number;ground:number|null;width:number;height:number;accepted:number;rejected:number;unsupported:number};
export const unifiedAssets={
 copcView:async(handle:string,id:string,expected:string,copcView:CopcSceneRequest,signal:AbortSignal)=>{
  signal.throwIfAborted();const requestId=crypto.randomUUID();
  const cancel=()=>{void host().core.invoke<void>("desktop_cancel_resource",{requestId}).catch(()=>{})};
  signal.addEventListener("abort",cancel,{once:true});
  try{
   const raw=await host().core.invoke<ArrayBuffer|number[]>("unified_scene_asset",{handle,id,expected,chunk:0,requestId,bounds:null,level:null,copcView});
   signal.throwIfAborted();
   const length=raw instanceof ArrayBuffer?raw.byteLength:raw.length;
   if(length>56+16384*36)throw Error("RESOURCE_LIMIT");
   return raw instanceof ArrayBuffer?raw:Uint8Array.from(raw).buffer;
  }finally{signal.removeEventListener("abort",cancel)}
 },
 scene:async(handle:string,id:string,expected:string,chunk:number,signal:AbortSignal,spatial?:{bounds:[number,number,number,number,number,number];level:number})=>{
  if(signal.aborted)throw new DOMException("Aborted","AbortError");const requestId=crypto.randomUUID();
  const cancel=()=>{void host().core.invoke<void>("desktop_cancel_resource",{requestId}).catch(()=>{})};
  signal.addEventListener("abort",cancel,{once:true});
  try{const raw=await host().core.invoke<ArrayBuffer|number[]>("unified_scene_asset",{handle,id,expected,chunk,requestId,bounds:spatial?.bounds??null,level:spatial?.level??null});if(signal.aborted)throw new DOMException("Aborted","AbortError");const b=raw instanceof ArrayBuffer?raw:Uint8Array.from(raw).buffer;if(b.byteLength>4*1024*1024)throw Error("RESOURCE_LIMIT");return b}finally{signal.removeEventListener("abort",cancel)}
 },

 /** PMF ground classification of a projected LAS/LAZ asset; native save dialogs pick the outputs. Null when a dialog is cancelled. */
 pointGround:async(handle:string,id:string,expected:string,request:PointGroundRequest,signal:AbortSignal)=>{
  signal.throwIfAborted();const requestId=crypto.randomUUID();
  const cancel=()=>{void host().core.invoke<void>("desktop_cancel_resource",{requestId}).catch(()=>{})};
  signal.addEventListener("abort",cancel,{once:true});
  try{return await host().core.invoke<PointGroundReceipt|null>("unified_point_ground",{handle,id,expected,requestId,request})}finally{signal.removeEventListener("abort",cancel)}
 },
 renderRaster:async(handle:string,id:string,expected:string,z:number,x:number,y:number,band:number|null,stretch:[number,number]|null,signal:AbortSignal)=>{
  if(signal.aborted)throw new DOMException("Aborted","AbortError");const requestId=crypto.randomUUID();
  const cancel=()=>{void host().core.invoke<void>("desktop_cancel_resource",{requestId}).catch(()=>{})};
  signal.addEventListener("abort",cancel,{once:true});
  try{const raw=await host().core.invoke<ArrayBuffer|number[]>("unified_render_raster",{handle,id,expected,z,x,y,band,stretch,requestId});if(signal.aborted)throw new DOMException("Aborted","AbortError");const b=raw instanceof ArrayBuffer?raw:Uint8Array.from(raw).buffer;if(b.byteLength>4*1024*1024)throw Error("RESOURCE_LIMIT");return b}finally{signal.removeEventListener("abort",cancel)}
 },
 tiffTile:async(handle:string,id:string,band:number,z:number,x:number,y:number,stretch:[number,number],signal?:AbortSignal)=>{
  if(signal?.aborted)throw new DOMException("Aborted","AbortError");
  const requestId=crypto.randomUUID();
  const cancel=()=>{void host().core.invoke<void>("desktop_cancel_resource",{requestId}).catch(()=>{})};
  signal?.addEventListener("abort",cancel,{once:true});
  try{
   const raw=await host().core.invoke<ArrayBuffer|number[]>("unified_tiff_tile",{handle,id,band,z,x,y,stretch,requestId});
   if(signal?.aborted)throw new DOMException("Aborted","AbortError");
   const b=raw instanceof ArrayBuffer?raw:Uint8Array.from(raw).buffer;if(b.byteLength>4*1024*1024)throw Error("RESOURCE_LIMIT");return b;
  }finally{signal?.removeEventListener("abort",cancel)}
 },
 list:(handle:string)=>host().core.invoke<PersistentAsset[]>("unified_asset_list",{handle}),
 attach:(handle:string,kind:UnifiedAssetKind,epsg:number|null,expected:string)=>host().core.invoke<PersistentAsset|null>("unified_asset_attach",{handle,kind,epsg,expected}),
 reopen:(handle:string,id:string)=>host().core.invoke<UnifiedAsset>("unified_asset_reopen",{handle,id}),
 detach:(handle:string,id:string,expected:string)=>host().core.invoke<string>("unified_asset_detach",{handle,id,expected}),
 importNDJSON:(handle:string,name:string,expected:string)=>host().core.invoke<{layer:string;revision:string;count:number;digest:string}|null>("unified_import_ndjson",{handle,name,expected}),
 open:(handle:string,kind:UnifiedAssetKind,epsg:number|null)=>host().core.invoke<UnifiedAsset|null>("unified_asset_open",{handle,kind,epsg}),
 close:(handle:string,id:string)=>host().core.invoke<void>("unified_asset_close",{handle,id}),
 read:async(handle:string,id:string,q:AssetRead={}):Promise<ArrayBuffer>=>{
  const raw=await host().core.invoke<ArrayBuffer|number[]>("unified_asset_read",{handle,id,chunk:q.chunk??0,bbox:q.bbox??null,bounds:q.bounds??null,level:q.level??null,tile:q.tile??null,band:q.band??null,pixel:q.pixel??null,shape:q.shape??null});
  const b=raw instanceof ArrayBuffer?raw:Uint8Array.from(raw).buffer;if(b.byteLength>4*1024*1024)throw Error("RESOURCE_LIMIT");return b;
 },
 exportParquet:(handle:string,layer:string,expected:string)=>host().core.invoke<number|null>("native_export_parquet",{handle,layer,expected})
};

export type RemoteTiffLevel={width:number;height:number;tile_width:number;tile_height:number;columns:number;rows:number;epsg:number|null;geotransform:number[]|null;compression:number;level:number};
export type RemoteTiffInfo={identity:{bytes:number;etag:string};info:RemoteTiffLevel;overviews:RemoteTiffLevel[]};
export const remoteTiff={
 status:()=>host().core.invoke<boolean>("remote_range_status"),
 inspect:(handle:string,url:string,requestId:string)=>host().core.invoke<RemoteTiffInfo>("remote_tiff_inspect",{handle,url,requestId}),
 tile:async(handle:string,url:string,identity:RemoteTiffInfo["identity"],level:number,col:number,row:number,requestId:string)=>{
  const raw=await host().core.invoke<ArrayBuffer|number[]>("remote_tiff_tile",{handle,url,...identity,level,col,row,requestId});
  const b=raw instanceof ArrayBuffer?raw:Uint8Array.from(raw).buffer;if(b.byteLength>1048576)throw Error("RESOURCE_LIMIT");return b;
 },
 cancel:(requestId:string)=>host().core.invoke<void>("desktop_cancel_resource",{requestId})
};

export type RemoteCopcInfo={identity:{bytes:number;etag:string};info:{center:[number,number,number];halfsize:number;spacing:number;points:number;point_format:number}};
export const remoteCopc={
 status:()=>host().core.invoke<boolean>("remote_copc_status"),
 inspect:(handle:string,url:string,requestId:string)=>host().core.invoke<RemoteCopcInfo>("remote_copc_inspect",{handle,url,requestId}),
 query:async(handle:string,url:string,identity:RemoteCopcInfo["identity"],bounds:[number,number,number,number,number,number],level:number,requestId:string)=>{
  const raw=await host().core.invoke<ArrayBuffer|number[]>("remote_copc_query",{handle,url,...identity,bounds,level,requestId});
  const b=raw instanceof ArrayBuffer?raw:Uint8Array.from(raw).buffer;if(b.byteLength>2048*24||b.byteLength%24!==0)throw Error("RESOURCE_LIMIT");return b;
 },
 cancel:remoteTiff.cancel
};

export type CadEditorStatus={session:string;state:"editing"|"ready"|"recoverable";format:"dwg"|"dxf";changed:boolean;bytes:number;sha256:string;parent:string|null};
export type CadVersion={asset:string;parent:string;parent_sha:string};
export type CadCanvasFeature={type:"Feature";geometry:{type:"Point";coordinates:number[]}|{type:"LineString";coordinates:number[][]};properties:{handle:string;layer:string;entity:string}};
export type CadStroke={handle:string;layer:string;kind:string;paths:[number,number][][];fill:boolean};
export type CadEdit={type:"translate";dx:number;dy:number}|{type:"vertex";path:number;vertex:number;x:number;y:number}|{type:"radius";radius:number}|{type:"arc_angles";start:number;end:number}|{type:"block_transform";scale_x:number;scale_y:number;rotation:number};
export type CadLink={layer:string;asset:string;root:string;automatic:boolean;source_epsg:number;bindings:{handle:string;feature:string}[]};
export type EngineEdit={type:"move";dx:number;dy:number}|{type:"rotate";x:number;y:number;angle:number}|{type:"scale";x:number;y:number;factor:number};
export type CadNavigation={undo:string|null;redo:string|null;position:number;length:number};
export type EngineStep={type:"transform";entity:string;edit:EngineEdit}|{type:"undo"}|{type:"redo"};
export type GisCreate={type:"point"|"line"|"polyline"|"hatch"}|{type:"circle";radius:number}|{type:"arc";radius:number;start:number;end:number}|{type:"block";name:string;scale:number;rotation:number};
export type CaptureRenderer="cpu"|"gpu"|"auto";
export type NativeFrame={reused:boolean;render_ms:number;request_ms:number;renderer:"cpu"|"gpu";gpu_fallback:boolean;gpu_software:boolean;sha256:string;png:number[];width:number;height:number;pixel_to_world:[number,number,number,number,number,number];entities:{handle:string;type:string;layer:string;bounds:[number,number,number,number]}[]};
export type CadHistoryUsage={assets:number;logical_bytes:number;physical_payload_bytes:number;deduplicated_bytes:number;aliases:number;asset_limit:number;logical_limit:number};
export type NativeHistoryNavigation={undo:boolean;redo:boolean;position:number;length:number;commands:number;limit:number};
export const nativeCad={
 engineCloseViewport:(handle:string)=>host().core.invoke<void>("native_cad_engine_close_viewport",{handle}),
 engineNavigation:(handle:string,asset:string,expected:string)=>host().core.invoke<NativeHistoryNavigation>("native_cad_engine_navigation",{handle,asset,expected}),
 engineCommands:(handle:string,asset:string,expected:string)=>host().core.invoke<EngineStep[]|null>("native_cad_engine_commands",{handle,asset,expected}),
 historyUsage:(handle:string,expected:string)=>host().core.invoke<CadHistoryUsage>("native_cad_history_usage",{handle,expected}),
 engineCapture:(handle:string,asset:string,expected:string,bounds:number[]|null,selected:string|null,renderer:CaptureRenderer)=>host().core.invoke<NativeFrame>("native_cad_engine_capture",{handle,asset,expected,bounds,selected,renderer}),
 engineBatch:(handle:string,asset:string,expected:string,sha256:string,steps:EngineStep[])=>host().core.invoke<PersistentAsset>("native_cad_engine_batch",{handle,asset,expected,sha256,steps}),
 engineCreateFromGis:(handle:string,asset:string,expected:string,layer:string,feature:string,sourceEpsg:number,kind:GisCreate)=>host().core.invoke<{asset:string;entity:string;sha256:string}>("native_cad_engine_create_from_gis",{handle,asset,expected,layer,feature,sourceEpsg,kind}),
 linkNavigation:(handle:string,layer:string,expected:string)=>host().core.invoke<CadNavigation>("native_cad_link_navigation",{handle,layer,expected}),
 linkStep:(handle:string,layer:string,expected:string,redo:boolean)=>host().core.invoke<{asset:string;revision:string}>("native_cad_link_step",{handle,layer,expected,redo,operation:crypto.randomUUID()}),
 projectCrs:(handle:string,asset:string,expected:string,name:string,sourceEpsg:number)=>host().core.invoke<{layer:string;revision:string;count:number;digest:string}>("native_cad_project_crs",{handle,asset,expected,operation:crypto.randomUUID(),layer:crypto.randomUUID(),name,sourceEpsg}),
 linkRegisterCrs:(handle:string,layer:string,asset:string,expected:string,automatic:boolean,sourceEpsg:number)=>host().core.invoke<string>("native_cad_link_register_crs",{handle,layer,asset,expected,automatic,sourceEpsg}),
 linkHistory:(handle:string,layer:string,expected:string)=>host().core.invoke<string[]>("native_cad_link_history",{handle,layer,expected}),
 linkRestore:(handle:string,layer:string,target:string,expected:string)=>host().core.invoke<{asset:string;revision:string}>("native_cad_link_restore",{handle,layer,target,expected,operation:crypto.randomUUID()}),
 reconcileAll:(handle:string,expected:string,paused:string[])=>host().core.invoke<{revision:string;results:{layer:string;name:string;direction?:string;asset?:string;error?:string}[]}>("native_cad_reconcile_all",{handle,expected,paused}),
 engineEntities:(handle:string,asset:string,expected:string)=>host().core.invoke<{sha256:string;entities:{handle:string;type:string;layer:string}[]}>("native_cad_engine_entities",{handle,asset,expected}),
 engineTransform:(handle:string,asset:string,expected:string,sha256:string,entity:string,edit:EngineEdit)=>host().core.invoke<PersistentAsset>("native_cad_engine_transform",{handle,asset,expected,sha256,entity,edit}),
 linkStatus:(handle:string,layer:string,expected:string)=>host().core.invoke<CadLink|null>("native_cad_link_status",{handle,layer,expected}),
 linkRegister:(handle:string,layer:string,asset:string,expected:string,automatic:boolean)=>host().core.invoke<string>("native_cad_link_register",{handle,layer,asset,expected,automatic,assertWgs84:true}),
 linkAutomatic:(handle:string,layer:string,expected:string,automatic:boolean)=>host().core.invoke<string>("native_cad_link_automatic",{handle,layer,expected,automatic}),
 linkReconcile:(handle:string,layer:string,expected:string,automatic:boolean)=>host().core.invoke<{direction:"unchanged"|"cad_to_gis"|"gis_to_cad";asset:string;revision:string}>("native_cad_link_reconcile",{handle,layer,expected,automatic,operation:crypto.randomUUID()}),
 syncLayer:(handle:string,layer:string,asset:string,child:string|null,expected:string)=>host().core.invoke<{revision?:string;features?:number;asset?:string;sha256?:string}>("native_cad_sync_layer",{handle,layer,asset,child,expected,operation:crypto.randomUUID(),assertWgs84:true}),
 reshape:(handle:string,asset:string,expected:string,sha256:string,entity:string,edit:CadEdit)=>host().core.invoke<PersistentAsset>("native_cad_reshape",{handle,asset,expected,sha256,entity,edit}),
 preview:(handle:string,asset:string,expected:string)=>host().core.invoke<{sha256:string;strokes:CadStroke[];unit_code?:number|null;coordinate_system:string}>("native_cad_preview",{handle,asset,expected}),
 gpuPreview:async(handle:string,asset:string,expected:string,view:{x:number;y:number;zoom:number;selected:string;hidden:string[];delta:[number,number]}):Promise<Uint8ClampedArray>=>{
  const raw=await host().core.invoke<ArrayBuffer|number[]>("native_cad_gpu_preview",{handle,asset,expected,view});
  const bytes=raw instanceof ArrayBuffer?new Uint8ClampedArray(raw):Uint8ClampedArray.from(raw);
  if(bytes.length!==960*608*4)throw Error("INVALID_GPU_FRAME");
  return bytes;
 },
 canvas:(handle:string,asset:string,expected:string)=>host().core.invoke<{sha256:string;features:CadCanvasFeature[]}>("native_cad_canvas",{handle,asset,expected,assertWgs84:true}),
 canvasCommit:(handle:string,asset:string,expected:string,sha256:string,entity:string,geometry:CadCanvasFeature["geometry"])=>host().core.invoke<PersistentAsset>("native_cad_canvas_commit",{handle,asset,expected,sha256,entity,geometry,assertWgs84:true}),
 gisToDxf:(handle:string,layer:string,feature:string,expected:string)=>host().core.invoke<PersistentAsset>("native_cad_gis_to_dxf",{handle,layer,feature,expected,assertWgs84:true}),
 projectDxf:(handle:string,asset:string,expected:string,name:string)=>host().core.invoke<{layer:string;revision:string;count:number;digest:string}>("native_cad_project_dxf",{handle,asset,expected,name,operation:crypto.randomUUID(),layer:crypto.randomUUID(),assertWgs84:true}),
 editProject:(handle:string,asset:string,expected:string)=>host().core.invoke<CadEditorStatus>("native_cad_edit_project",{handle,asset,expected}),
 adopt:(handle:string,session:string,revision:string,expected:string)=>host().core.invoke<PersistentAsset>("native_cad_edit_adopt",{handle,session,revision,expected}),
 versions:(handle:string)=>host().core.invoke<CadVersion[]>("native_cad_versions",{handle}),
 editOpen:(handle:string)=>host().core.invoke<CadEditorStatus|null>("native_cad_edit_open",{handle}),
 editList:(handle:string)=>host().core.invoke<CadEditorStatus[]>("native_cad_edit_list",{handle}),
 editPoll:(handle:string,session:string)=>host().core.invoke<CadEditorStatus>("native_cad_edit_poll",{handle,session}),
 editSave:(handle:string,session:string,expected:string)=>host().core.invoke<{bytes:number;sha256:string;format:"dwg"|"dxf"}|null>("native_cad_edit_save",{handle,session,expected}),
 editDiscard:(handle:string,session:string)=>host().core.invoke<void>("native_cad_edit_discard",{handle,session}),
 status:()=>host().core.invoke<{available:boolean;source_revision:string;mode:string}>("native_cad_status"),
 convert:(handle:string,requestId:string)=>host().core.invoke<{bytes:number;sha256:string;format:"dwg"|"dxf"}|null>("native_cad_convert",{handle,requestId}),
 cancel:remoteTiff.cancel
};

// Isolated managed-host candidate. This is NOT a cloud/managed capability flag:
// the packaged Studio release retains managed=false until enrollment, system
// browser callback, and complete Workbench acceptance are qualified.
export type ManagedCandidateStatus={
 candidate_enabled:boolean;enrolled:boolean;connected:boolean;
 qualified_for_release:boolean;reason:string;
 authorization_status:"not_authorized"|"waiting_for_browser"|"callback_validated";
 native_login_configured:boolean;enrollment_available:boolean;recovery_available:boolean;project_id:string|null;request_edit:boolean;os_callback_count:number;
};
export type ManagedPoint={type:"Point";coordinates:[number,number]};
export type ManagedFeature={
 feature_id:string; geometry:GeoJSON.Geometry; properties:Record<string,unknown>; content_revision:string;
};
export type ManagedIntent={
 operation:string;layer:string;base_content_revision:string;base_schema_revision:string;
 edits:({op_type:"update";feature_id:string;geometry?:GeoJSON.Geometry;properties?:Record<string,unknown>}|{op_type:"create";feature_id:string;geometry:GeoJSON.Geometry;properties:Record<string,unknown>})[];
};
export type ManagedViewport={longitude:number;latitude:number;zoom:number;bearing:number;pitch:number};
export type ManagedRawForm={operation:string;attributes:string;longitude:string;latitude:string};
export type ManagedWorkspaceState={version:1;layer:string;source:string;selected_feature:string|null;base_content_revision:string;base_schema_revision:string;viewport:ManagedViewport;form:ManagedRawForm|null};
export type ManagedWorkbenchRecord={kind:"workbench";revision:number;state:ManagedWorkspaceState|null;stale:boolean};
export type ManagedCommand=
 |{kind:"status"|"workbench_get"}|{kind:"workbench_save";expected:number;state:ManagedWorkspaceState}|{kind:"workbench_submit"|"renew";expected:number}|{kind:"layer_pins";layer:string}
 |{kind:"feature";layer:string;feature:string}|{kind:"features";layer:string;after:string|null;limit:number}
 |{kind:"recovery_list";after:string|null;limit:number}|{kind:"recovery_inspect"|"recovery_reconcile"|"recovery_prepare"|"recovery_review";operation:string}
 |{kind:"recovery_replace";operation:string;replacement:ManagedIntent}
 |{kind:"recovery_draft_get"}|{kind:"recovery_draft_begin";operation:string;expected:number}
 |{kind:"recovery_draft_save";expected:number;raw:string}
 |{kind:"recovery_draft_recheck"|"recovery_draft_discard"|"recovery_draft_submit";expected:number}
 |{kind:"outbox";after:string|null;limit:number}|{kind:"inspect"|"state"|"discard"|"send"|"recover"|"resend";operation:string}
 |{kind:"queue";intent:ManagedIntent}|{kind:"replace_conflict";operation:string;replacement:ManagedIntent}
 |{kind:"sync_tick"}|{kind:"sync_step";allow_upload:boolean}|{kind:"configure_sync";enabled:boolean;allow_upload:boolean}
 |{kind:"pull"|"close"|"lock"};
export const managedCandidate={
 status:()=>host().core.invoke<ManagedCandidateStatus>("desktop_managed_candidate_status"),
 beginLogin:()=>host().core.invoke<"WAITING_FOR_BROWSER">("desktop_managed_begin_login"),
 completeEnrollment:()=>host().core.invoke<{kind:"status";layers:string[];can_edit:boolean;lease_remaining_ms:number}>("desktop_managed_complete_enrollment"),
 cancelLogin:()=>host().core.invoke<void>("desktop_managed_cancel_login"),
 onAuthUpdated:(fn:()=>void)=>host().event?.listen<string>("desktop-managed-auth-updated",()=>fn())??Promise.resolve(()=>{}),
 resume:()=>host().core.invoke<{kind:"status";layers:string[];can_edit:boolean;lease_remaining_ms:number}>("desktop_managed_resume"),
 request:(command:ManagedCommand)=>host().core.invoke<Record<string,unknown>>("desktop_managed_request",{command}),
};
// SPEC 096 survey georeferencing ("Tối ưu camera"). Coordinates of GCP targets are in settings.gcp_crs.
export type GeorefHeight="ellipsoidal"|"orthometric";
export type GeorefCrs={epsg:number;height:GeorefHeight};
export type GeorefPositionClass="rtk_fixed"|"rtk_float"|"gnss"|"ppk_fixed"|"ppk_float";
export type GeorefPositionPrior={lon:number;lat:number;altitude_m:number|null;sigma_m:[number,number,number];class:GeorefPositionClass};
export type GeorefDrone={latitude:number|null;longitude:number|null;absolute_altitude_m:number|null;relative_altitude_m:number|null;gimbal_ypr_deg:[number,number,number]|null;flight_ypr_deg:[number,number,number]|null;rtk_flag:number|null;rtk_std_m:[number,number,number]|null;accuracy_m:[number,number]|null};
export type GeorefCameraRef={name:string;view_id:number|null;captured_ns:number|null;drone:GeorefDrone|null;prior:GeorefPositionPrior|null;warnings:string[]};
export type GeorefMark={view_id:number;pixel:[number,number];sigma_px:number};
export type GeorefGcp={id:string;role:"control"|"checkpoint";target:[number,number,number];sigma_xy_m:number;sigma_z_m:number;marks:GeorefMark[]};
export type GeorefSettings={gcp_crs:GeorefCrs;output_crs:GeorefCrs;free:boolean[];camera_priors:boolean;tie_sigma_px:number;max_iterations:number;max_points:number};
export type GeorefPriorSource="none"|"metadata"|"ppk";
export type GeorefRequest={settings:GeorefSettings;gcps:GeorefGcp[];prior_source:GeorefPriorSource;metadata_height:GeorefHeight|null;geoid_sha256:string|null};
export type GeorefAccuracy={count:number;rmse_m:[number,number,number];rmse_xy_m:number;rmse_3d_m:number;max_3d_m:number};
export type GeorefResidual={id:string;role:"control"|"checkpoint";images:number;delta_m:[number,number,number]|null;distance_m:number|null;reprojection_rmse_px:number|null;estimated:[number,number,number]|null};
export type GeorefIntrinsics={f:number;aspect:number;cx:number;cy:number;k:[number,number,number];p:[number,number]};
export type GeorefReport={schema:string;gcp_crs:GeorefCrs;output_crs:GeorefCrs;frame:{datum:"wgs84"|"vn2000";height:GeorefHeight;origin:[number,number,number]};geoid_sha256:string|null;cameras:number;cameras_dropped:string[];tie_points:number;tie_observations:number;iterations:number;initial_cost:number;final_cost:number;reprojection_rmse_px:number;control:GeorefAccuracy;check:GeorefAccuracy;camera_prior:GeorefAccuracy;camera_prior_z?:number;gcps:GeorefResidual[];intrinsics:{width:number;height:number;images:number;intrinsics:GeorefIntrinsics}[];warnings:string[]};
export type GeorefReceipt={job_id:string;sparse_id:string;model_sha256:string;prior_source:GeorefPriorSource;priors:number;report:GeorefReport};
export type GeorefPpkOptions={mrk:boolean;offset_s:number;allow_float:boolean;max_gap_s:number};
export type GeorefPpk={options:GeorefPpkOptions;pos_sha256:string;mrk_sha256:string|null;priors:{name:string;prior:GeorefPositionPrior;height:GeorefHeight}[];missing:string[]};
export type GeorefGeoid={sha256:string;west:number;south:number;east:number;north:number;cols:number;rows:number};
export type GeorefSuggestion={id:string;images:{view_id:number;pixel:[number,number]}[]};
export const photoGeoref={
 cameras:(handle:string,sparseId:string)=>host().core.invoke<GeorefCameraRef[]>("desktop_photo_georef_cameras",{handle,sparseId}),
 ppk:(handle:string,sparseId:string,options:GeorefPpkOptions)=>host().core.invoke<GeorefPpk|null>("desktop_photo_georef_ppk",{handle,sparseId,options}),
 geoid:(handle:string)=>host().core.invoke<GeorefGeoid|null>("desktop_photo_georef_geoid",{handle}),
 suggest:(handle:string,sparseId:string,request:GeorefRequest)=>host().core.invoke<GeorefSuggestion[]>("desktop_photo_georef_suggest",{handle,sparseId,request}),
 optimize:(handle:string,id:string,sparseId:string,request:GeorefRequest)=>host().core.invoke<GeorefReceipt>("desktop_photo_georef_optimize",{handle,id,sparseId,request}),
 cancel:(handle:string,id:string)=>host().core.invoke<void>("desktop_photo_georef_cancel",{handle,id}),
 list:(handle:string)=>host().core.invoke<GeorefReceipt[]>("desktop_photo_georef_list",{handle}),
};
