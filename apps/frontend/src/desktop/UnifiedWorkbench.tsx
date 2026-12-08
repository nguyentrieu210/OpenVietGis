import {useGeometryEditController} from "@openvietgis/spatial-workspace/use-geometry-edit-controller";
import {useNativeWriteFence} from "../platform/use-native-write-fence";
import {observeMapSize} from "@openvietgis/spatial-workspace/map-resize";
import {ProjectOpenDialog} from "../ProjectOpenDialog";
import {uiConfirm} from "../ui-dialog";
import {RenderScheduler,parseTile} from "./resourceScheduler";
import FrameProbePanel from "./FrameProbePanel";
import NativeMapPreview from "./NativeMapPreview";
import {createNativeVectorMap,nativeTileOrigin} from "./nativeVectorMap";
import {nativeWebGpuAvailable} from "./renderNativeMapPreview";
import {exportMapLayout} from "./mapLayout";
import LocalPluginPanel from "./LocalPluginPanel";
import {Modal} from "../studio-ui";
import LocalTilesPanel from "./LocalTilesPanel";
import OfflineScenePanel from "./OfflineScenePanel";
import {vertices,moveVertex} from "@openvietgis/spatial-workspace/vertices";
import ProcessingPanel,{unifiedProcessing} from "./ProcessingPanel";
import {canonicalSnap} from "@openvietgis/spatial-workspace/canonicalSnap";
import DesktopCesiumPanel from "./DesktopCesiumPanel";
import NativeCadBridgePanel from "./NativeCadBridgePanel";
import RemoteCopcPanel from "./RemoteCopcPanel";
import RemoteTiffPanel from "./RemoteTiffPanel";
import {useEffect,useRef,useState,lazy,Suspense} from "react";
const UnifiedDockview=lazy(()=>import("./UnifiedDockview"));
import {desktop,unified,nativeProviders,unifiedAssets,nativeCad,type UnifiedAsset,type UnifiedAssetKind,type AssetRead,type PersistentAsset,type NativeProviderStatus,type Opened,type Project,type UnifiedCatalog,type UnifiedPlan,type UnifiedCursor,type UnifiedBatch,type AttributeField,type WorkspaceDisplay,type VectorFileFormat} from "../platform/desktop";
import * as maplibregl from "maplibre-gl";
import type {GeoJSONSource} from "maplibre-gl";
import "maplibre-gl/dist/maplibre-gl.css";
export type AdvancedMode="cad"|"scene"|"analysis"|"layout"|"plugins";
type Props={pluginOpen?:boolean;onPluginClose?:()=>void;docked?:boolean;mode?:AdvancedMode;pickingProject:boolean;onPick:(show:boolean)=>void;onBusy:(busy:boolean)=>void;onProjectChange?:(id:string|undefined)=>void};
type Session={opened:Opened;catalog:UnifiedCatalog;assets:PersistentAsset[]};
const mapBackground="#eef2f4";

function vectorStyle(ids:readonly string[],handle:string,revision:string,encoding:"mvt"|"mlt",origin:string){
 const sources:maplibregl.StyleSpecification["sources"]={};
 const layers:maplibregl.StyleSpecification["layers"]=[];
 for(const [index,id] of ids.entries()){
  const key="unified-"+id;
  const color=["#1976a3","#388659","#a254a1","#b68924"][(index+1)%4]!;
  sources[key]={type:"vector",tiles:[`${origin}/${handle}/revisions/${revision}/vector/${id}/{z}/{x}/{y}.${encoding}`],minzoom:0,maxzoom:22,promoteId:"stable_id",encoding};
  const source={source:key,"source-layer":"local"} as const;
  layers.push(
   {id:key+"-fill",...source,type:"fill",filter:["==",["geometry-type"],"Polygon"],paint:{"fill-color":color,"fill-opacity":.25}},
   {id:key+"-line",...source,type:"line",filter:["in",["geometry-type"],["literal",["Polygon","LineString"]]],paint:{"line-color":color,"line-width":2}},
   {id:key+"-point",...source,type:"circle",filter:["==",["geometry-type"],"Point"],paint:{"circle-color":color,"circle-radius":5}},
  );
 }
 return {sources,layers};
}

export default function UnifiedWorkbench(props:Props){
 const [session,setSession]=useState<Session>();
 useEffect(()=>{props.onProjectChange?.(session?.opened.id);return()=>props.onProjectChange?.(undefined)},[props.onProjectChange,session?.opened.id]);
 const owner=useRef<Opened|undefined>(undefined);
 const mounted=useRef(true);
 useEffect(()=>{
   mounted.current=true;
   return ()=>{
     mounted.current=false;
     const previous=owner.current;
     owner.current=undefined;
     if(previous)void unified.close(previous.handle).catch(()=>{});
   };
 },[]);
 async function activate(id:string){
   const candidate=await unified.open(id);
   let committed=false;
   try{
     const [catalog,assets]=await Promise.all([unified.catalog(candidate.handle),unifiedAssets.list(candidate.handle)]);
     if(!mounted.current)return;
     const previous=owner.current;
     if(previous){
       // The native editor may veto closing its project. Keep the old panel and draft until it succeeds.
       owner.current=undefined;
       try{await unified.close(previous.handle)}catch(error){
         if(mounted.current)owner.current=previous;
         else await unified.close(previous.handle).catch(()=>{});
         throw error;
       }
     }
     if(!mounted.current)return;
     owner.current=candidate;
     committed=true;
     setSession({opened:candidate,catalog,assets});
     props.onPick(false);
   }finally{
     if(!committed)await unified.close(candidate.handle);
   }
 }
 return <UnifiedProject key={session?.opened.handle??"home"} {...props} session={session} activate={activate}/>;
}

function UnifiedProject({docked=true,mode="cad",pickingProject,onPick,onBusy,pluginOpen,onPluginClose,session,activate}:Props & {session?:Session;activate:(id:string)=>Promise<void>}){
 const [mapHost,setMapHost]=useState<HTMLDivElement|null>(null);
 const opened=session?.opened;
 const [catalog,setCatalog]=useState(session?.catalog);
 const [projects,setProjects]=useState<Project[]>([]),[listing,setListing]=useState(false),[pickerError,setPickerError]=useState("");
 const [layer,setLayer]=useState(session?.catalog.layers[0]?.id??""),[name,setName]=useState(""),[source,setSource]=useState(""),[target,setTarget]=useState(""),[kind,setKind]=useState("one_many");
 const emptyBatch='{"edits":[],"links":[]}';
 type VertexGeometry=Exclude<GeoJSON.Geometry,GeoJSON.GeometryCollection>;
 type EditDraft={batch:string;geometry:VertexGeometry|null;base:string|null};
 const {controller:editor,state:editState}=useGeometryEditController<"vertex",EditDraft>({batch:emptyBatch,geometry:null,base:null},Object.is,16);
 const {fence,write}=useNativeWriteFence<UnifiedBatch>();
 const batch=editState.history.present.batch;
 const setBatch=(value:string)=>{
  if(fence.getSnapshot().phase!=="idle"||editor.getSnapshot().mode==="vertex")return;
  const d=editor.valueRef.current;
  if(value!==d.batch)editor.record({batch:value,geometry:null,base:d.base??catalog?.revision??null});
 };
 const [filter,setFilter]=useState("[]"),[relation,setRelation]=useState(""),[sourceId,setSourceId]=useState("");
 const queryLayer=useRef("");
 const [schema,setSchema]=useState("[]"),[cursor,setCursor]=useState<UnifiedCursor|null>(null),[rows,setRows]=useState<GeoJSON.Feature[]>([]);
 const [tileMode,setTileMode]=useState(true),[visibleLayers,setVisibleLayers]=useState<string[]>(()=>session?.catalog.layers.slice(0,1).map(l=>l.id)??[]);
 const [native,setNative]=useState<NativeProviderStatus>(),[nativeOutput,setNativeOutput]=useState(""),[summaryRequest,setSummaryRequest]=useState<string>();
 // Native candidate uses direct MLT when linked; the explicit MVT profile
 // remains available for older hosts and release rollback.
 const tileEncoding:"mvt"|"mlt"=native?.mlt_candidate_linked&&import.meta.env.VITE_OVG_MLT_CANDIDATE!=="0"?"mlt":"mvt";
 const [ogrBulkName,setOgrBulkName]=useState("Import OGR"),[ogrRequest,setOgrRequest]=useState<string>(),[tiffMap,setTiffMap]=useState(false),[tiffStyle,setTiffStyle]=useState<{band:number;min:number;max:number}>({band:1,min:0,max:255}),[stretchMin,setStretchMin]=useState("0"),[stretchMax,setStretchMax]=useState("255");
 const [ogrIndex,setOgrIndex]=useState("0"),[fromCrs,setFromCrs]=useState("4326"),[toCrs,setToCrs]=useState("3857"),[xyText,setXyText]=useState("[[106.7,11]]"),[band,setBand]=useState("1");
 const [persisted,setPersisted]=useState<PersistentAsset[]>(session?.assets??[]),[bulkName,setBulkName]=useState("Import NDJSON"),[fileLayer,setFileLayer]=useState("Nhập tệp"),[fileEpsg,setFileEpsg]=useState(""),[fileFormat,setFileFormat]=useState<VectorFileFormat>("zip"),[exportEpsg,setExportEpsg]=useState("4326");
 const [asset,setAsset]=useState<UnifiedAsset>(),[assetKind,setAssetKind]=useState<UnifiedAssetKind>("cad"),[assetEpsg,setAssetEpsg]=useState("4326"),[assetChunk,setAssetChunk]=useState("0"),[assetWindow,setAssetWindow]=useState("0,0,256,256"),[assetBounds,setAssetBounds]=useState(""),[assetLod,setAssetLod]=useState("0"),[assetPreview,setAssetPreview]=useState(""),[rasterImage,setRasterImage]=useState("");
 const [displays,setDisplays]=useState<WorkspaceDisplay[]>([]);
 const [message,setMessage]=useState(""),[executing,setBusy]=useState(false),[ready,setReady]=useState(false);const busy=executing||write.phase!=="idle";
 useEffect(()=>{onBusy(busy);return ()=>onBusy(false)},[busy,onBusy]);
 useEffect(()=>{if(mode==="cad")setAssetKind("cad");else if(mode==="scene")setAssetKind("glb")},[mode]);
 const active=useRef(opened),locked=useRef(false),alive=useRef(true),map=useRef<maplibregl.Map|undefined>(undefined);
 const refreshEpoch=useRef(0);
 const scheduler=useRef(new RenderScheduler()).current;
 const renderScope=useRef("");const allowed=useRef<{handle:string;revision:string;layers:Set<string>;asset?:UnifiedAsset;style:typeof tiffStyle;encoding:"mvt"|"mlt"}|undefined>(undefined);
 const nativeVector=useRef<ReturnType<typeof createNativeVectorMap>|undefined>(undefined);
 const [picked,setPicked]=useState<GeoJSON.Feature>();const [snap,setSnap]=useState<ReturnType<typeof canonicalSnap>>();const [pickedLayer,setPickedLayer]=useState("");const vertexEdit=editState.mode==="vertex";
 const setVertexEdit=async(value:boolean|((previous:boolean)=>boolean))=>{
  if(fence.getSnapshot().phase!=="idle")return;
  const next=typeof value==="function"?value(editor.getSnapshot().mode==="vertex"):value;
  if(!next){editor.setMode(null);return}
  if(!picked||picked.geometry.type==="GeometryCollection")return;
  if(editor.valueRef.current.batch!==emptyBatch&&editor.valueRef.current.batch.trim()!==""&&!(await uiConfirm("Thay bản nháp hiện tại bằng bản nháp chỉnh đỉnh?")))return;
  if(fence.getSnapshot().phase!=="idle")return; // a save or sync started while the question was open
  editor.reset({batch:emptyBatch,geometry:structuredClone(picked.geometry),base:catalog?.revision??null},"vertex");
 };const [globe,setGlobe]=useState(false);const [layoutTitle,setLayoutTitle]=useState("Bản đồ OpenVietGIS"),[portrait,setPortrait]=useState(false);
 useEffect(()=>{const scope=opened&&catalog?opened.handle+":"+catalog.revision+":"+visibleLayers.join(",")+":"+asset?.id+":"+JSON.stringify(tiffStyle)+":"+tiffMap+":"+tileEncoding:"";renderScope.current=scope;scheduler.activate(scope);
 allowed.current=opened&&catalog?{handle:opened.handle,revision:catalog.revision,layers:new Set(tileMode?visibleLayers:[]),asset:asset?.kind==="mbtiles"||asset?.kind==="tiff"&&tiffMap?asset:undefined,style:tiffStyle,encoding:tileEncoding}:undefined;
 return()=>{scheduler.activate("");allowed.current=undefined;renderScope.current=""}},[opened,catalog,visibleLayers,asset,tiffStyle,tiffMap,tileMode,tileEncoding]);
 // A codec change invalidates tile requests but does not change the project revision or feature identity.
 useEffect(()=>{
  setPicked(undefined);setSnap(undefined);setVertexEdit(false);
 },[opened,catalog,visibleLayers,asset,tiffStyle,tiffMap,tileMode]);

 const refresh=async(h:string)=>{const epoch=++refreshEpoch.current;scheduler.activate("");allowed.current=undefined;renderScope.current="";const c=await unified.catalog(h);const a=await unifiedAssets.list(h);if(alive.current&&active.current?.handle===h&&epoch===refreshEpoch.current){setPersisted(a);setCatalog(c);setVisibleLayers(v=>{const a=v.filter(id=>c.layers.some(l=>l.id===id));return a.length?a:c.layers.slice(0,1).map(l=>l.id)});setLayer(l=>c.layers.some(x=>x.id===l)?l:c.layers[0]?.id??"");setCursor(null);setRows([]);queryLayer.current="";for(const id of ["edit-preview","processing-preview"])(map.current?.getSource(id) as GeoJSONSource|undefined)?.setData({type:"FeatureCollection",features:[]});(map.current?.getSource("features") as GeoJSONSource|undefined)?.setData({type:"FeatureCollection",features:[]})}};
 const run=async(f:()=>Promise<void>,reconcile=false)=>{if(locked.current||(!reconcile&&fence.getSnapshot().phase!=="idle"))return;locked.current=true;setBusy(true);setMessage("");try{await f()}catch(e){if(alive.current)setMessage(String(e))}finally{locked.current=false;if(alive.current)setBusy(false)}};
 const open=async(id:string)=>{
   if(fence.getSnapshot().phase!=="idle")throw Error("Phải xác minh giao dịch trước khi đổi dự án.");if(opened?.id===id){onPick(false);return;}
   if(opened&&(vertexEdit||batch.trim()!==''&&batch!=='{"edits":[],"links":[]}')&&!(await uiConfirm("Chuyển dự án và bỏ nháp chưa ghi?")))return;
   await activate(id);
 };
 useEffect(()=>{
   alive.current=true;
   void nativeProviders.status().then(value=>{if(alive.current)setNative(value)}).catch(error=>{if(alive.current)setMessage(String(error))});
   return()=>{alive.current=false};
 },[]);
 useEffect(()=>{
   if(!pickingProject)return;
   let current=true;
   setProjects([]);setPickerError("");setListing(true);
   void unified.list().then(items=>{if(current)setProjects(items)})
     .catch(error=>{if(current)setPickerError("Không đọc được danh sách dự án. "+String(error))})
     .finally(()=>{if(current)setListing(false)});
   return()=>{current=false};
 },[pickingProject]);
 const pickProject=(id:string)=>void run(async()=>{
   setPickerError("");
   try{await open(id)}catch(error){if(alive.current)setPickerError("Không mở được dự án. "+String(error))}
 });
 const readRenderTile=async(url:string,abort:AbortSignal)=>{
  const t=parseTile(url),a=allowed.current,scope=renderScope.current;
  if(!a||t.handle!==a.handle||t.revision!==a.revision)throw Error("STALE_RESOURCE");
  if(t.kind==="vector"&&t.format!==a.encoding)throw Error("INVALID_TILE_FORMAT");
  if(t.kind==="vector"?!a.layers.has(t.id):a.asset?.id!==t.id||a.asset.kind!==(t.kind==="tiff"?"tiff":"mbtiles"))throw Error("RESOURCE_NOT_GRANTED");
  const c=map.current?.getCenter(),n=2**t.z;
  const cx=c?(c.lng+180)/360*n:NaN,cy=c?(1-Math.asinh(Math.tan(Math.max(-85.051129,Math.min(85.051129,c.lat))*Math.PI/180))/Math.PI)/2*n:NaN;
  const d=Math.hypot(t.x+.5-cx,t.y+.5-cy),priority=d<=1.5?3:d<=3?2:1;
  return scheduler.read(scope,url,abort,signal=>t.kind==="vector"?unified.tile(t.handle,t.id,t.revision,t.z,t.x,t.y,signal,a.encoding):unifiedAssets.renderRaster(t.handle,t.id,t.revision,t.z,t.x,t.y,t.kind==="tiff"?a.style.band:null,t.kind==="tiff"?[a.style.min,a.style.max]:null,signal),priority);
 };
 useEffect(()=>{if(!mapHost)return;setReady(false);
 maplibregl.addProtocol("ovgwork",async(params,abort)=>({data:await readRenderTile(params.url,abort.signal)}));
 const m=new maplibregl.Map({container:mapHost,trackResize:false,style:{version:8,sources:{},layers:[{id:"background",type:"background",paint:{"background-color":"#eef2f4"}}]},center:[106.7,11],zoom:6,renderWorldCopies:false,maxTileCacheSize:128});map.current=m;m.on("load",()=>{m.addSource("features",{type:"geojson",data:{type:"FeatureCollection",features:[]}});m.addSource("assets",{type:"geojson",data:{type:"FeatureCollection",features:[]}});for(const source of ["processing-preview","edit-preview"]){m.addSource(source,{type:"geojson",data:{type:"FeatureCollection",features:[]}});m.addLayer({id:source+"-fill",source,type:"fill",filter:["==",["geometry-type"],"Polygon"],paint:{"fill-color":"#d97515","fill-opacity":.25}});m.addLayer({id:source+"-line",source,type:"line",filter:["in",["geometry-type"],["literal",["LineString","Polygon"]]],paint:{"line-color":"#d97515","line-width":3}});m.addLayer({id:source+"-point",source,type:"circle",filter:["==",["geometry-type"],"Point"],paint:{"circle-color":"#d97515","circle-radius":6}});}m.addLayer({id:"fill",source:"features",type:"fill",filter:["==",["geometry-type"],"Polygon"],paint:{"fill-color":"#1976a3","fill-opacity":.25}});m.addLayer({id:"line",source:"features",type:"line",filter:["in",["geometry-type"],["literal",["Polygon","LineString"]]],paint:{"line-color":"#1976a3","line-width":2}});m.addLayer({id:"point",source:"features",type:"circle",filter:["==",["geometry-type"],"Point"],paint:{"circle-color":"#1976a3","circle-radius":5}});m.addLayer({id:"asset-fill",source:"assets",type:"fill",filter:["==",["geometry-type"],"Polygon"],paint:{"fill-color":"#8548b5","fill-opacity":.25}});m.addLayer({id:"asset-line",type:"line",source:"assets",filter:["==",["geometry-type"],"LineString"],paint:{"line-color":"#8548b5","line-width":2}});m.addLayer({id:"asset-point",type:"circle",source:"assets",filter:["==",["geometry-type"],"Point"],paint:{"circle-color":"#8548b5","circle-radius":3}});setReady(true)});m.on("error",e=>{if(alive.current)setMessage(String(e.error))});m.addControl(new maplibregl.NavigationControl());const stopResize=observeMapSize(mapHost,m);return()=>{stopResize();map.current=undefined;m.remove();maplibregl.removeProtocol("ovgwork");scheduler.activate("")}},[mapHost]);
 useEffect(()=>{
  const m=map.current;if(!m||!ready)return;
  for(const suffix of ["fill","line","point"])m.setLayoutProperty(suffix,"visibility",tileMode?"none":"visible");
  if(!tileMode||!opened||!catalog)return;
  const ids=visibleLayers.filter(id=>catalog.layers.some(l=>l.id===id));
  const style=vectorStyle(ids,opened.handle,catalog.revision,tileEncoding,"ovgwork://v1");
  for(const [id,source] of Object.entries(style.sources))m.addSource(id,source);
  for(const paint of style.layers)m.addLayer(paint,"processing-preview-fill");
  return()=>{
   if(map.current!==m)return;
   for(const paint of style.layers)if(m.getLayer(paint.id))m.removeLayer(paint.id);
   for(const id of Object.keys(style.sources))if(m.getSource(id))m.removeSource(id);
  };
 },[ready,tileMode,opened,catalog,visibleLayers,tileEncoding]);
 useEffect(()=>{
  const m=map.current;
  if(!m||!mapHost||!ready||!tileMode||!opened||!catalog||asset||tileEncoding!=="mlt"||!nativeWebGpuAvailable())return;
  const ids=visibleLayers.filter(id=>catalog.layers.some(l=>l.id===id));
  if(!ids.length)return;
  const nativeStyle=vectorStyle(ids,opened.handle,catalog.revision,"mlt",nativeTileOrigin);
  const canvas=document.createElement("canvas");
  canvas.className="ovg-native-vector-surface";
  canvas.hidden=true;
  canvas.setAttribute("aria-hidden","true");
  mapHost.prepend(canvas);
  const renderer=createNativeVectorMap({
   canvas,scale:m.getPixelRatio(),readTile:readRenderTile,
   style:{version:8,sources:nativeStyle.sources,layers:[{id:"background",type:"background",paint:{"background-color":mapBackground}},...nativeStyle.layers]},
   visible(enabled){
    canvas.hidden=!enabled;
    nativeVector.current=enabled?renderer:undefined;
    if(map.current!==m)return;
    m.setPaintProperty("background","background-opacity",enabled?0:1);
    for(const {id} of nativeStyle.layers)if(m.getLayer(id))m.setLayoutProperty(id,"visibility",enabled?"none":"visible");
    mapHost.dataset.vectorRenderer=enabled?"maplibre-native":"maplibre-gl";
   },
   failed(error){if(alive.current)setMessage("Bản đồ đang dùng renderer tương thích. "+String(error))},
  });
  const update=()=>{
   const bounds=m.getBounds();
   if(bounds.getWest() < -180 || bounds.getEast() > 180 || m.getPitch() > 60){renderer.update();return;}
   const center=m.getCenter();
   renderer.update({width:mapHost.clientWidth,height:mapHost.clientHeight,longitude:center.lng,latitude:center.lat,zoom:m.getZoom(),bearing:m.getBearing(),pitch:m.getPitch()});
  };
  m.on("move",update);m.on("resize",update);update();
  return()=>{m.off("move",update);m.off("resize",update);renderer.close();canvas.remove();};
 },[mapHost,ready,tileMode,opened,catalog,visibleLayers,asset,tileEncoding]);
 useEffect(()=>{
  const m=map.current;if(!ready||!m)return;
  (m.getSource("assets") as GeoJSONSource|undefined)?.setData({type:"FeatureCollection",features:[]});
  if(!opened||!catalog||!asset)return;
  if(asset.kind!=="mbtiles"&&!(asset.kind==="tiff"&&tiffMap))return;
  const url=`ovgwork://v1/${opened.handle}/revisions/${catalog.revision}/${asset.kind==="tiff"?"tiff":"raster"}/${asset.id}/{z}/{x}/{y}.png`;
  m.addSource("asset-raster",{type:"raster",tiles:[url],tileSize:256,maxzoom:22});
  m.addLayer({id:"asset-raster",source:"asset-raster",type:"raster"},"fill");
  return()=>{if(map.current!==m)return;if(m.getLayer("asset-raster"))m.removeLayer("asset-raster");if(m.getSource("asset-raster"))m.removeSource("asset-raster")};
 },[opened,catalog,asset,ready,tiffMap,tiffStyle]);
 useEffect(()=>{
  const m=map.current;if(!m||!ready||!opened||!catalog)return;
  let current=true,serial=0;
  const click=async(e:maplibregl.MapMouseEvent)=>{
   if(fence.getSnapshot().phase!=="idle"||editor.getSnapshot().mode==="vertex")return;const n=++serial;
   try{
    const renderer=nativeVector.current;
    let hit=renderer?await renderer.pick(e.point):undefined;
    if(!current||n!==serial||active.current?.handle!==opened.handle)return;
    if(renderer&&renderer!==nativeVector.current)hit=undefined;
    if(hit===undefined){
     if(nativeVector.current)return; // A frame for this camera is still pending.
     const feature=m.queryRenderedFeatures(e.point).find(v=>v.layer.id.startsWith("unified-")&&typeof v.properties?.stable_id==="string");
     hit=feature?{source:feature.source,id:feature.properties.stable_id}:null;
    }
    setSnap(undefined);
    const id=hit?.source.startsWith("unified-")?hit.source.slice(8):undefined;
    if(hit&&id&&allowed.current?.layers.has(id)){const row=await unified.feature(opened.handle,id,hit.id,catalog.revision);
     if(current&&n===serial&&active.current?.handle===opened.handle){setPicked(row);setPickedLayer(id);setLayer(id);setSourceId(String(row.id))}
    }else setPicked(undefined);
    const corners=[[-10,-10],[-10,10],[10,-10],[10,10]].map(([dx,dy])=>m.unproject([e.point.x+dx!,e.point.y+dy!]));
    const bbox:[number,number,number,number]=[Math.min(...corners.map(p=>p.lng)),Math.min(...corners.map(p=>p.lat)),Math.max(...corners.map(p=>p.lng)),Math.max(...corners.map(p=>p.lat))];
    const layers=[...(allowed.current?.layers??[])];if(!layers.length)return;
    const r=await unified.snapCandidates(opened.handle,catalog.revision,layers,bbox,null);
    if(current&&n===serial&&active.current?.handle===opened.handle)setSnap(canonicalSnap(r.rows.map(r=>r.geometry),[e.point.x,e.point.y],p=>{const q=m.project(p);return [q.x,q.y]},p=>{const q=m.unproject(p);return [q.lng,q.lat]}))
   }catch(error){if(current&&n===serial)setMessage(String(error))}

  };
  m.on("click",click);return()=>{current=false;m.off("click",click)}
 },[ready,opened,catalog]);
 useEffect(()=>{
  const m=map.current;if(!m||!picked||!opened||!catalog||!vertexEdit||picked.geometry.type==="GeometryCollection")return;
  let live=true;let markers:maplibregl.Marker[]=[];const row=picked,geometry=editor.valueRef.current.geometry;if(!geometry)return;
  (m.getSource("edit-preview") as GeoJSONSource|undefined)?.setData({type:"FeatureCollection",features:[{...row,geometry}]});
  try{for(const v of vertices(geometry)){
   const node=document.createElement("button");node.className="ovg-vertex-handle";node.type="button";node.style.cssText="width:12px;height:12px;background:white;border:2px solid #1976a3;border-radius:50%";node.title="Kéo đỉnh";
   const marker=new maplibregl.Marker({element:node,draggable:true}).setLngLat(v.xy).addTo(m);markers.push(marker);
   marker.on("dragend",async()=>{
    if(!live||fence.getSnapshot().phase!=="idle"||!editor.valueRef.current.geometry)return;const q=marker.getLngLat();let point:[number,number]=[q.lng,q.lat];
    const old=vertices(editor.valueRef.current.geometry!).find(x=>JSON.stringify(x.path)===JSON.stringify(v.path))?.xy??v.xy;marker.setDraggable(false);
    try{
     const pixel=m.project(point),corners=[[-10,-10],[-10,10],[10,-10],[10,10]].map(([dx,dy])=>m.unproject([pixel.x+dx!,pixel.y+dy!]));
     const bbox:[number,number,number,number]=[Math.min(...corners.map(p=>p.lng)),Math.min(...corners.map(p=>p.lat)),Math.max(...corners.map(p=>p.lng)),Math.max(...corners.map(p=>p.lat))];
     const layers=[...(allowed.current?.layers??[])];
     if(layers.length){const r=await unified.snapCandidates(opened.handle,catalog.revision,layers,bbox,{layer:pickedLayer,feature:String(row.id)});
      if(!live||fence.getSnapshot().phase!=="idle"||!editor.valueRef.current.geometry)return;
      const hit=canonicalSnap(r.rows.map(r=>r.geometry),[pixel.x,pixel.y],p=>{const v=m.project(p);return [v.x,v.y]},p=>{const v=m.unproject(p);return [v.lng,v.lat]});if(hit){point=hit.point;setSnap(hit)}
     }
     if(!live||fence.getSnapshot().phase!=="idle"||!editor.valueRef.current.geometry)return;
     const next=moveVertex(editor.valueRef.current.geometry!,v,point);
     const text=JSON.stringify({edits:[{layer:pickedLayer,feature:String(row.id),expected:row.properties?.revision,geometry:next,attributes:row.properties?.attributes}],links:[]},null,2);
     if(!editor.record({batch:text,geometry:next,base:editor.valueRef.current.base}))return;
     marker.setLngLat(point);
     const draft={...row,geometry:next};(m.getSource("edit-preview") as GeoJSONSource|undefined)?.setData({type:"FeatureCollection",features:[draft]});
    }catch(e){if(live){setMessage(String(e));marker.setLngLat(old)}}finally{if(live)marker.setDraggable(true)}

   });
  }}catch(e){setMessage(String(e));markers.forEach(v=>v.remove());markers=[]}
  return()=>{live=false;markers.forEach(v=>v.remove())}
 },[vertexEdit,picked,pickedLayer,opened,catalog,editState.history.present.geometry]);
 const fitTiff=()=>{
  if(asset?.kind!=="tiff"||!asset.metadata||!map.current)return;
  const a=asset.metadata;const [x,dx,rx,y,ry,dy]=a.geotransform;
  if(x===undefined||dx===undefined||rx!==0||y===undefined||ry!==0||dy===undefined||dx<=0||dy>=0||![4326,3857].includes(a.epsg??0))throw Error("MAP_TILE_REQUIRES_NORTH_UP_4326_OR_3857");
  const xy=(u:number,v:number):[number,number]=>a.epsg===4326?[u,v]:[u/6378137*180/Math.PI,Math.atan(Math.sinh(v/6378137))*180/Math.PI];
  const sw=xy(x,y+dy*a.height),ne=xy(x+dx*a.width,y);
  if([...sw,...ne].some(n=>!Number.isFinite(n))||sw[0]< -180||ne[0]>180||sw[1]< -85.051129||ne[1]>85.051129)throw Error("RASTER_EXTENT_UNSUPPORTED");
  map.current.fitBounds([sw,ne],{padding:24,duration:0});
 };
 const assetCrs=()=>{
  const epsg=assetKind==="cad"?4326:["las","laz","copc"].includes(assetKind)?Number(assetEpsg):null;
  if(epsg!==null&&(!Number.isInteger(epsg)||epsg<=0||epsg>4294967295))throw Error("INVALID_CRS");return epsg;
 };
 const attachAsset=async()=>{
  if(!opened||!catalog)return;
  const epsg=assetCrs();
  if(assetKind==="cad"&&!(await uiConfirm("Xác nhận DXF POINT/LINE XY dùng WGS84?")))return;
  const a=await unifiedAssets.attach(opened.handle,assetKind,epsg,catalog.revision);
  if(a){await refresh(opened.handle);setMessage("Đã lưu tài nguyên "+a.id+" vào SQLite")}
 };
 const restoreAsset=async(id:string)=>{
  if(!opened)return;
  if(asset?.id===id)return;
  if(asset){await unifiedAssets.close(opened.handle,asset.id);setAsset(undefined)}
  const a=await unifiedAssets.reopen(opened.handle,id);setAsset(a);setTiffMap(false);setAssetChunk("0");setAssetPreview(JSON.stringify(a,null,2));setRasterImage("");
  if(a.kind==="tiff"&&a.metadata)setAssetWindow("0,0,"+Math.min(256,a.metadata.width)+","+Math.min(256,a.metadata.height));
 };
 const loadAsset=async()=>{
  if(!opened)return;
  const epsg=assetKind==="cad"?4326:["las","laz","copc"].includes(assetKind)?Number(assetEpsg):null;
  if(epsg!==null&&(!Number.isInteger(epsg)||epsg<=0||epsg>4294967295))throw Error("INVALID_CRS");
  if(assetKind==="cad"&&!(await uiConfirm("Xác nhận DXF POINT/LINE XY dùng WGS84?")))return;
  if(asset){await unifiedAssets.close(opened.handle,asset.id);setAsset(undefined)}
  const a=await unifiedAssets.open(opened.handle,assetKind,epsg);if(a){setAsset(a);setAssetChunk("0");setAssetPreview(JSON.stringify(a,null,2));setRasterImage("");if(a.kind==="tiff"&&a.metadata)setAssetWindow("0,0,"+Math.min(256,a.metadata.width)+","+Math.min(256,a.metadata.height))}
 };
 const readAsset=async()=>{
  if(!opened||!asset||!map.current)return;
  const m=map.current;const b=m.getBounds();let q:AssetRead={};
  if(asset.kind==="cad")q={bbox:[Math.max(-180,b.getWest()),Math.max(-90,b.getSouth()),Math.min(180,b.getEast()),Math.min(90,b.getNorth())]};
  else if(asset.kind==="tiff"){
   const p=assetWindow.split(",").map(Number);if(p.length!==4||p.some(n=>!Number.isSafeInteger(n)||n<0)||p[2]===0||p[3]===0)throw Error("INVALID_WINDOW");
   q={pixel:p as [number,number,number,number],shape:[256,256],band:Number(band)};
  }else if(asset.kind==="copc"&&assetBounds.trim()){
   const a=assetBounds.split(",").map(Number);if(a.length!==6||a.some(n=>!Number.isFinite(n)))throw Error("INVALID_BOUNDS");q={bounds:a as [number,number,number,number,number,number],level:Number(assetLod)};
  }else{const n=Number(assetChunk);if(!Number.isInteger(n)||n<0||n>4294967295)throw Error("INVALID_CHUNK");q={chunk:n}}
  const raw=await unifiedAssets.read(opened.handle,asset.id,q);
  if(asset.kind==="cad"){
   const v=JSON.parse(new TextDecoder("utf-8",{fatal:true}).decode(raw)) as GeoJSON.FeatureCollection;
   (m.getSource("assets") as GeoJSONSource).setData(v);setAssetPreview(v.features.length+" đối tượng CAD trong khung nhìn");
  }else if(["las","laz","copc"].includes(asset.kind)){
   if(raw.byteLength%24!==0)throw Error("INVALID_POINT_CHUNK");const d=new DataView(raw);const pts:GeoJSON.Feature[]=[];
   for(let i=0;i<raw.byteLength;i+=24){const x=d.getFloat64(i,true),y=d.getFloat64(i+8,true),z=d.getFloat64(i+16,true);
    if(asset.epsg===4326&&Math.abs(x)<=180&&Math.abs(y)<=90)pts.push({type:"Feature",geometry:{type:"Point",coordinates:[x,y]},properties:{z}})}
   (m.getSource("assets") as GeoJSONSource).setData({type:"FeatureCollection",features:pts});setAssetPreview(raw.byteLength/24+" điểm XYZ; chỉ hiển thị 2D khi EPSG:4326; "+pts.length+" điểm trên bản đồ");
  }else if(asset.kind==="tiff"){
   if(raw.byteLength!==256*256*4)throw Error("INVALID_RASTER");
   const d=new DataView(raw);let min=Infinity,max=-Infinity;for(let i=0;i<raw.byteLength;i+=4){const v=d.getFloat32(i,true);if(Number.isFinite(v)){min=Math.min(min,v);max=Math.max(max,v)}}
   const canvas=document.createElement("canvas");canvas.width=256;canvas.height=256;const ctx=canvas.getContext("2d");if(!ctx)throw Error("CANVAS_UNAVAILABLE");const img=ctx.createImageData(256,256);
   for(let i=0;i<raw.byteLength;i+=4){const v=d.getFloat32(i,true);const g=Number.isFinite(v)?Math.round(255*(v-min)/(max-min||1)):0;img.data[i]=g;img.data[i+1]=g;img.data[i+2]=g;img.data[i+3]=Number.isFinite(v)?255:0}
   ctx.putImageData(img,0,0);setRasterImage(canvas.toDataURL("image/png"));setAssetPreview("Window 256×256 · min "+min+" · max "+max+" (preview pixel, không phải lớp đã reproject)");
  }else setAssetPreview("GLB "+raw.byteLength+" byte; renderer 3D thuộc Wave 3");
 };
 const layoutLegend=()=>{
  const items=tileMode?visibleLayers.map(id=>({label:catalog?.layers.find(l=>l.id===id)?.name??id,lineId:"unified-"+id+"-line"})):queryLayer.current?[{label:catalog?.layers.find(l=>l.id===queryLayer.current)?.name??"Trang truy vấn",lineId:"line"}]:[];
  if(map.current?.getLayer("asset-raster"))items.push({label:"Raster cục bộ",lineId:""});
  if(assetPreview&&asset&&["cad","las","laz","copc"].includes(asset.kind))items.push({label:"Tài nguyên "+asset.kind.toUpperCase(),lineId:"asset-line"});
  // The export explicitly includes current drafts, not only canonical layers.
  items.push({label:"Nháp / preview (nếu có)",lineId:"edit-preview-line"});
  return items;
 };
 const query=async(next:boolean)=>{
  if(!opened||!catalog||!layer||!map.current)return;
  const b=map.current.getBounds();const bbox:[number,number,number,number]=[Math.max(-180,b.getWest()),Math.max(-90,b.getSouth()),Math.min(180,b.getEast()),Math.min(90,b.getNorth())];
  const plan:UnifiedPlan={layer,bbox,filters:JSON.parse(filter),relation:relation?{relation,source:sourceId}:null};
  const r=await unified.query(opened.handle,plan,next?cursor:null,catalog.revision);
  queryLayer.current=layer;setRows(r.data.features);setCursor(r.next);(map.current.getSource("features") as GeoJSONSource).setData(r.data);setMessage("Trang: "+r.data.features.length+" đối tượng; quét "+r.scanned+(r.next?" · còn trang":""));
 };
 const apply=async()=>{
  if(!opened||!catalog)return;
  // The native store checks a hash of the complete batch before its revision
  // precondition, and returns the stored receipt for an exact replay.
  editor.setLocked(true);
  try{
   const r=await fence.send(opened.id,()=>{
    const draft=editor.valueRef.current;
    if(!draft.base||draft.base!==catalog.revision)throw Error("Revision bản nháp đã thay đổi. Giữ bản nháp để đối chiếu, hoặc hủy rõ ràng trước khi tạo giao dịch mới.");
    const parsed=JSON.parse(draft.batch) as Pick<UnifiedBatch,"edits"|"links">;
    if(!Array.isArray(parsed.edits)||!Array.isArray(parsed.links)||!parsed.edits.length&&!parsed.links.length)throw Error("Chưa có giao dịch hợp lệ.");
    return {edits:parsed.edits,links:parsed.links,operation:crypto.randomUUID(),expected_project:draft.base};
   },input=>unified.apply(opened.handle,input),"exact-replay",(reply,input)=>{
    if(!/^\d+$/.test(reply.revision)||BigInt(reply.revision)!==BigInt(input.expected_project)+1n||!Array.isArray(reply.features)||reply.features.length!==input.edits.length)throw Error("Biên nhận native không khớp.");
    const expected=new Map(input.edits.map(e=>[e.layer+":"+e.feature,e.expected]));
    const seen=new Set<string>();
    for(const [layer,feature,rev] of reply.features){const key=layer+":"+feature,prior=expected.get(key);if(prior===undefined||seen.has(key)||!/^\d+$/.test(rev)||BigInt(rev)!==BigInt(prior)+1n)throw Error("Biên nhận feature không khớp.");seen.add(key)}
   });
   editor.setLocked(false);editor.reset({batch:emptyBatch,geometry:null,base:null},null);
   // Receipt is known even if reloading the map subsequently fails.
   setMessage("Đã commit revision "+r.revision);
   try{await refresh(opened.handle)}catch(e){setMessage("Đã commit revision "+r.revision+"; chưa tải lại dữ liệu: "+String(e))}
  }finally{editor.setLocked(fence.getSnapshot().phase!=="idle")}
 };
 const option=(id:string)=>catalog?.layers.find(l=>l.id===id)?.name??id;
 const controls=<div className="ovg-local-tools"><strong>Kho thống nhất · thử nghiệm (dự án mới)</strong>
 <button disabled={busy} onClick={()=>void run(async()=>setDisplays(await desktop.displays()))}>Màn hình</button>{displays.map(d=><button key={JSON.stringify(d.key)} disabled={busy||d.current} onClick={()=>void run(async()=>{await desktop.moveDisplay(d.key);setDisplays(await desktop.displays())})}>{d.name} · {d.key.width}×{d.key.height}{d.current?" (hiện tại)":""}</button>)}
 <button disabled={busy} onClick={()=>void run(async()=>{const p=await unified.create();await open(p.id)})}>Tạo dự án ACID</button><button disabled={busy} onClick={()=>void run(async()=>{if(!(await uiConfirm("Khôi phục hoặc nhập bản SQLite thống nhất vào dự án mới? Không ghi đè nguồn.")))return;const p=await unified.restore();if(p)await open(p.id)})}>Khôi phục / nhập kho thống nhất</button>
 <button type="button" disabled={busy} onClick={()=>onPick(true)}>Mở dự án</button>
 {opened&&<span title={opened.id}>Dự án {opened.id.slice(0,8)}</span>}
 {opened&&catalog&&<><span>Revision {catalog.revision}</span><button disabled={busy} onClick={()=>void run(async()=>{if(await unified.backup(opened.handle,catalog.revision))setMessage("Đã sao lưu kho thống nhất")})}>Sao lưu SQLite</button><button disabled={!ready||busy} aria-pressed={tileMode} onClick={()=>{if(!visibleLayers.length&&layer)setVisibleLayers([layer]);setTileMode(v=>!v)}}>{tileEncoding.toUpperCase()} nhiều lớp</button>{tileMode&&catalog.layers.map(l=><label key={l.id}><input type="checkbox" checked={visibleLayers.includes(l.id)} onChange={()=>setVisibleLayers(v=>v.includes(l.id)?v.filter(x=>x!==l.id):v.length<8?[...v,l.id]:v)}/>{l.name}</label>)}<button disabled={busy} onClick={()=>void run(()=>refresh(opened.handle))}>Đọc lại</button>
 <input aria-label="Tên lớp" value={name} onChange={e=>setName(e.target.value)}/><button disabled={busy||!name.trim()} onClick={()=>void run(async()=>{await unified.addLayer(opened.handle,name,catalog.revision);setName("");await refresh(opened.handle)})}>Tạo lớp</button>
 <select aria-label="Lớp truy vấn" value={layer} onChange={e=>{setLayer(e.target.value);setCursor(null)}}>{catalog.layers.map(l=><option key={l.id} value={l.id}>{l.name}</option>)}</select>
 <button disabled={busy||!layer||!ready} onClick={()=>void run(()=>query(false))}>Truy vấn khung nhìn</button><button disabled={busy||!layer} onClick={()=>void run(async()=>{const r=await unified.importGeoJSON(opened.handle,layer,catalog.revision);if(r){await refresh(opened.handle);setMessage("Đã nhập GeoJSON, revision "+r.revision)}})}>Nhập GeoJSON (≤64)</button><button disabled={busy||!layer} onClick={()=>void run(async()=>{const n=await unified.exportGeoJSON(opened.handle,layer,catalog.revision);if(n!==null)setMessage("Đã xuất "+n+" đối tượng")})}>Xuất GeoJSON</button><button disabled={busy||!cursor} onClick={()=>void run(()=>query(true))}>Trang tiếp</button>
 <button disabled={busy} onClick={()=>void run(async()=>{if(!(await uiConfirm("Bù trừ giao dịch feature/link cuối cùng?")))return;await unified.compensate(opened.handle,crypto.randomUUID(),catalog.revision);await refresh(opened.handle)})}>Undo / bù trừ</button></>}
 </div>;
 const mapPanel=<div ref={setMapHost} className="ovg-local-map" aria-label="Bản đồ kho thống nhất"/>;
 const exportBase=()=>nativeVector.current?.captureForExport();
 const tools=opened&&catalog&&<><button onClick={()=>setGlobe(v=>!v)} aria-pressed={globe}>Địa cầu 3D offline</button>
 {map.current&&ready&&<FrameProbePanel key={opened.handle+":"+catalog.revision} map={map.current} scheduler={scheduler}/>}
 <details><summary>Print layout A4 · PNG / PDF</summary><label>Tiêu đề <input value={layoutTitle} maxLength={100} onChange={e=>setLayoutTitle(e.target.value)}/></label><label><input type="checkbox" checked={portrait} onChange={e=>setPortrait(e.target.checked)}/> A4 dọc</label>
 <button disabled={busy||!ready} onClick={()=>void run(async()=>{if(!map.current)return;if(!(await uiConfirm("Xuất khung nhìn hiện tại, gồm các lớp và bản nháp đang hiển thị, vào tệp PNG A4?")))return;const png=await exportMapLayout(map.current,layoutTitle,catalog.revision,layoutLegend(),portrait,"png",undefined,exportBase);if(await unified.exportLayout(opened.handle,catalog.revision,png))setMessage("Đã xuất khung A4 PNG")})}>Xuất PNG A4</button>
 <button disabled={busy||!ready} onClick={()=>void run(async()=>{if(!map.current||!(await uiConfirm("Xuất khung nhìn hiện tại thành PDF A4 raster để in?")))return;const jpg=await exportMapLayout(map.current,layoutTitle,catalog.revision,layoutLegend(),portrait,"jpeg",undefined,exportBase);if(await unified.exportLayoutPdf(opened.handle,catalog.revision,jpg))setMessage("Đã xuất PDF A4; mở bằng trình đọc PDF để in")})}>Xuất PDF A4</button></details>
 {!picked&&snap&&<p>Snap {snap.kind}: {snap.point.join(", ")} <button disabled={busy||vertexEdit||!layer} onClick={()=>setBatch(JSON.stringify({edits:[{layer,feature:crypto.randomUUID(),expected:"0",geometry:{type:"Point",coordinates:snap.point},attributes:{}}],links:[]},null,2))}>Tạo nháp điểm</button></p>}{picked&&<details open><summary>Đối tượng đã chọn · {String(picked.id)}</summary><pre>{JSON.stringify(picked.properties,null,2)}</pre>{snap&&<><output>Snap {snap.kind} (≤10 px): {snap.point.join(", ")}</output><button disabled={busy||vertexEdit||!layer} onClick={()=>setBatch(JSON.stringify({edits:[{layer,feature:crypto.randomUUID(),expected:"0",geometry:{type:"Point",coordinates:snap.point},attributes:{}}],links:[]},null,2))}>Tạo nháp điểm tại snap</button></>}<button disabled={busy||vertexEdit} onClick={()=>setBatch(JSON.stringify({edits:[{layer:pickedLayer,feature:String(picked.id),expected:picked.properties?.revision,geometry:picked.geometry,attributes:picked.properties?.attributes}],links:[]},null,2))}>Sửa hình học/thuộc tính gốc trong nháp</button><button disabled={busy} aria-pressed={vertexEdit} onClick={()=>setVertexEdit(v=>!v)}>{vertexEdit?"Kết thúc kéo đỉnh":"Kéo đỉnh trực tiếp"}</button><button onClick={()=>{if(fence.getSnapshot().phase!=="idle")return;setPicked(undefined);setSnap(undefined);setVertexEdit(false)}}>Bỏ chọn</button></details>}
 </>;
 const scene=opened&&catalog&&globe&&<DesktopCesiumPanel key={opened.handle+":"+catalog.revision+":"+asset?.id+":"+tiffMap+":"+JSON.stringify(tiffStyle)} handle={opened.handle} revision={catalog.revision} asset={asset?.kind==="mbtiles"||asset?.kind==="tiff"&&tiffMap?asset:undefined} style={tiffStyle} center={map.current?[map.current.getCenter().lng,map.current.getCenter().lat]:[106.7,11]}/>;
 const dataPanel=opened&&catalog&&<div className="ovg-local-table">


 <details><summary>Nhập dữ liệu lớn NDJSON</summary><p>Mỗi dòng một GeoJSON Feature WGS84 XY; tối đa 100.000 đối tượng, tạo lớp mới nguyên tử. Không dùng Undo cho thao tác nhập lớp.</p><input aria-label="Tên lớp nhập lớn" value={bulkName} onChange={e=>setBulkName(e.target.value)} maxLength={256}/><button disabled={busy||!bulkName.trim()} onClick={()=>void run(async()=>{const r=await unifiedAssets.importNDJSON(opened.handle,bulkName,catalog.revision);if(r){await refresh(opened.handle);setLayer(r.layer);setMessage("Đã nhập "+r.count+" đối tượng, revision "+r.revision)}})}>Chọn NDJSON</button></details>
 <details><summary>Tệp vector: Shapefile, KML/KMZ, CSV, FlatGeobuf, GeoParquet</summary><p>Nhập tạo lớp mới nguyên tử. CRS lấy từ tệp (.prj, KML, FGB, GeoParquet); tệp không ghi CRS (CSV, Shapefile thiếu .prj) phải chọn EPSG. Tọa độ được chuyển về WGS 84 bằng phép biến đổi đã duyệt.</p>
  <input aria-label="Tên lớp nhập tệp" value={fileLayer} onChange={e=>setFileLayer(e.target.value)} maxLength={256}/><input aria-label="EPSG nguồn (để trống nếu tệp có CRS)" placeholder="EPSG nguồn" inputMode="numeric" value={fileEpsg} onChange={e=>setFileEpsg(e.target.value)}/>
  <button disabled={busy||!fileLayer.trim()||(fileEpsg!==""&&!/^\d{4,5}$/.test(fileEpsg))} onClick={()=>void run(async()=>{const r=await unified.importFile(opened.handle,fileLayer,catalog.revision,fileEpsg?Number(fileEpsg):null,null);if(r){await refresh(opened.handle);setLayer(r.layer);setMessage("Đã nhập "+r.count+" đối tượng từ EPSG:"+r.source_epsg+(r.skipped?", bỏ qua "+r.skipped+" bản ghi không có hình học":"")+", revision "+r.revision)}})}>Chọn tệp vector</button>
  <select aria-label="Định dạng xuất tệp" value={fileFormat} onChange={e=>setFileFormat(e.target.value as VectorFileFormat)}>{([["zip","Shapefile (ZIP)"],["kml","KML"],["kmz","KMZ"],["csv","CSV (WKT)"],["fgb","FlatGeobuf"],["parquet","GeoParquet"],["dxf","DXF (CRS phẳng)"]] as [VectorFileFormat,string][]).map(([v,t])=><option key={v} value={v}>{t}</option>)}</select>
  <input aria-label="EPSG xuất" inputMode="numeric" value={exportEpsg} onChange={e=>setExportEpsg(e.target.value)}/>
  <button disabled={busy||!layer||!/^\d{4,5}$/.test(exportEpsg)} onClick={()=>void run(async()=>{const n=await unified.exportFile(opened.handle,layer,catalog.revision,fileFormat,Number(exportEpsg));if(n!==null)setMessage("Đã xuất "+n+" đối tượng ("+fileFormat+", EPSG:"+exportEpsg+")")})}>Xuất lớp ra tệp</button></details>
 <details><summary>Giao dịch nhiều lớp</summary><p>Layer ID: {catalog.layers.map(l=>l.name+": "+l.id).join(" · ")}</p><textarea aria-label="Batch edits links" rows={5} value={batch} disabled={busy||vertexEdit} onChange={e=>setBatch(e.target.value)}/><button disabled={busy||!editState.history.past.length} onClick={()=>editor.undo()}>Hoàn tác nháp</button><button disabled={busy||!editState.history.future.length} onClick={()=>editor.redo()}>Làm lại nháp</button><button disabled={busy} onClick={async()=>{if(await uiConfirm("Hủy bản nháp chưa gửi?")){editor.reset({batch:emptyBatch,geometry:null,base:null},null);(map.current?.getSource("edit-preview") as GeoJSONSource|undefined)?.setData({type:"FeatureCollection",features:[]})}}}>Hủy nháp</button><button disabled={executing} onClick={()=>void run(apply,true)}>{write.phase==="unknown"?"Đối soát đúng giao dịch":"Commit nguyên tử"}</button>{write.phase==="unknown"&&<p role="alert">Chưa nhận được biên nhận. Bản nháp và operation ID được khóa; chỉ đối soát đúng yêu cầu ban đầu.</p>}<button disabled={!layer||busy||vertexEdit} onClick={()=>setBatch(JSON.stringify({edits:[{layer,feature:crypto.randomUUID(),expected:"0",geometry:{type:"Point",coordinates:[106.7,11]},attributes:{}}],links:[]},null,2))}>Mẫu thêm điểm</button></details>
 <details><summary>Quan hệ và Virtual Layer</summary><select aria-label="Lớp nguồn" value={source} onChange={e=>setSource(e.target.value)}><option value="">Nguồn</option>{catalog.layers.map(l=><option key={l.id} value={l.id}>{l.name}</option>)}</select><select aria-label="Lớp đích" value={target} onChange={e=>setTarget(e.target.value)}><option value="">Đích</option>{catalog.layers.map(l=><option key={l.id} value={l.id}>{l.name}</option>)}</select><select aria-label="Cardinality" value={kind} onChange={e=>setKind(e.target.value)}><option value="one_one">1–1</option><option value="one_many">1–N</option><option value="many_many">N–N</option></select><button disabled={busy||!source||!target} onClick={()=>void run(async()=>{await unified.addRelation(opened.handle,source,target,kind,catalog.revision);await refresh(opened.handle)})}>Tạo quan hệ</button>
 <select aria-label="Lọc theo quan hệ" value={relation} onChange={e=>{setRelation(e.target.value);setCursor(null)}}><option value="">Không lọc quan hệ</option>{catalog.relations.map(r=><option key={r.id} value={r.id}>{option(r.source)} → {option(r.target)} · {r.id}</option>)}</select><input aria-label="Feature ID nguồn" value={sourceId} onChange={e=>{setSourceId(e.target.value);setCursor(null)}}/><textarea aria-label="Bộ lọc JSON" rows={3} value={filter} onChange={e=>{setFilter(e.target.value);setCursor(null)}}/></details>
 <details><summary>Tài nguyên CAD / Point Cloud / Raster</summary>
 <select aria-label="Loại tài nguyên" value={assetKind} onChange={e=>setAssetKind(e.target.value as UnifiedAssetKind)}>{["cad","las","laz","copc","glb","tiles3d","mbtiles","tiff"].map(k=><option key={k} value={k} disabled={k==="tiff"&&!native?.ogr_linked}>{k.toUpperCase()}</option>)}</select>
 <label>EPSG điểm <input value={assetEpsg} onChange={e=>setAssetEpsg(e.target.value)} maxLength={10}/></label><button disabled={busy||!ready} onClick={()=>void run(loadAsset)}>Mở tài nguyên</button><button disabled={busy||!ready} onClick={()=>void run(attachAsset)}>Lưu bản sao vào dự án</button>
 <p>Tài nguyên lưu trong SQLite (đi kèm backup)</p>
 {persisted.filter(a=>!a.kind.startsWith("cad-native-")).map(a=><div key={a.id}><span>{a.kind.toUpperCase()} · {(a.bytes/1048576).toFixed(1)} MiB · {a.id.slice(0,8)}</span><button disabled={busy||!ready} onClick={()=>void run(()=>restoreAsset(a.id))}>Mở lại</button><button disabled={busy} onClick={()=>void run(async()=>{if(!(await uiConfirm("Xóa bản sao tài nguyên trong dự án? File gốc không bị thay đổi.")))return;await unifiedAssets.detach(opened.handle,a.id,catalog.revision);if(asset?.id===a.id){setAsset(undefined);setAssetPreview("");setRasterImage("")}await refresh(opened.handle)})}>Gỡ khỏi dự án</button></div>)}

 {asset&&<><button disabled={busy} onClick={()=>void run(async()=>{await unifiedAssets.close(opened.handle,asset.id);setAsset(undefined);setAssetPreview("");setRasterImage("")})}>Đóng</button>
 {["las","laz","copc"].includes(asset.kind)&&<label>Khối điểm <input value={assetChunk} onChange={e=>setAssetChunk(e.target.value)} maxLength={10}/></label>}
 {asset.kind==="copc"&&<><label>BBox XYZ (trống: khối) <input value={assetBounds} onChange={e=>setAssetBounds(e.target.value)}/></label><label>LOD <input value={assetLod} onChange={e=>setAssetLod(e.target.value)} maxLength={2}/></label></>}
 {asset.kind==="tiff"&&<><label>Pixel x,y,w,h <input value={assetWindow} onChange={e=>setAssetWindow(e.target.value)}/></label><label>Band <input value={band} onChange={e=>setBand(e.target.value)} maxLength={3}/></label></>}
 {asset.kind==="tiff"&&<><label>Min <input value={stretchMin} onChange={e=>setStretchMin(e.target.value)}/></label><label>Max <input value={stretchMax} onChange={e=>setStretchMax(e.target.value)}/></label>
 <button disabled={busy||!ready} onClick={()=>void run(async()=>{const n=Number(band),min=Number(stretchMin),max=Number(stretchMax);
 if(!Number.isInteger(n)||n<1||n>(asset.metadata?.bands??0)||!Number.isFinite(min)||!Number.isFinite(max)||min>=max)throw Error("INVALID_RASTER_STYLE");
 fitTiff();setTiffStyle({band:n,min,max});setTiffMap(true)})}>Hiển thị GeoTIFF trên bản đồ</button>
 {tiffMap&&<button onClick={()=>setTiffMap(false)}>Ẩn GeoTIFF</button>}</>}
 {asset.kind!=="mbtiles"&&asset.kind!=="tiles3d"&&<button disabled={busy||!ready} onClick={()=>void run(readAsset)}>Đọc khung / khối</button>}
 {asset.kind==="tiles3d"&&<LocalTilesPanel key={opened.handle+":"+catalog.revision+":"+asset.id} handle={opened.handle} revision={catalog.revision} asset={asset}/>}
 {["glb","las","laz","copc"].includes(asset.kind)&&<OfflineScenePanel key={opened.handle+":"+catalog.revision+":"+asset.id} handle={opened.handle} revision={catalog.revision} asset={asset} center={map.current?[map.current.getCenter().lng,map.current.getCenter().lat]:[106.7,11]}/>}
 <pre>{assetPreview}</pre>{rasterImage&&<img src={rasterImage} alt="Mẫu cửa sổ pixel GeoTIFF" width={256} height={256}/>}</>}
 </details>
 <RemoteTiffPanel key={opened.handle} handle={opened.handle}/>
 <RemoteCopcPanel key={"copc-"+opened.handle} handle={opened.handle}/>

 <details><summary>Native Data Providers (GDAL / PROJ / DataFusion)</summary>
 <p>GDAL/PROJ: {native?.ogr_linked?"đã liên kết · thử nghiệm":"chưa liên kết"} · DataFusion: {native?.analytics_linked?"đã liên kết · thử nghiệm":"chưa liên kết"}</p>
 <label>Chỉ số lớp OGR <input value={ogrIndex} onChange={e=>setOgrIndex(e.target.value)} maxLength={2}/></label><button disabled={busy||!native?.ogr_linked||!layer} onClick={()=>void run(async()=>{const i=Number(ogrIndex);if(!Number.isInteger(i)||i<0||i>=64)throw Error("INVALID_LAYER");const r=await nativeProviders.importOGR(opened.handle,layer,i,catalog.revision);if(r){await refresh(opened.handle);setMessage("Đã nhập OGR revision "+r.revision)}})}>Nhập SHP / FGB / GeoParquet</button>
 <label>Tên lớp nhập lớn <input value={ogrBulkName} onChange={e=>setOgrBulkName(e.target.value)} maxLength={256}/></label>
 <button disabled={busy||!native?.ogr_linked||!ogrBulkName.trim()} onClick={()=>void run(async()=>{
  const i=Number(ogrIndex);if(!Number.isInteger(i)||i<0||i>=64)throw Error("INVALID_LAYER");
  const id=crypto.randomUUID();setOgrRequest(id);
  try{const r=await nativeProviders.importOGRStream(opened.handle,i,ogrBulkName,catalog.revision,id);if(r){await refresh(opened.handle);setLayer(r.layer);setMessage("Đã nhập OGR "+r.count+" đối tượng")}}finally{setOgrRequest(undefined)}
 })}>Nhập OGR theo luồng (lớp mới)</button>{ogrRequest&&<button onClick={()=>void nativeProviders.cancel(ogrRequest).catch(e=>setMessage(String(e)))}>Hủy nhập OGR</button>}<button disabled={busy||!native?.ogr_linked||!layer} onClick={()=>void run(async()=>{const n=await unifiedAssets.exportParquet(opened.handle,layer,catalog.revision);if(n!==null)setMessage("Đã xuất "+n+" đối tượng GeoParquet")})}>Xuất GeoParquet</button>
 <label>EPSG nguồn <input value={fromCrs} onChange={e=>setFromCrs(e.target.value)} maxLength={10}/></label><label>EPSG đích <input value={toCrs} onChange={e=>setToCrs(e.target.value)} maxLength={10}/></label><textarea aria-label="Tọa độ XY JSON" value={xyText} onChange={e=>setXyText(e.target.value)} rows={2}/><button disabled={busy||!native?.ogr_linked} onClick={()=>void run(async()=>{const a=Number(fromCrs),b=Number(toCrs),xy=JSON.parse(xyText);if(![a,b].every(n=>Number.isInteger(n)&&n>0&&n<=4294967295)||!Array.isArray(xy)||xy.length>4096)throw Error("INVALID_COORDINATES");setNativeOutput(JSON.stringify(await nativeProviders.transform(opened.handle,a,b,xy),null,2))})}>Chuyển CRS PROJ</button><button disabled={busy} onClick={()=>void run(async()=>{const a=Number(fromCrs),b=Number(toCrs),xy=JSON.parse(xyText);if(![a,b].every(n=>Number.isInteger(n)&&n>0&&n<=4294967295)||!Array.isArray(xy)||xy.length>4096||xy.some(p=>!Array.isArray(p)||p.length!==2||p.some(n=>typeof n!=="number"||!Number.isFinite(n))))throw Error("INVALID_COORDINATES");setNativeOutput(JSON.stringify(await unified.portableTransform(opened.handle,catalog.revision,a,b,xy),null,2))})}>CRS Rust (VN-2000 cùng datum / WGS84)</button>
 <label>Band TIFF <input value={band} onChange={e=>setBand(e.target.value)} maxLength={3}/></label><button disabled={busy||!native?.ogr_linked} onClick={()=>void run(async()=>{const n=Number(band);if(!Number.isInteger(n)||n<1||n>256)throw Error("INVALID_BAND");const r=await nativeProviders.rasterPreview(opened.handle,n);if(r){const {values,display_samples,...metadata}=r;setNativeOutput(JSON.stringify({...metadata,valid_samples:values.filter(x=>x!==null).length,sample_first_16:values.slice(0,16),...(display_samples?{display_first_16:display_samples.slice(0,16)}:{})},null,2))}})}>Đọc mẫu GeoTIFF</button>
 {[false,true].map(spatial=><button key={String(spatial)} disabled={busy||!layer||!native?.analytics_linked} onClick={()=>void run(async()=>{const id=crypto.randomUUID();setSummaryRequest(id);try{setNativeOutput(JSON.stringify(await nativeProviders.pointSummary(opened.handle,layer,catalog.revision,spatial,id),null,2))}finally{setSummaryRequest(undefined)}})}>{spatial?"GeoDataFusion thống kê không gian":"DataFusion thống kê điểm"}</button>)}{summaryRequest&&<button onClick={()=>void nativeProviders.cancel(summaryRequest).catch(e=>setMessage(String(e)))}>Hủy thống kê</button>}
 {nativeOutput&&<pre>{nativeOutput}</pre>}</details>
 <details><summary>Schema thuộc tính</summary><button disabled={!layer} onClick={()=>setSchema(JSON.stringify(catalog.layers.find(l=>l.id===layer)?.fields??[],null,2))}>Đọc schema</button><textarea aria-label="Schema JSON" rows={4} value={schema} onChange={e=>setSchema(e.target.value)}/><button disabled={busy||!layer} onClick={()=>void run(async()=>{await unified.schema(opened.handle,layer,JSON.parse(schema) as AttributeField[],catalog.revision);await refresh(opened.handle)})}>Áp dụng</button></details>

 </div>;
 const processingPanel=(mode==="plugins"||opened&&catalog)&&<>{mode!=="plugins"&&opened&&catalog&&<ProcessingPanel key={opened.handle+":"+catalog.revision} backend={unifiedProcessing(opened.handle,catalog.revision)} revision={catalog.revision} picked={picked?{layer:pickedLayer,feature:String(picked.id)}:undefined} onPreview={data=>{(map.current?.getSource("processing-preview") as GeoJSONSource|undefined)?.setData(data)}} onCommit={async id=>{await refresh(opened.handle);setLayer(id);setVisibleLayers([id])}}/>}{mode==="plugins"&&!pluginOpen&&<LocalPluginPanel expanded key={"plugin:"+(opened?.handle??"browse")} handle={opened?.handle} revision={catalog?.revision} onPick={()=>onPick(true)}/>}</>;
 const cadPanel=opened&&catalog&&<NativeCadBridgePanel key={"cad-"+opened.handle} handle={opened.handle} revision={catalog.revision} assets={persisted} layer={layer} onChanged={()=>refresh(opened.handle)}/>;
 const attributesPanel=opened&&catalog&&<><NativeMapPreview key={opened.handle+":"+catalog.revision+":"+queryLayer.current} features={rows} camera={()=>{const m=map.current;if(!m)return null;const c=m.getCenter();return {longitude:c.lng,latitude:c.lat,zoom:m.getZoom(),bearing:m.getBearing(),pitch:m.getPitch()}}}/><table><thead><tr><th>Feature ID</th><th>Revision / thuộc tính</th><th>Chỉnh sửa</th></tr></thead><tbody>{rows.map(r=><tr key={String(r.id)}><td>{String(r.id)}</td><td>{JSON.stringify(r.properties)}</td><td><button disabled={busy||vertexEdit} onClick={()=>setBatch(JSON.stringify({edits:[{layer,feature:r.id,expected:r.properties?.revision,geometry:r.geometry,attributes:r.properties?.attributes}],links:[]},null,2))}>Đưa vào batch</button>{r.properties?.attributes?.cad_asset&&<button disabled={busy} onClick={()=>void run(async()=>{if(!(await uiConfirm("Tạo phiên bản DXF từ hình học GIS hiện tại? Chỉ POINT/LINE WGS84, không sửa bản cha.")))return;await nativeCad.gisToDxf(opened.handle,layer,String(r.id),catalog.revision);await refresh(opened.handle)})}>GIS → CAD phiên bản mới</button>}</td></tr>)}</tbody></table></>;
 return <section className="ovg-local-workbench">
 {pickingProject&&<ProjectOpenDialog location="Dự án SQLite trên máy" activeId={opened?.id}
   projects={projects.map(p=>({id:p.id,name:"Dự án "+p.id.slice(0,8)}))}
   loading={listing} opening={busy} error={pickerError} onClose={()=>onPick(false)} onOpen={pickProject}/>}
 {pluginOpen&&<Modal id="desktop.local-plugins" title="Plugin & Marketplace" size="xl" close={()=>onPluginClose?.()}><LocalPluginPanel expanded key={"plugin:"+(opened?.handle??"browse")} handle={opened?.handle} revision={catalog?.revision} onPick={()=>{onPluginClose?.();onPick(true)}}/></Modal>}
 {docked?<Suspense fallback={<p role="status">Đang mở Workbench…</p>}><UnifiedDockview area={mode==="scene"?"3d":mode==="plugins"?"plugin":mode==="analysis"?"gis":mode??"gis"} focusPanel={mode==="plugins"?"processing":mode==="cad"?"cad":mode==="scene"?"scene":mode==="layout"?"tools":undefined} map={mapPanel} controls={controls} tools={tools} data={dataPanel} processing={processingPanel} cad={cadPanel} scene={scene} attributes={attributesPanel} locked={busy||vertexEdit||batch!=='{"edits":[],"links":[]}'&&batch.trim()!==''}/></Suspense>:<>{controls}{mapPanel}{tools}{scene}{opened&&catalog&&<div className="ovg-local-table">{processingPanel}{dataPanel}{cadPanel}{attributesPanel}</div>}</>}<div role="status">{message}</div></section>
}
