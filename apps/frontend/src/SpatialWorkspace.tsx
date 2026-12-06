import type {ComponentProps} from "react";
import {PointCloudLod} from "./point-cloud/point-cloud-lod";
import {PointCloudTools} from "./point-cloud/PointCloudTools";
import {AdaptiveRail,useAdaptiveRailHost,WorkbenchSearchButton} from "./AdaptiveRail";
import {restoreMapWorkspace,type MapArea,type WorkArea,type RailEntry,type RailUtility} from "./adaptive-workbench";
import {cadResumeDocument,makeCadResume,parseCadResume,readPreference,writePreference,validGlobeCamera,readGlobeCamera} from "./spatial-resume";
import {uiPrompt} from "./ui-dialog";
import {createPortal} from "react-dom";
import {lazyPanel} from "./workbenches/ui/lazy-panel";
import {useEffect,useMemo,useRef,useState,type ReactNode} from "react";
import {ApiClient,ApiError,loadCsrfToken} from "@openvietgis/client-sdk";
import type {Map as MLMap} from "./map-surface";
import {featureKey,type StudioRow} from "./studio-contract";
import type {NamedModel,SelectableFootprintEngine} from "@openvietgis/spatial-workspace/footprint-renderer";
import {ModeCoordinator} from "@openvietgis/spatial-workspace/coordinator";
import {createSession,type ProjectScope,type SpatialMode,type ModeCapability} from "@openvietgis/spatial-workspace/session";
import type {GeographicCamera} from "@openvietgis/spatial-workspace/maplibre3d";
import {placeTarget,validPoint,type Place,type Point} from "./navigation/navigation";
import {footprint3d,type Footprint} from "@openvietgis/spatial-workspace/footprint3d";
import "./spatial-workspace.css";
import {findCadDraftDocument} from "./cad/CadDraftStorage";
import {blankDxf} from "./cad/native-dxf";
import {getBasemap} from "./Basemaps";
import type {StoredRaster} from "./raster/ProjectRaster";
import {Spatial3DSettings,emptyScene,eligibleDem,anchorOf,geometryPoints,modelNumbers,modelId,checkModels,matchesReference,type LocalModel} from "./Spatial3DSettings";
import type {SceneProfile, SceneRecord} from "./SavedScenePanel";
import type {TilesetRecord} from "./TilesetPanel";
import {TileFeaturePanel,parseTileFeature,parseLocatedFeature,validLink,type TileFeature,type SourceFeatureRef,type CadLink} from "./TileFeaturePanel";
import type {TileHit,SelectableTileEngine} from "@openvietgis/spatial-workspace/tiles3d";
import {validateTerrain,sampleTerrain,geographic3857,project3857,WEB_WORLD,type TerrainGrid} from "@openvietgis/spatial-workspace/terrain";
type SceneLayer={id:string;label:string;rowKey?:string;visible:boolean};
import {resumeModeKey,resolveResumeMode} from "./workspace-resume";
import {cadRelayOrigin} from "@openvietgis/spatial-workspace/cad-editor";

const CadDockview = lazyPanel<ComponentProps<typeof import("./cad/CadDockview").default>>(() => import("./cad/CadDockview"));
const SurveyTerrain = lazyPanel<NonNullable<ComponentProps<typeof import("./SurveyTerrain").SurveyTerrain>>>(
  () => import("./SurveyTerrain").then(module => ({default: module.SurveyTerrain})),
  props => props.onClose(),
);
const CadEditorPanel = lazyPanel<NonNullable<ComponentProps<typeof import("./cad/CadEditorPanel").CadEditorPanel>>>(
  () => import("./cad/CadEditorPanel").then(module => ({default: module.CadEditorPanel})),
  props => props.close(),
);
const NativeDxfPanel = lazyPanel<NonNullable<ComponentProps<typeof import("./NativeDxfPanel").NativeDxfPanel>>>(
  () => import("./NativeDxfPanel").then(module => ({default: module.NativeDxfPanel})),
  props => props.close(),
);
const CadGeorefPanel = lazyPanel<NonNullable<ComponentProps<typeof import("./cad/CadGeorefPanel").CadGeorefPanel>>>(
  () => import("./cad/CadGeorefPanel").then(module => ({default: module.CadGeorefPanel})),
  props => props.close(),
);
const GlobePlaceSearch = lazyPanel<NonNullable<ComponentProps<typeof import("./navigation/NavigationPanel").GlobePlaceSearch>>>(
  () => import("./navigation/NavigationPanel").then(module => ({default: module.GlobePlaceSearch})),
  props => props.close(),
);
const SavedScenePanel = lazyPanel<NonNullable<ComponentProps<typeof import("./SavedScenePanel").SavedScenePanel>>>(
  () => import("./SavedScenePanel").then(module => ({default: module.SavedScenePanel})),
);
const TilesetPanel = lazyPanel<NonNullable<ComponentProps<typeof import("./TilesetPanel").TilesetPanel>>>(
  () => import("./TilesetPanel").then(module => ({default: module.TilesetPanel})),
);

type CadVersion={id:string;filename:string;format:"dwg"|"dxf";version:number;byte_size:number;sha256:string;created_at:string};
type CadList={items:CadVersion[]};
type CadLinks={items:CadLink[]};
const noEngine={activate(){},dispose(){}};
const allowed:ModeCapability={available:true};
const denied=(reason:string):ModeCapability=>({available:false,reason});
const errorText=(error:unknown)=>error instanceof ApiError?error.status===409?"Phiên bản đã thay đổi. Hãy tải lại danh sách.":error.status===403?"Không có quyền thao tác.":error.status===413?"Vượt giới hạn dung lượng hoặc số phiên bản.":error.status===422?"Tệp DWG/DXF không hợp lệ.":"Yêu cầu CAD thất bại.":"Không thể thực hiện thao tác.";

function CadVault({client,path,resumeKey,initial,scope,canEdit,onBusy,expire,onImported,focus,choices,onSelection,onPickLink,onCompare}:{client:ApiClient;path:string;resumeKey:string;initial:CadVersion[];scope:ProjectScope;canEdit:boolean;onBusy:(busy:boolean)=>void;expire:()=>void;onImported:()=>void;focus:CadLink|null;choices:CadLink[];onSelection:(link:CadLink|null)=>void;onPickLink:(link:CadLink,mode:"gis"|"3d")=>Promise<boolean>;onCompare?:(doc:CadVersion)=>void}){
 const [docs,setDocs]=useState(initial),[selected,setSelected]=useState(""),[versions,setVersions]=useState<CadVersion[]>([]),[busy,setBusy]=useState(false),[message,setMessage]=useState("");
 const active=useRef(true),abort=useRef(new AbortController());
 useEffect(()=>{active.current=true;abort.current=new AbortController();return()=>{active.current=false;abort.current.abort();onBusy(false)}},[]);
 const current=docs.find(d=>d.id===selected);
 const [editor,setEditor]=useState<{doc:CadVersion;writable:boolean}|null>(null);
 const [georef,setGeoref]=useState<CadVersion|null>(null);
 const [linkTarget,setLinkTarget]=useState<{id:string;version:number}|null>(focus?{id:focus.document_id,version:focus.version}:null),[handle,setHandle]=useState(focus?.handle??""),[linked,setLinked]=useState<CadLink[]>(focus?[focus]:[]);
 useEffect(()=>{if(focus){setLinkTarget({id:focus.document_id,version:focus.version});setHandle(focus.handle);setLinked([focus]);void task(()=>history(focus.document_id))}},[focus]);
 useEffect(()=>{if(!canEdit&&georef){setGeoref(null);onBusy(false)}},[canEdit,georef,onBusy]);
 // Production pins the reviewed, separately hosted full OpenCADStudio engine.
 // Other installations must explicitly configure their own isolated relay.
 const relayOrigin=cadRelayOrigin(import.meta.env.VITE_OVG_CAD_RELAY_ORIGIN??(location.origin==="https://openvietgis.cloud"?"https://cad.gpcds.site":undefined));
 useEffect(()=>{if(relayOrigin||editor||!canEdit)return;let live=true;void findCadDraftDocument(scope,docs).then(doc=>{if(live&&doc)setEditor({doc,writable:doc.version<20})});return()=>{live=false}},[relayOrigin,editor,canEdit,scope.accountId,scope.organizationId,scope.projectId,docs]);
 const openedInitially=useRef(false),taskFlight=useRef(false),navigating=useRef(false);
 const remember=(doc:CadVersion)=>{const pin=makeCadResume(doc);if(active.current&&pin)writePreference(resumeKey,pin)};
 const rememberVault=()=>writePreference(resumeKey,{kind:"vault"});
 useEffect(()=>{if(openedInitially.current)return;openedInitially.current=true;
  if(focus||choices.length)return;const resume=parseCadResume(readPreference(resumeKey));if(resume){if(resume.kind==="vault")return;const doc=cadResumeDocument(resume,initial);if(doc&&(relayOrigin||doc.format==="dxf")){setEditor({doc,writable:canEdit&&doc.version<20});return}setMessage("Bản vẽ ghi nhớ đã đổi phiên bản hoặc không còn truy cập được. Chọn lại trong kho; không tự mở bản khác.");return}if(!relayOrigin)return;const latestDoc=[...initial].sort((a,b)=>b.created_at.localeCompare(a.created_at))[0];
  if(latestDoc)setEditor({doc:latestDoc,writable:canEdit&&latestDoc.version<20});
  else if(canEdit)setEditor({doc:{id:"",filename:"Ban-ve-moi.dxf",format:"dxf",version:0,byte_size:0,sha256:"",created_at:""},writable:true});
 },[relayOrigin,initial,canEdit,focus,choices,resumeKey]);

 const task=async(fn:()=>Promise<void>)=>{if(taskFlight.current)return;taskFlight.current=true;setBusy(true);onBusy(true);setMessage("");try{await fn()}catch(e){if(active.current){if(e instanceof ApiError&&e.status===401)expire();else setMessage(errorText(e))}}finally{taskFlight.current=false;if(active.current){setBusy(false);onBusy(false)}}};
 const list=async()=>{const x=await client.request<CadList>(path,{cache:"no-store",signal:abort.current.signal});if(active.current)setDocs(x.items)};
 const history=async(id:string)=>{const x=await client.request<CadList>(path+"/"+id+"/versions",{cache:"no-store",signal:abort.current.signal});if(active.current){setSelected(id);setVersions(x.items)}};
 const lookup=()=>void task(async()=>{if(!linkTarget||!(/^[0-9a-fA-F]{1,32}$/).test(handle.trim()))return;const h=handle.trim().toUpperCase(),x=await client.request<CadLinks>(path+"/"+linkTarget.id+"/versions/"+linkTarget.version+"/links?handle="+encodeURIComponent(h),{cache:"no-store",signal:abort.current.signal});if(active.current){const matches=x.items.filter(v=>validLink(v)&&v.document_id===linkTarget.id&&v.version===linkTarget.version&&v.handle.toUpperCase()===h);setLinked(matches);onSelection(matches.length===1?matches[0]!:null);setMessage(matches.length?"Đã tìm liên kết nguồn.":"Không có đối tượng GIS còn hiệu lực cho handle này.")}});
 const save=(file:File,revision?:CadVersion,openAfter=false)=>void task(async()=>{if(file.size>25*1024*1024){setMessage("Tối đa 25 MiB mỗi tệp.");return}await loadCsrfToken(client);if(!active.current)return;const form=new FormData();form.set("file",file);if(revision)form.set("expected_version",String(revision.version));const x=await client.request<CadVersion>(revision?path+"/"+revision.id+"/versions":path,{method:"POST",body:form,signal:abort.current.signal});if(!active.current)return;await list();await history(x.id);if(active.current){setMessage("Đã lưu phiên bản "+x.version+".");if(openAfter&&relayOrigin&&canEdit)setEditor({doc:x,writable:x.version<20})}});
 const createDrawing=async()=>{if(relayOrigin){setEditor({doc:{id:"",filename:"Ban-ve-moi.dxf",format:"dxf",version:0,byte_size:0,sha256:"",created_at:""},writable:canEdit});return}const name=(await uiPrompt("Tên bản vẽ DXF","Ban-ve-moi"));if(!name?.trim()||!(/^[^/\\\x00-\x1f]{1,140}$/).test(name.trim()))return;try{let bytes:Blob|string=blankDxf;if(relayOrigin){const response=await fetch(import.meta.env.BASE_URL+"cad/blank-r2018.dxf",{cache:"force-cache"});if(!response.ok)throw Error("Không tải được mẫu DXF.");bytes=await response.blob()}if(active.current)save(new File([bytes],name.trim().replace(/\.dxf$/i,"")+".dxf",{type:"application/dxf"}),undefined,true)}catch(e){if(active.current)setMessage(e instanceof Error?e.message:"Không tạo được bản vẽ.")}};
 const download=(v:CadVersion)=>void task(async()=>{const response=await client.requestRaw(path+"/"+v.id+"/versions/"+v.version+"/download",{cache:"no-store",signal:abort.current.signal});const blob=await response.blob();if(!active.current)return;const url=URL.createObjectURL(blob);const a=document.createElement("a");a.href=url;a.download=v.filename;a.click();setTimeout(()=>URL.revokeObjectURL(url),1000)});
 if(georef&&canEdit)return <CadGeorefPanel client={client} path={path} document={georef} canEdit={canEdit} expire={expire} close={()=>{setGeoref(null);onBusy(false)}} onImported={()=>{setGeoref(null);onBusy(false);onImported()}}/>;
 if(editor&&editor.doc.format==="dxf"&&!relayOrigin)return <NativeDxfPanel client={client} path={path} document={editor.doc} scope={scope} writable={editor.writable} canEdit={canEdit} expire={expire} onVerified={remember} onBusy={onBusy} close={()=>{rememberVault();setEditor(null);onBusy(false);void task(async()=>{await list();await history(editor.doc.id)})}}/>;
 if(editor&&relayOrigin)return <CadEditorPanel key={editor.doc.id+":"+editor.doc.version} onBusy={onBusy} client={client} path={path} document={editor.doc} origin={relayOrigin} writable={editor.writable} canEdit={canEdit} expire={expire} onVerified={remember} focusHandle={focus&&focus.document_id===editor.doc.id&&focus.version===editor.doc.version?focus.handle:null} close={savedId=>{rememberVault();setEditor(null);onBusy(false);void task(async()=>{await list();if(savedId||editor.doc.id)await history(savedId||editor.doc.id)})}} onNavigate={async(link,mode)=>{if(navigating.current)return false;navigating.current=true;try{onSelection(link);setLinkTarget({id:link.document_id,version:link.version});setHandle(link.handle);setLinked([link]);return await onPickLink(link,mode)}finally{navigating.current=false}}}/>;
 return <section className="ovg-cad-vault"><header><h2>Kho bản vẽ CAD của dự án</h2><p>DWG / DXF · tệp gốc và lịch sử phiên bản riêng tư. {relayOrigin?"OpenCADStudio · trình biên tập DWG/DXF đầy đủ (WASM).":"DXF 2D nội bộ · DWG chỉ lưu trữ khi chưa có engine tương thích."}</p></header>
 <div className="ovg-cad-actions"><button disabled={busy} onClick={()=>void task(async()=>{await list();if(selected)await history(selected)})}>Tải lại</button>{canEdit&&<button disabled={busy} onClick={()=>void createDrawing()}>Tạo DXF mới</button>}{canEdit&&<label className="ovg-cad-upload">Thêm bản vẽ <input type="file" accept=".dwg,.dxf" disabled={busy} onChange={e=>{const f=e.target.files?.[0];e.target.value="";if(f)save(f,undefined,!!relayOrigin)}}/></label>}</div>
 <div className="ovg-cad-columns"><div><h3>Bản vẽ ({docs.length})</h3>{!docs.length&&<p>Chưa có bản vẽ trong dự án.</p>}{docs.map(d=><button className="ovg-cad-doc" aria-pressed={selected===d.id} disabled={busy} key={d.id} onClick={()=>{onSelection(null);setLinkTarget(null);setHandle("");setLinked([]);void task(()=>history(d.id))}}>{d.filename}<small>v{d.version} · {(d.byte_size/1024).toFixed(1)} KiB</small></button>)}</div><div><h3>Lịch sử phiên bản</h3>{!current&&<p>Chọn bản vẽ để xem lịch sử.</p>}{current&&canEdit&&<label className="ovg-cad-upload">Lưu phiên bản mới <input type="file" accept={"."+current.format} disabled={busy||current.version>=20} onChange={e=>{const f=e.target.files?.[0];e.target.value="";if(f)save(f,current)}}/></label>}{versions.map(v=><div className="ovg-cad-version" key={v.version}><span>v{v.version} · {v.filename}<small>{new Date(v.created_at).toLocaleString("vi-VN")}</small></span><button disabled={busy||(!relayOrigin&&v.format!=="dxf")} title={!relayOrigin&&v.format!=="dxf"?"DWG cần engine CAD đã kiểm duyệt":undefined} onClick={()=>setEditor({doc:v,writable:canEdit&&current?.version===v.version&&v.version<20})}>{canEdit&&current?.version===v.version&&v.version<20?"Mở & sửa":"Xem CAD"}</button>{onCompare&&v.format==="dxf"&&v.byte_size<=4*1024*1024&&<button disabled={busy} onClick={()=>onCompare(v)}>Mở đối chiếu</button>}{canEdit&&v.format==="dxf"&&<button disabled={busy} onClick={()=>{onBusy(true);setGeoref(v)}}>Định vị → GIS</button>}{v.format==="dxf"&&<button disabled={busy} onClick={()=>{onSelection(null);setLinkTarget(v);setHandle("");setLinked([])}}>Liên kết GIS</button>}<button disabled={busy} onClick={()=>download(v)}>Tải xuống</button></div>)}</div></div>
 {choices.length>1&&<section className="ovg-cad-links"><h3>Chọn bản vẽ liên kết</h3>{choices.map(v=><button key={v.document_id+":"+v.version+":"+v.handle} disabled={busy} onClick={()=>{onSelection(v);setLinkTarget({id:v.document_id,version:v.version});setHandle(v.handle);setLinked([v]);void task(()=>history(v.document_id))}}>{v.filename} · v{v.version} · {v.handle}</button>)}</section>}{linkTarget&&<section className="ovg-cad-links"><h3>Đối tượng GIS ↔ CAD · v{linkTarget.version}</h3><p>Nhập handle DXF từ bản vẽ đúng phiên bản. Đây là liên kết nguồn, không điều khiển lựa chọn trong CAD editor.</p><label>Handle DXF <input value={handle} maxLength={32} onChange={e=>{onSelection(null);setHandle(e.target.value);setLinked([])}}/></label><button disabled={busy||!(/^[0-9a-fA-F]{1,32}$/).test(handle.trim())} onClick={lookup}>Tra liên kết GIS</button>{linked.map(v=><div key={v.source_id+":"+v.feature_id}><span>{v.layer_name} · {v.feature_id} · {v.handle}{!v.original_revision?" · GIS đã thay đổi từ lần nhập":""}</span><button disabled={busy} onClick={()=>void onPickLink(v,"gis").then(ok=>{if(!ok&&active.current)setMessage("Không thể mở đối tượng GIS liên kết.")})}>Chọn trên GIS</button><button disabled={busy} onClick={()=>void onPickLink(v,"3d").then(ok=>{if(!ok&&active.current)setMessage("Không thể mở 3D liên kết. Chọn bộ tile phù hợp trong GIS.")})}>Chọn trên 3D</button></div>)}</section>}<p role="status">{busy?"Đang xử lý…":message}</p></section>;
}
type Props={adaptive?:boolean;area?:MapArea;onAreaChange?:(area:MapArea)=>void;onOpenProject?:()=>void;onOpenAi?:()=>void;aiPanel?:ReactNode;aiActivation?:{id:string};onOpenPlugin?:()=>void;aiAvailable?:boolean;scope:ProjectScope;initialMode?:SpatialMode;accessPending?:boolean;client:ApiClient;canRead:boolean;accessReason?:string|undefined;canEdit:boolean;blocked:boolean;rows:StudioRow[];rasters:StoredRaster[];mapHost?:HTMLElement|null;sceneDockHost?:HTMLElement|null;onLayoutLock?:(locked:boolean)=>void;mapReady?:boolean;onEngineering?:()=>void;basemapId?:string;onBasemapChange?:(id:string)=>void;camera:()=>MLMap|null;expire:()=>void;onCadImport:()=>void;selectedKey:string;selectedSourceRow?:StudioRow;onClearSelection:()=>void;onSelectRow:(key:string)=>void;onOpenTileFeature:(identity:SourceFeatureRef,signal:AbortSignal)=>Promise<boolean>;onModeChange?:(mode:SpatialMode)=>void;importNavigationLayer?:((file:File)=>void)|undefined;children:ReactNode};
export function SpatialWorkspace(props:Props){
 const {scope,client,rows}=props;
 const railHost=useAdaptiveRailHost();
 const modeKey=resumeModeKey(scope);
 const [restoreMode]=useState(()=>props.initialMode??resolveResumeMode(scope,false,key=>localStorage.getItem(key)));
 const restoreStarted=useRef(false),restoreFinished=useRef(false);
 const [cadComparisons,setCadComparisons]=useState<CadVersion[]>([]);
 const cadResumeKey=modeKey+":cad",globeResumeKey=modeKey+":globe";
 const initialGlobe=useRef<GeographicCamera|null>(restoreMode==="3d"?readGlobeCamera(readPreference(globeResumeKey)):null);
 const [restoringCad,setRestoringCad]=useState(restoreMode==="cad");
 const path="/organizations/"+encodeURIComponent(scope.organizationId)+"/projects/"+encodeURIComponent(scope.projectId)+"/cad/documents";
 const modelPath="/organizations/"+encodeURIComponent(scope.organizationId)+"/projects/"+encodeURIComponent(scope.projectId)+"/3d/models";
 const scenePath="/organizations/"+encodeURIComponent(scope.organizationId)+"/projects/"+encodeURIComponent(scope.projectId)+"/3d/scenes";
 const tilesPath="/organizations/"+encodeURIComponent(scope.organizationId)+"/projects/"+encodeURIComponent(scope.projectId)+"/3d/tilesets";
 const [tilesOpen,setTilesOpen]=useState(false),[tileset,setTileset]=useState<TilesetRecord|null>(null),[tilesBusy,setTilesBusy]=useState(false),[legacyTiles,setLegacyTiles]=useState(false);
 const [tileFeature,setTileFeature]=useState<TileFeature|null>(null),[tileMessage,setTileMessage]=useState(""),[tileNavigating,setTileNavigating]=useState(false);const tileAction=useRef<((target:"gis"|CadLink)=>void)|null>(null);
 const [globeSearch,setGlobeSearch]=useState(false);
 const [sceneCatalog,setSceneCatalog]=useState(false),[catalogBusy,setCatalogBusy]=useState(false),[savedScene,setSavedScene]=useState<SceneRecord|null>(null),[savedView,setSavedView]=useState<SceneProfile|null>(null);
 const [session,setSession]=useState(()=>createSession(scope)),[field,setField]=useState(""),[docs,setDocs]=useState<CadVersion[]>([]),[cadBusy,setCadBusy]=useState(false),[cadPublished,setCadPublished]=useState(false),[picked,setPicked]=useState(""),[focus,setFocus]=useState<CadLink|null>(null),[sourceLinks,setSourceLinks]=useState<{key:string;items:CadLink[]}>({key:"",items:[]});
 const [meshFrame,setMeshFrame]=useState(0),[meshPlaying,setMeshPlaying]=useState(false);
 const [scene,setScene]=useState(emptyScene),[settings,setSettings]=useState(false),[sceneBusy,setSceneBusy]=useState(false),[sceneInfo,setSceneInfo]=useState(""),[sceneError,setSceneError]=useState(""),[sceneLayers,setSceneLayers]=useState<SceneLayer[]>([]),[pickedModel,setPickedModel]=useState("");
 const [fallbackHost,setFallbackHost]=useState<HTMLDivElement|null>(null);
 const [cadLinkSelection,setCadLinkSelection]=useState<CadLink|null>(null);
 useEffect(()=>{props.onLayoutLock?.(!!session.pending||cadBusy||sceneBusy||catalogBusy||tilesBusy)},[props.onLayoutLock,session.pending,cadBusy,sceneBusy,catalogBusy,tilesBusy]);
 const host=useRef<HTMLDivElement>(null),map3dHost=useRef<HTMLDivElement>(null),controller=useRef<ModeCoordinator|null>(null),latest=useRef({props,field,cadBusy,path,scene,sceneBusy,catalogBusy,savedView,tileset,tilesBusy,tilesPath,legacyTiles}),snapshot=useRef<StudioRow[]|null>(null),engineRef=useRef<SelectableFootprintEngine|null>(null),footprintIds=useRef<Set<string>>(new Set());
 latest.current={props,field,cadBusy,path,scene,sceneBusy,catalogBusy,savedView,tileset,tilesBusy,tilesPath,legacyTiles};
 const selectedRow=props.selectedSourceRow??rows.find(r=>r.key===props.selectedKey);
 const selection=useRef<SourceFeatureRef|null>(null),cadSelection=useRef<CadLink|null>(null),navigation=useRef<AbortController|null>(null),tileCancel=useRef<(()=>void)|null>(null);
 const [focusChoices,setFocusChoices]=useState<CadLink[]>([]),[syncMessage,setSyncMessage]=useState("");
 const identity=(r:StudioRow):SourceFeatureRef=>({source_id:r.layer.source_id,layer_id:r.layer.id,feature_id:r.feature.feature_id,layer_revision:r.layer.layer_revision,content_revision:r.layer.source.content_revision,schema_revision:r.layer.source.schema_revision});
 const sameLink=(a:CadLink,b:CadLink)=>a.document_id===b.document_id&&a.version===b.version&&a.handle.toUpperCase()===b.handle.toUpperCase()&&a.source_id===b.source_id&&a.layer_id===b.layer_id&&a.feature_id===b.feature_id;
 const chooseCad=(v:CadLink|null)=>{setCadLinkSelection(v);navigation.current?.abort();cadSelection.current=v;selection.current=v?{source_id:v.source_id,layer_id:v.layer_id,feature_id:v.feature_id}:null;};
 const selectedSource=selectedRow?.layer.source_id, selectedFeature=selectedRow?.feature.feature_id,selectedLayer=selectedRow?.layer.id;
 const [cadLinkEpoch,setCadLinkEpoch]=useState(0);
 useEffect(()=>{const abort=new AbortController();setSourceLinks({key:"",items:[]});if(!props.canRead||!selectedSource||!selectedFeature)return;const key=featureKey(selectedSource,selectedFeature);void client.request<CadLinks>(path+"/links?"+new URLSearchParams({source_id:selectedSource,feature_id:selectedFeature}),{cache:"no-store",signal:abort.signal}).then(r=>{if(!abort.signal.aborted)setSourceLinks({key,items:r.items.filter(v=>validLink(v)&&v.source_id===selectedSource&&v.feature_id===selectedFeature&&v.layer_id===selectedLayer)})}).catch(e=>{if(!abort.signal.aborted&&e instanceof ApiError&&e.status===401)latest.current.props.expire()});return()=>abort.abort()},[client,path,props.canRead,selectedSource,selectedFeature,selectedLayer,cadLinkEpoch]);
 const options=useMemo(()=>{const result=new Map<string,{key:string;label:string;layer:string;attribute:string}>();for(const row of rows){if(row.geometry?.type!=="Polygon"&&row.geometry?.type!=="MultiPolygon")continue;for(const [name,value] of Object.entries(row.feature.attributes)){if(typeof value!=="number"||!Number.isFinite(value)||value<=0||value>10000)continue;const key=JSON.stringify([row.layer.id,name]);result.set(key,{key,label:row.layer.name+" · "+name,layer:row.layer.id,attribute:name})}}return [...result.values()]},[rows]);
 const selectedField=options.find(o=>o.key===field);
 const selectedRef=useRef(selectedField);selectedRef.current=selectedField;
 const capability=(mode:SpatialMode):ModeCapability=>{const p=latest.current.props,o=latest.current.scene;if(mode==="gis")return allowed;if(!p.canRead)return denied(p.accessReason??"Không có quyền đầy đủ hoặc dữ liệu chưa sẵn sàng.");if(mode==="3d"){if(latest.current.tileset)return p.camera()?allowed:denied("Bản đồ chưa sẵn sàng.");if(!selectedRef.current&&!o.demId&&!o.model&&!o.models.length&&!o.pointCloud&&!o.localMesh)return allowed;if(!p.camera())return denied("Bản đồ chưa sẵn sàng.");if((o.pointCloud||o.localMesh)&&(o.demId||o.model||o.models.length||selectedRef.current))return denied("LAS / 2DM ellipsoid cần cảnh riêng, không kết hợp DEM hoặc mô hình mốc tương đối.");if(o.demId&&(!o.ack||!o.label.trim()||!p.rasters.some(r=>r.id===o.demId&&eligibleDem(r))))return denied("Xác nhận DEM, đơn vị mét và mốc cao độ.");let models;try{models=checkModels(o);for(const model of models){modelNumbers(model);if(!model.saved&&!p.rows.some(r=>r.key===model.rowKey&&anchorOf(r.geometry)))return denied("Đối tượng gắn mô hình không còn hiển thị.")}}catch(e){return denied(e instanceof Error?e.message:"Kiểm tra thông số mô hình.")}}return allowed};
 useEffect(()=>{
  const c=new ModeCoordinator(scope,{capability,blockers:()=>({dirty:latest.current.props.blocked,saving:latest.current.cadBusy||latest.current.sceneBusy||latest.current.catalogBusy||latest.current.tilesBusy}),onChange:setSession,prepare:async(mode,_scope,signal)=>{
   const p=latest.current.props;
   if(mode==="gis")return noEngine;
   if(mode==="cad"){try{const data=await p.client.request<CadList>(latest.current.path,{signal,cache:"no-store"}),source=selection.current,preferred=cadSelection.current;let choices:CadLink[]=[];
    if(source){try{const root=latest.current.path.split("/cad/")[0]!,layer=await p.client.request<import("@openvietgis/client-sdk").SpatialLayer>(root+"/layers/"+encodeURIComponent(source.layer_id),{signal,cache:"no-store"});if(layer.id===source.layer_id&&layer.source_id===source.source_id&&layer.organization_id===scope.organizationId&&layer.project_id===scope.projectId&&layer.lifecycle==="active"&&(source.layer_revision===undefined||source.layer_revision===layer.layer_revision)&&(source.content_revision===undefined||source.content_revision===layer.source.content_revision)&&(source.schema_revision===undefined||source.schema_revision===layer.source.schema_revision)){const links=await p.client.request<CadLinks>(latest.current.path+"/links?"+new URLSearchParams({source_id:source.source_id,feature_id:source.feature_id}),{signal,cache:"no-store"});choices=links.items.filter(v=>validLink(v)&&v.source_id===source.source_id&&v.feature_id===source.feature_id&&v.layer_id===source.layer_id)}}catch(e){if(signal.aborted||(e instanceof ApiError&&e.status===401))throw e}}
    const focused=(preferred&&choices.find(v=>sameLink(v,preferred)))||(choices.length===1?choices[0]:null)||null;
    let activated=false;return {activate(){activated=true;setDocs(data.items);setFocus(focused);setFocusChoices(choices);cadSelection.current=focused;setSyncMessage(source&&!choices.length?"Không có liên kết CAD còn hiệu lực.":"")},dispose(){if(activated){activated=false;setDocs([]);setFocusChoices([])}}}}catch(e){if(!signal.aborted&&e instanceof ApiError&&e.status===401)p.expire();throw e}}
   const legacyImagery=(["google-satellite","google-hybrid"] as const).map(id=>{const b=getBasemap(id);return {id,name:b.name,url:b.tiles,maxzoom:b.maxzoom,credit:b.attribution}});
   const vectors=p.rows.flatMap(r=>r.geometry?[{id:r.key,geometry:r.geometry,color:r.color}]:[]);
   const imagery=p.rasters.map(r=>({name:r.name,url:"/api/v1/organizations/"+encodeURIComponent(scope.organizationId)+"/projects/"+encodeURIComponent(scope.projectId)+"/raster/layers/"+encodeURIComponent(r.id)+"/tiles/{z}/{x}/{y}.png",bounds:r.bounds,maxzoom:r.maxzoom}));
   const choice=selectedRef.current,m=p.camera(),target=map3dHost.current,o=latest.current.scene,presentation=latest.current.savedView;setSceneError("");if(!choice&&!o.demId&&!o.model&&!o.models.length&&!o.pointCloud&&!o.localMesh&&!latest.current.tileset){
    if(!target)throw Error("Missing 3D host");const center=m?.getCenter().wrap(),camera=initialGlobe.current??{longitude:center?.lng??106.7,latitude:center?.lat??10.8,zoom:Math.min(22,m?.getZoom()??5),bearing:m?.getBearing()??0,pitch:0};
    const {prepareCesium3d}=await import("@openvietgis/spatial-workspace/cesium3d");
    const engine=await prepareCesium3d(target,footprint3d([],"EPSG:4326","relative-flat-reference"),camera,signal,id=>{if(latest.current.props.canRead&&latest.current.props.rows.some(r=>r.key===id))latest.current.props.onSelectRow(id)},{imagery,legacyImagery,vectors,initialBasemap:p.basemapId,onBasemapChange:p.onBasemapChange});
    return {activate(){if(!latest.current.props.canRead)throw Error("3D access changed");initialGlobe.current=null;engineRef.current=engine;setSceneInfo("");setSceneLayers([]);setPicked("");setPickedModel("");engine.activate();engine.select(latest.current.props.selectedKey)},dispose(){if(engineRef.current===engine)engineRef.current=null;engine.dispose()}};
   }if(!m||!target)throw Error("Missing 3D camera");
   const tileChoice=latest.current.tileset;
   if(tileChoice){try{
    const prefix=latest.current.tilesPath+"/"+encodeURIComponent(tileChoice.id);
    const {parseTileset}=await import("@openvietgis/spatial-workspace/tileset"),{prepareTiles3d}=await import("@openvietgis/spatial-workspace/tiles3d");
    const raw=await p.client.request<unknown>(prefix+"/tileset.json",{signal,cache:"no-store"}),root=parseTileset(raw);
    let engine:SelectableTileEngine,active=false,request:AbortController|null=null,hit:TileHit|null=null;
    const enabled=()=>active&&latest.current.tileset===tileChoice&&latest.current.props.canRead;
    const resolve=async(h:TileHit,s:AbortSignal)=>parseTileFeature(await p.client.request<unknown>(prefix+"/feature?"+new URLSearchParams({uri:h.uri,triangle:String(h.triangle)}),{signal:s,cache:"no-store"}),tileChoice,h);
    const clear=()=>{request?.abort();request=null;hit=null;setTileFeature(null);setTileMessage("");setTileNavigating(false)};
    const failure=(e:unknown)=>{if(e instanceof ApiError&&e.status===401)p.expire();else setTileMessage("Không thể tra đối tượng nguồn. Hãy thử lại.")};
    const onPick=(h:TileHit|null)=>{if(!enabled())return;clear();navigation.current?.abort();selection.current=null;cadSelection.current=null;if(!h||!enabled())return;hit=h;const a=new AbortController();request=a;setTileMessage("Đang tra đối tượng…");void resolve(h,a.signal).then(v=>{if(!a.signal.aborted&&enabled()&&engine.highlightFeature(h,v.first_triangle,v.triangle_count)){setTileFeature(v);selection.current=v.state==="current"?v:null;setTileMessage("")}}).catch(e=>{if(!a.signal.aborted&&enabled())failure(e)})};
    const navigate=async(target:"gis"|CadLink)=>{if(!enabled()||!hit||latest.current.props.blocked)return;const h=hit;request?.abort();const a=new AbortController();request=a;setTileNavigating(true);setTileMessage("Đang kiểm tra nguồn…");try{const v=await resolve(h,a.signal);if(a.signal.aborted||!enabled())return;setTileFeature(v);selection.current=v.state==="current"?v:null;setTileMessage("");if(v.state!=="current")return;if(target==="gis"){if(await latest.current.props.onOpenTileFeature(v,a.signal)){if(!a.signal.aborted&&enabled())await controller.current?.switchTo("gis")}else if(!a.signal.aborted&&enabled())setTileMessage("GIS nguồn chưa sẵn sàng hoặc đã đổi. Tải lại GIS.")}else{const link=v.cad_links.find(l=>l.document_id===target.document_id&&l.version===target.version&&l.handle===target.handle);if(link){setFocus(link);cadSelection.current=link;selection.current=v;await controller.current?.switchTo("cad")}else setTileMessage("Liên kết CAD không còn hiệu lực.")}}catch(e){if(!a.signal.aborted&&enabled())failure(e)}finally{if(!a.signal.aborted&&enabled())setTileNavigating(false)}};
    const restore=async(source:SourceFeatureRef)=>{clear();const a=new AbortController();request=a;setTileMessage("Đang định vị đối tượng đã chọn…");try{const raw=await p.client.request<unknown>(prefix+"/feature-by-id?"+new URLSearchParams({source_id:source.source_id,layer_id:source.layer_id,feature_id:source.feature_id}),{signal:a.signal,cache:"no-store"});if(a.signal.aborted||!enabled())return;const v=parseLocatedFeature(raw,tileChoice,source);if(v.state!=="current"){setTileMessage("Bộ tile đã cũ. Tạo lại từ GIS để đồng bộ.");return}const h={uri:v.uri,triangle:v.first_triangle};if(await engine.focusFeature(h,v.first_triangle,v.triangle_count,a.signal)&&!a.signal.aborted&&enabled()){hit=h;setTileFeature(v);selection.current=v;setTileMessage("")}else if(!a.signal.aborted&&enabled())setTileMessage("Không định vị được tile trong ngân sách hiển thị.")}catch(e){if(!a.signal.aborted&&enabled()){if(e instanceof ApiError&&e.status===401)p.expire();else setTileMessage("Không có đối tượng đúng phiên bản trong bộ tile đã chọn.")}}};
    engine=tileChoice.provenance?.feature_picking!==true&&!latest.current.legacyTiles?await (await import("@openvietgis/spatial-workspace/cesium3d")).prepareCesiumTiles3d(target,root,"/api/v1"+prefix+"/tileset.json",signal,info=>{if(enabled())setSceneInfo(tileChoice.name+" · WGS84 ellipsoid · "+info)},imagery,legacyImagery):await prepareTiles3d(target,root,signal,async(uri,s)=>{try{const response=await p.client.requestRaw(prefix+"/"+uri,{cache:"no-store",signal:s});return await response.arrayBuffer()}catch(e){if(!s.aborted&&e instanceof ApiError&&e.status===401)p.expire();throw e}},info=>{if(enabled())setSceneInfo(tileChoice.name+" · WGS84 ellipsoid · "+info)},tileChoice.provenance?.feature_picking===true?onPick:undefined);
    return {activate(){if(latest.current.tileset!==tileChoice||!latest.current.props.canRead)throw Error("3D Tiles đã thay đổi");active=true;clear();setSceneInfo(tileChoice.name+" · WGS84 ellipsoid");tileCancel.current=()=>request?.abort();tileAction.current=target=>void navigate(target);engineRef.current=engine;setPicked("");setPickedModel("");setSceneLayers([{id:"tileset",label:tileChoice.name,visible:true}]);engine.activate();const source=selection.current;if(source&&tileChoice.provenance?.feature_picking===true)void restore(source)},dispose(){active=false;request?.abort();if(engineRef.current===engine){clear();tileCancel.current=null;tileAction.current=null;engineRef.current=null;footprintIds.current=new Set();setSceneLayers([]);setSceneInfo("")}engine.dispose()}};
   }catch(e){if(!signal.aborted){if(e instanceof ApiError&&e.status===401)p.expire();else setSceneError(e instanceof Error?e.message:"Không mở được 3D Tiles.")}throw e}}
   let grid:TerrainGrid|undefined;const models:NamedModel[]=[],modelSources=new Map<string,string>(),layerList:SceneLayer[]=[];
   try{
    if(o.demId){await loadCsrfToken(p.client);if(signal.aborted)throw new DOMException("Aborted","AbortError");const raw=await p.client.request<unknown>("/organizations/"+encodeURIComponent(scope.organizationId)+"/projects/"+encodeURIComponent(scope.projectId)+"/raster/layers/"+encodeURIComponent(o.demId)+"/terrain-preview",{method:"POST",body:JSON.stringify({elevation_unit:"metre",vertical_reference:o.reference,reference_label:o.label.trim(),acknowledge_dem:true}),signal,cache:"no-store"});grid=validateTerrain(raw,o.demId);if(grid.reference_label!==o.label.trim()||grid.vertical_reference!==o.reference)throw Error("Mốc cao độ DEM không khớp.")}
    if(signal.aborted)throw new DOMException("Aborted","AbortError");
    const features:Footprint[]=[];let excluded=0;
    if(choice)for(const r of p.rows){const h=r.feature.attributes[choice.attribute];if(r.layer.id!==choice.layer||(r.geometry?.type!=="Polygon"&&r.geometry?.type!=="MultiPolygon")||typeof h!=="number"||!Number.isFinite(h)||h<=0||h>10000)continue;let base=0;if(grid){const anchor=anchorOf(r.geometry),points=geometryPoints(r.geometry);const height=anchor&&sampleTerrain(grid,...anchor);if(height==null||!points.length||points.some(point=>sampleTerrain(grid!,...point)==null)){excluded++;continue}base=height-grid.render_origin_m}features.push({id:r.key,geometry:r.geometry,baseMetres:base,heightMetres:h})}
    if(grid)layerList.push({id:"terrain",label:grid.name,visible:presentation?.dem?.id===grid.source_id?presentation.dem.visible:true});
    if(features.length)layerList.push({id:"footprints",label:choice?.label??"Khối công trình GIS",visible:presentation?.footprint&&presentation.footprint.layer_id===choice?.layer&&presentation.footprint.height_field===choice?.attribute?presentation.footprint.visible:true});
    for(const item of checkModels(o)){const row=p.rows.find(r=>r.key===item.rowKey),anchor=item.saved?[item.saved.profile.longitude,item.saved.profile.latitude] as [number,number]:row&&anchorOf(row.geometry);if(!anchor)throw Error("Không tìm thấy điểm gắn "+item.name);const config=modelNumbers(item),ground=grid?sampleTerrain(grid,...anchor):0;if(ground==null)throw Error(item.name+" nằm ngoài DEM hoặc trong vùng NoData.");const id=modelId(item);models.push({id,placement:{model:item.mesh,longitude:anchor[0],latitude:anchor[1],altitude:ground-(grid?.render_origin_m??0)+config.offset,rotationDeg:config.rotationDeg,scale:config.scale}});modelSources.set(id,item.rowKey);layerList.push({id,label:item.name+(item.saved?" · v"+item.saved.version:" · nháp"),rowKey:item.rowKey,visible:presentation?.models.find(pin=>pin.id===id&&pin.version===item.saved?.version)?.visible??true})}
    if(o.pointCloud)layerList.push({id:"point-cloud",label:o.pointCloud.name,visible:true});
    if(o.localMesh)layerList.push({id:"local-mesh",label:o.localMesh.name,visible:true});
    if(!features.length&&!grid&&!models.length&&!o.pointCloud&&!o.localMesh)throw Error("Không có đối tượng 3D hợp lệ.");
    const view=footprint3d(features,"EPSG:4326",grid?"relative-terrain-reference":"relative-flat-reference"),center=m.getCenter().wrap(),camera={longitude:center.lng,latitude:center.lat,zoom:Math.min(22,m.getZoom()),bearing:m.getBearing(),pitch:58};
    if(grid){const [l,b,r,t]=grid.extent;[camera.longitude,camera.latitude]=geographic3857((l+r)/2,(b+t)/2);camera.zoom=Math.max(4,Math.min(19,Math.log2(2*WEB_WORLD/Math.max(r-l,t-b))))}else if(models.length>1){const points=models.map(m=>project3857(m.placement.longitude,m.placement.latitude)),xs=points.map(p=>p[0]),ys=points.map(p=>p[1]),l=Math.min(...xs),r=Math.max(...xs),b=Math.min(...ys),t=Math.max(...ys);if(r-l>WEB_WORLD)throw Error("Cảnh mô hình qua đường đổi ngày chưa hỗ trợ.");[camera.longitude,camera.latitude]=geographic3857((l+r)/2,(b+t)/2);camera.zoom=Math.max(0,Math.min(18,Math.log2(2*WEB_WORLD/Math.max(100,r-l,t-b))))}else if(models.length&&!features.length){camera.longitude=models[0]!.placement.longitude;camera.latitude=models[0]!.placement.latitude;camera.zoom=Math.max(15,Math.min(18,camera.zoom))}
    const localSurface=o.pointCloud??o.localMesh;if(localSurface){[camera.longitude,camera.latitude]=localSurface.center;const [w,s,e,n]=localSurface.bounds;camera.zoom=Math.min(19,Math.max(3,Math.log2(360/Math.max(.0005,e-w,n-s))));camera.pitch=35}else if(presentation)Object.assign(camera,presentation.camera);
    const {prepareCesium3d:prepareFootprint3d}=await import("@openvietgis/spatial-workspace/cesium3d");
    const ids=new Set(features.map(f=>f.id));let activated=false;const engine=await prepareFootprint3d(target,view,camera,signal,id=>{const current=latest.current.props;if(activated&&current.canRead&&current.rows===p.rows&&current.rows.some(r=>r.key===id)){setPickedModel("");setPicked(id);const row=current.rows.find(r=>r.key===id);selection.current=row?identity(row):null;cadSelection.current=null;current.onSelectRow(id)}},{terrain:grid,models,pointCloud:o.pointCloud?.points,pointStyle:o.pointCloud?{colorMode:o.pointCloud.colorMode??"intensity",pixelSize:o.pointCloud.pixelSize??3}:undefined,localMesh:o.localMesh,imagery,legacyImagery,vectors:vectors.filter(v=>!ids.has(v.id)),initialBasemap:p.basemapId,onBasemapChange:p.onBasemapChange,onModelPick(id){const current=latest.current.props,key=modelSources.get(id);if(!activated||!current.canRead||current.rows!==p.rows||!key)return;setPickedModel(id);setPicked("");const row=current.rows.find(row=>row.key===key);if(row){selection.current=identity(row);cadSelection.current=null;current.onSelectRow(key)}}});
    const info=localSurface?"WGS84 ellipsoid · dữ liệu cục bộ":grid?grid.name+" · "+grid.min_m.toFixed(2)+" → "+grid.max_m.toFixed(2)+" m · "+grid.reference_label+" · gốc hiển thị "+grid.render_origin_m.toFixed(2)+" m · "+grid.width+"×"+grid.height+" · NoData "+grid.nodata_count+ (excluded?" · "+excluded+" polygon ngoài DEM/NoData":""):"mốc phẳng 0 m";
    const description=info+(choice?" · "+choice.label+" · "+features.length+" polygon":"")+(o.model?" · "+o.model.name+(o.model.saved?" · kho v"+o.model.saved.version:" · mô hình phiên"):"")+(models.length>1?" · "+models.length+" mô hình":"")+(o.pointCloud?" · "+(o.pointCloud.format??"LAS")+" "+o.pointCloud.points.length.toLocaleString("vi-VN")+" điểm (ellipsoid)":"")+(o.localMesh?" · 2DM "+o.localMesh.triangles.length/3+" tam giác":"");
    return {activate(){if(latest.current.props.rows!==p.rows||latest.current.scene!==o||latest.current.savedView!==presentation||(grid&&!latest.current.props.rasters.some(r=>r.id===grid?.source_id)))throw Error("GIS data changed");activated=true;snapshot.current=p.rows;engineRef.current=engine;footprintIds.current=ids;const key=latest.current.props.selectedKey;setPicked(ids.has(key)?key:"");setSceneInfo(description);setSceneLayers(layerList);setPickedModel("");engine.activate();for(const layer of layerList)if(!layer.visible)engine.setLayerVisible(layer.id,false);engine.select(key)},dispose(){activated=false;if(engineRef.current===engine){snapshot.current=null;engineRef.current=null;footprintIds.current=new Set();setSceneInfo("");setSceneLayers([]);setPickedModel("")}engine.dispose()}};
   }catch(e){if(!signal.aborted){if(e instanceof ApiError&&e.status===401)p.expire();else setSceneError(e instanceof Error?e.message:"Không mở được 3D nâng cao.")}throw e}
  }});
  controller.current=c;setSession(c.state);return()=>{navigation.current?.abort();controller.current=null;c.dispose()};
 },[scope.accountId,scope.organizationId,scope.projectId]);
 useEffect(()=>{controller.current?.revalidate();if(snapshot.current&&snapshot.current!==rows)void controller.current?.switchTo("gis");else if(session.active==="3d"&&props.canRead&&!tileset&&!snapshot.current)engineRef.current?.replaceVectors?.(rows.flatMap(r=>r.geometry?[{id:r.key,geometry:r.geometry,color:r.color}]:[]),props.selectedKey)},[props.canRead,rows,field,props.rasters,scene,tileset]);
 useEffect(()=>{if(!props.canRead){navigation.current?.abort();selection.current=null;cadSelection.current=null;setFocus(null);setFocusChoices([]);setSyncMessage("");setScene(emptyScene());setSettings(false);setSceneBusy(false);setSceneError("");setSceneCatalog(false);setCatalogBusy(false);setSavedScene(null);setSavedView(null);setTileset(null);setLegacyTiles(false);setTilesOpen(false);setTilesBusy(false)}},[props.canRead]);
 useEffect(()=>{if(cadPublished&&!cadBusy){setCadPublished(false);setCadLinkEpoch(e=>e+1);void controller.current?.switchTo("gis").then(()=>latest.current.props.onCadImport())}},[cadPublished,cadBusy]);
 useEffect(()=>{if(session.active==="gis")requestAnimationFrame(()=>props.camera()?.resize())},[session.active]);
 useEffect(()=>{if(session.active==="3d"){const key=props.selectedKey;engineRef.current?.select(key);setPicked(footprintIds.current.has(key)?key:"")}},[props.selectedKey,session.active]);
 const active=session.active;
 useEffect(()=>{if(active!=="cad"||!props.canRead)setCadComparisons([])},[active,props.canRead]);
 const [surveyTerrain,setSurveyTerrain]=useState(false);
 const terrainMap=props.camera();
 const terrainAvailable=!!terrainMap&&props.mapReady===true&&props.canRead&&!props.blocked&&!session.pending&&active==="gis";
 useEffect(()=>{if(active!=="gis"||!props.canRead||props.blocked)setSurveyTerrain(false)},[active,props.canRead,props.blocked]);
 const empty3d=active==="3d"&&sceneLayers.length===0&&!tileset;
 const globeReady=active==="3d"&&props.canRead&&!session.pending;
 useEffect(()=>{
  if(globeReady)return;
  engineRef.current?.focusLocation(null);
  setGlobeSearch(false);
 },[globeReady]);
 const closeGlobeSearch=()=>{
  engineRef.current?.focusLocation(null);
  setGlobeSearch(false);
 };
 const globeCenter=():Point|null=>{
  if(!latest.current.props.canRead||controller.current?.state.active!=="3d")return null;
  const camera=engineRef.current?.getCamera();
  const point=camera&&[camera.longitude,camera.latitude];
  return validPoint(point)?point:null;
 };
 const focusGlobePlace=(place:Place):boolean=>{
  if(!latest.current.props.canRead||controller.current?.state.active!=="3d"||controller.current.state.pending)return false;
  const target=placeTarget(place),engine=engineRef.current;
  if(!target||!engine)return false;
  engine.focusLocation(target);
  return true;
 };
 useEffect(()=>{if(!empty3d||!props.canRead)return;const capture=()=>{if(!latest.current.props.canRead||controller.current?.state.active!=="3d")return;try{const camera=validGlobeCamera(engineRef.current?.getCamera());if(camera)writePreference(globeResumeKey,camera)}catch{}};const timer=window.setInterval(capture,2000);window.addEventListener("pagehide",capture);return()=>{clearInterval(timer);window.removeEventListener("pagehide",capture)}},[empty3d,props.canRead,globeResumeKey]);

 useEffect(()=>{
  if(restoreStarted.current||!controller.current)return;
  if(!props.canRead){if(restoringCad&&!props.accessPending){restoreStarted.current=true;setRestoringCad(false)}return;}
  const desired=restoreMode;
  if(desired==="3d"&&!props.mapReady)return;
  restoreStarted.current=true;
  if(desired==="gis"){restoreFinished.current=true;return}
  const c=controller.current;
  void c.switchTo(desired).finally(()=>{if(controller.current===c){restoreFinished.current=true;setRestoringCad(false);try{localStorage.setItem(modeKey,c.state.active)}catch{}}});
 },[props.canRead,props.mapReady,modeKey,props.accessPending,restoringCad,restoreMode]);
 useEffect(()=>{if(restoreFinished.current){try{localStorage.setItem(modeKey,active)}catch{}}},[active,modeKey]);
 useEffect(()=>{if(!restoringCad)props.onModeChange?.(active)},[active,props.onModeChange,restoringCad]);
 const selectedModelLayer=sceneLayers.find(l=>l.id===pickedModel&&l.visible);
 const selectedModelSource=selectedModelLayer?.rowKey?rows.find(row=>row.key===selectedModelLayer.rowKey):undefined;
 const [cloudLodStatus,setCloudLodStatus]=useState("");
 const cloudVisible=sceneLayers.some(l=>l.id==="point-cloud"&&l.visible);
 useEffect(()=>{
  setCloudLodStatus("");
  const cloud=scene.pointCloud,engine=engineRef.current;
  if(session.active!=="3d"||!props.canRead||tileset||!cloudVisible||!cloud?.remote||!engine?.replacePointCloud||!engine.onCameraSettled)return;
  let live=true;const valid=()=>live&&engineRef.current===engine&&latest.current.props.canRead&&latest.current.scene.pointCloud===cloud&&controller.current?.state.active==="3d";
  const lod=new PointCloudLod(cloud.remote,cloud,(next)=>{if(valid())engine.replacePointCloud?.(next.points)},message=>{if(valid())setCloudLodStatus(message)});
  // Restore the known initial snapshot when resuming after a hidden layer.
  engine.replacePointCloud(cloud.points);
  const stop=engine.onCameraSettled(camera=>{if(valid())lod.update(camera)});
  if(valid())lod.update(engine.getCamera());
  return()=>{live=false;stop();lod.dispose()};
 },[session.active,props.canRead,scene.pointCloud,tileset,cloudVisible]);
 const meshDataset=scene.localMesh?.dataset;
 const appliedMesh=useRef<{engine:SelectableFootprintEngine;dataset:typeof meshDataset;frame:number}|null>(null);
 const meshFrameCount=meshDataset?.times.length??0;
 useEffect(()=>{appliedMesh.current=null;setMeshFrame(0);setMeshPlaying(false)},[session.active,meshDataset]);
 useEffect(()=>{if(session.active!=="3d"||!props.canRead||!meshDataset||tileset)return;try{const engine=engineRef.current;if(!engine?.setMeshFrame)return;if(appliedMesh.current?.engine!==engine||appliedMesh.current.dataset!==meshDataset){appliedMesh.current={engine,dataset:meshDataset,frame:0};return}if(appliedMesh.current.frame===meshFrame)return;engine.setMeshFrame(meshFrame);appliedMesh.current={engine,dataset:meshDataset,frame:meshFrame};setSceneError("")}catch(e){setMeshPlaying(false);setSceneError(e instanceof Error?e.message:String(e))}},[session.active,props.canRead,meshDataset,meshFrame,tileset]);
 useEffect(()=>{if(!meshPlaying||session.active!=="3d"||!props.canRead||tileset||meshFrameCount<2)return;const timer=window.setTimeout(()=>{if(meshFrame+1>=meshFrameCount)setMeshPlaying(false);else setMeshFrame(meshFrame+1)},1000);return()=>window.clearTimeout(timer)},[meshPlaying,meshFrame,meshFrameCount,session.active,props.canRead,tileset]);
 const toggleLayer=(id:string,visible:boolean)=>{if(!latest.current.props.canRead||active!=="3d")return;engineRef.current?.setLayerVisible(id,visible);setSceneLayers(old=>old.map(l=>l.id===id?{...l,visible}:l));if(!visible&&pickedModel===id){engineRef.current?.selectModel("");setPickedModel("")}};
 const captureScene=():SceneProfile=>{
  if(scene.pointCloud||scene.localMesh)throw Error("LAS / 2DM là dữ liệu phiên cục bộ, chưa hỗ trợ lưu vào cảnh dự án.");
  if(tileset||active!=="3d"||!props.canRead||!engineRef.current)throw Error("Mở cảnh 3D trước khi lưu.");
  const c=engineRef.current.getCamera(),models=checkModels(scene).map(m=>{const v=m.saved,n=modelNumbers(m);if(!v||!matchesReference(scene,v)||n.scale!==v.profile.scale||n.rotationDeg!==v.profile.rotation_deg||n.offset!==v.profile.offset_m)throw Error("Hãy lưu định vị mọi mô hình nháp/đã sửa trước khi lưu cảnh.");return {id:v.id,version:v.version,visible:sceneLayers.find(l=>l.id===v.id)?.visible??true}});
  const dem=scene.demId?{id:scene.demId,vertical_reference:scene.reference,reference_label:scene.label.trim(),visible:sceneLayers.find(l=>l.id==="terrain")?.visible??true}:null;
  const footprint=selectedField&&sceneLayers.some(l=>l.id==="footprints")?{layer_id:selectedField.layer,height_field:selectedField.attribute,visible:sceneLayers.find(l=>l.id==="footprints")?.visible??true}:null;
  return {models,dem,footprint,camera:{crs_code:4326,longitude:c.longitude,latitude:c.latitude,zoom:c.zoom,bearing:c.bearing,pitch:c.pitch??58}}
 };
 const loadScene=(record:SceneRecord,models:LocalModel[])=>{
  if(!latest.current.props.canRead||active!=="gis")throw Error("Cảnh không còn khả dụng.");
  const p=record.profile,key=p.footprint?JSON.stringify([p.footprint.layer_id,p.footprint.height_field]):"";
  if(key&&!options.some(o=>o.key===key))throw Error("Bật lớp GIS nguồn và trường chiều cao trước khi mở cảnh.");
  if(p.dem&&!props.rasters.some(r=>r.id===p.dem?.id&&eligibleDem(r)))throw Error("DEM của cảnh không còn khả dụng.");
  setField(key);setScene({demId:p.dem?.id??"",reference:p.dem?.vertical_reference??"local",label:p.dem?.reference_label??"",ack:false,model:null,models});setSavedScene(record);setSavedView(p);setSettings(true);
 };
 const go=async(mode:SpatialMode,preferred?:CadLink):Promise<boolean>=>{
  const c=controller.current,p=latest.current.props;if(!c)return false;const from=c.state.active;
  navigation.current?.abort();const a=new AbortController();navigation.current=a;
  if(mode===from){await c.switchTo(mode);return true}if(c.state.pending)await c.switchTo(from);
  if(!p.canRead){c.revalidate();return false}if(p.blocked||latest.current.cadBusy||latest.current.sceneBusy||latest.current.catalogBusy||latest.current.tilesBusy){await c.switchTo(mode);return c.state.active===mode}
  if(!capability(mode).available){await c.switchTo(mode);return false}
  if(from==="gis"||(from==="3d"&&!latest.current.tileset)){const r=p.selectedSourceRow??p.rows.find(v=>v.key===p.selectedKey);selection.current=r?identity(r):null;cadSelection.current=null}
  if(preferred&&selection.current&&preferred.source_id===selection.current.source_id&&preferred.layer_id===selection.current.layer_id&&preferred.feature_id===selection.current.feature_id)cadSelection.current=preferred;
  if(from==="3d"&&latest.current.tileset)tileCancel.current?.();
  setSyncMessage("");
  const valid=()=>!a.signal.aborted&&latest.current.props.canRead&&controller.current===c&&c.state.active===from;
  try{
   if(from==="cad"&&cadSelection.current){const link=cadSelection.current,raw=await p.client.request<CadLinks>(latest.current.path+"/"+encodeURIComponent(link.document_id)+"/versions/"+link.version+"/links?handle="+encodeURIComponent(link.handle),{signal:a.signal,cache:"no-store"});if(!valid())return false;if(!raw.items.some(v=>validLink(v)&&sameLink(v,link))){selection.current=null;cadSelection.current=null;setSyncMessage("Liên kết CAD đã thay đổi.");if(mode!=="gis")return false}}
   const source=selection.current;
   if((mode==="gis"&&from==="cad")||(mode==="gis"&&from==="3d"&&latest.current.tileset)||(mode==="3d"&&from==="cad"&&!latest.current.tileset)){
    if(source){let opened=false;try{opened=await p.onOpenTileFeature(source,a.signal)}catch(e){if(!(e instanceof ApiError)||![404,409].includes(e.status))throw e}if(!opened){if(!valid())return false;setSyncMessage("Đối tượng GIS không còn đúng phiên bản hoặc chưa sẵn sàng.");if(mode!=="gis")return false;selection.current=null;cadSelection.current=null;p.onClearSelection()}}
    else p.onClearSelection();
   }
   if(!valid())return false;let camera:GeographicCamera|undefined;if(from==="3d"){try{camera=validGlobeCamera(engineRef.current?.getCamera())??undefined;if(empty3d&&camera)writePreference(globeResumeKey,camera)}catch{}}await c.switchTo(mode);if(c.state.active===mode&&camera&&mode==="gis"&&!a.signal.aborted&&controller.current===c&&latest.current.props.canRead){p.camera()?.jumpTo({center:[camera.longitude,camera.latitude],zoom:camera.zoom,bearing:camera.bearing,pitch:0})}return c.state.active===mode;
  }catch(e){if(valid()){if(e instanceof ApiError&&e.status===401)p.expire();else setSyncMessage("Không thể đồng bộ đối tượng. Hãy tải lại dữ liệu.")}return false}
 };
 const pickLink=(link:CadLink,mode:"gis"|"3d")=>{chooseCad(link);return go(mode)};
 useEffect(()=>{if(session.active==="gis"){navigation.current?.abort();if(controller.current?.state.pending)void controller.current.switchTo("gis")}},[props.selectedKey]);
 const sceneControls=<aside className="ovg-scene-layers" aria-label="Các lớp 3D"><strong>Các lớp 3D</strong>{sceneLayers.map(l=><label key={l.id}><input type="checkbox" checked={l.visible} onChange={e=>toggleLayer(l.id,e.target.checked)}/><span>{l.label}</span></label>)}{cloudLodStatus&&<p role="status">{cloudLodStatus}</p>}{engineRef.current?.analysis&&<PointCloudTools analysis={engineRef.current.analysis} hasPoints={!!scene.pointCloud&&!tileset}/>}{!tileset&&meshDataset&&meshFrameCount>0&&<section aria-label="Mesh temporal"><strong>{meshDataset.name}{meshDataset.kind==="vector"?" · độ lớn vector":""}</strong><p>Thang màu cố định: {meshDataset.min.toPrecision(4)}–{meshDataset.max.toPrecision(4)} {meshDataset.unit}</p><output>{new Date(meshDataset.times[Math.min(meshFrame,meshFrameCount-1)]!).toISOString()}</output><label>Khung thời gian<input type="range" min={0} max={meshFrameCount-1} value={Math.min(meshFrame,meshFrameCount-1)} onChange={e=>{setMeshPlaying(false);setMeshFrame(Number(e.target.value))}}/></label><button disabled={meshFrameCount<2} onClick={()=>{if(!meshPlaying&&meshFrame>=meshFrameCount-1)setMeshFrame(0);setMeshPlaying(!meshPlaying)}}>{meshPlaying?"Dừng":"Phát"}</button><small>{meshFrame+1}/{meshFrameCount} · 1 giây/khung · không nội suy; mặt có nút NULL không hiển thị.</small></section>}{sceneError&&<p role="alert">{sceneError}</p>}{tileset&&tileset.provenance?.feature_picking!==true&&<button disabled={props.blocked||!!session.pending} onClick={async()=>{if(await go("gis")){const next=!legacyTiles;latest.current.legacyTiles=next;setLegacyTiles(next);await go("3d")}}}>{legacyTiles?"Dùng CesiumJS":"Chế độ tương thích"}</button>}{tileset&&<TileFeaturePanel record={tileset} feature={tileFeature} message={tileMessage} busy={tileNavigating||props.blocked||!!session.pending} onNavigate={target=>tileAction.current?.(target)}/>}{selectedModelLayer&&<section aria-label="Công trình đang chọn"><strong>{selectedModelLayer.label}</strong><small>{selectedModelSource?selectedModelSource.layer.name+" · "+selectedModelSource.feature.feature_id:"Đối tượng GIS nguồn không có trong lớp đang hiển thị."}</small><button disabled={!selectedModelSource} onClick={()=>{if(selectedModelSource&&latest.current.props.canRead){latest.current.props.onSelectRow(selectedModelSource.key);void controller.current?.switchTo("gis")}}}>Xem đối tượng GIS</button></section>}</aside>;
 const compareKey=(d:CadVersion)=>"cad-preview:"+d.id+":"+d.version;
 const addCadComparison=(d:CadVersion)=>{if(cadBusy||props.blocked||!props.canRead||d.format!=="dxf"||d.byte_size>4*1024*1024||!(/^[a-zA-Z0-9-]{1,64}$/).test(d.id)||!Number.isSafeInteger(d.version)||d.version<1)return;setCadComparisons(old=>old.some(x=>compareKey(x)===compareKey(d))||old.length>=2?old:[...old,d])};
 const cadDrawing=<CadVault key={cadResumeKey} client={client} path={path} resumeKey={cadResumeKey} initial={docs} scope={scope} canEdit={props.canEdit} onBusy={setCadBusy} expire={props.expire} onImported={()=>setCadPublished(true)} focus={focus} choices={focusChoices} onSelection={chooseCad} onPickLink={pickLink} onCompare={cadComparisons.length<2?addCadComparison:undefined}/>;
 const cadPanelLinks=cadLinkSelection?[cadLinkSelection]:focusChoices.length?focusChoices:focus?[focus]:[];
 const cadLinks=<section aria-label="Liên kết bản vẽ với GIS"><h3>Liên kết bản vẽ với GIS</h3><p>{props.canEdit?"Có quyền biên tập CAD":"Chỉ đọc"}</p>{cadPanelLinks.length?<>{cadPanelLinks.map(link=><article key={link.document_id+":"+link.version+":"+link.handle+":"+link.layer_id}><strong>{link.filename} · v{link.version}</strong><p>{link.layer_name} · {link.handle}</p><small>{link.original_revision?"Phiên bản nguồn":"GIS đã thay đổi từ lần nhập"}</small><div><button type="button" disabled={cadBusy||props.blocked||!!session.pending} onClick={()=>void pickLink(link,"gis")}>Xem trong GIS</button><button type="button" disabled={cadBusy||props.blocked||!!session.pending} onClick={()=>void pickLink(link,"3d")}>Xem trong 3D</button></div></article>)}</>:<p>Chọn hoặc tra cứu đối tượng liên kết trong bản vẽ để xem nguồn GIS.</p>}</section>;
 const topbar=document.getElementById("ovg-workspace-topbar");
 const railArea:WorkArea=restoringCad?"cad":active==="gis"?restoreMapWorkspace(props.area):active;
 const railLocked=restoringCad||!!session.pending||props.blocked||cadBusy||sceneBusy||catalogBusy||tilesBusy;
 const railUnavailable=(area:RailEntry)=>{
  if(area==="home")return undefined;
  if(!props.canRead)return props.accessReason??"Chưa xác minh quyền đọc dự án.";
  if(area==="cad"||area==="3d"){const cap=capability(area);return cap.available?undefined:cap.reason;}
  if(area==="ai"&&!props.aiAvailable)return "AI Copilot cần bản đồ và Dockview sẵn sàng.";
 };
 const chooseArea=async(area:WorkArea)=>{
  if(railLocked||railUnavailable(area))return;
  if(area==="home"){props.onOpenProject?.();return;}
  if(area==="cad"||area==="3d"){await go(area);return;}
  if(active!=="gis"&&!await go("gis"))return;
  props.onAreaChange?.(area);
 };
 const chooseUtility=(utility:RailUtility)=>{
  if(railLocked||railUnavailable(utility))return;
  if(utility==="ai")props.onOpenAi?.();
  else props.onOpenPlugin?.();
 };

 const workspaceSwitch=<div className="ovg-workspace-switch" role="group" aria-label="Không gian làm việc"><button aria-pressed={!restoringCad&&active!=="cad"} disabled={restoringCad} onClick={()=>{if(active==="cad")void go("gis")}}>GIS</button><button aria-pressed={restoringCad||active==="cad"} disabled={restoringCad} aria-disabled={!capability("cad").available} onClick={()=>void go("cad")}>CAD</button></div>;
 const mapSwitch=<div className="ovg-map-mode" role="group" aria-label="Chế độ bản đồ"><button aria-pressed={active==="gis"&&!surveyTerrain} onClick={()=>{setSurveyTerrain(false);void go("gis")}}>2D</button><button aria-pressed={active==="gis"&&surveyTerrain} disabled={!terrainAvailable} title="Địa hình thực tế trên bản đồ GIS (MapLibre)" onClick={()=>setSurveyTerrain(true)}>Địa hình 3D</button><button aria-pressed={active==="3d"} aria-disabled={!capability("3d").available} title="Địa cầu 3D nâng cao · Cesium" onClick={()=>void go("3d")}>Địa cầu</button>{globeReady&&<button type="button" aria-pressed={globeSearch} onClick={()=>globeSearch?closeGlobeSearch():setGlobeSearch(true)}>Tìm địa điểm 3D</button>}<details data-surface="popover" className="ovg-map-3d-options"><summary aria-label="Thiết lập 3D" title="Dữ liệu và hiển thị 3D">⚙</summary><div className="ovg-map-3d-options-body">{props.onEngineering&&<button disabled={active!=="gis"||!props.canRead||props.blocked||!!session.pending} onClick={e=>{e.currentTarget.closest("details")?.removeAttribute("open");setSurveyTerrain(false);props.onEngineering?.()}}>Địa hình kỹ thuật · DEM / TIN</button>}{active==="3d"&&<small>Chuyển 2D để thiết lập nguồn hoặc biên tập dữ liệu.</small>}<label>Chiều cao 3D (m) <select id="ovg-3d-height" disabled={!!tileset||tilesBusy||active!=="gis"||!props.canRead||!!session.pending} value={field} onChange={e=>setField(e.target.value)}><option value="">Chọn trường số</option>{props.canRead&&options.map(o=><option key={o.key} value={o.key}>{o.label}</option>)}</select></label><button disabled={!!tileset||tilesBusy||active!=="gis"||!props.canRead||!!session.pending} aria-expanded={settings&&active==="gis"} onClick={()=>setSettings(v=>!v)}>3D nâng cao</button><button disabled={!!tileset||tilesBusy||!props.canRead||!!session.pending||catalogBusy||sceneBusy} aria-expanded={sceneCatalog} onClick={()=>setSceneCatalog(v=>!v)}>Cảnh 3D</button><button disabled={active!=="gis"||!props.canRead||!!session.pending||tilesBusy||catalogBusy||sceneBusy} aria-expanded={tilesOpen&&active==="gis"} onClick={()=>setTilesOpen(v=>!v)}>3D Tiles{tileset?" · "+tileset.name:""}</button></div></details></div>;
 return <div className="ovg-spatial-workspace" data-workspace-mode={restoringCad?"cad-loading":active}>
 {props.adaptive&&railHost?createPortal(<AdaptiveRail active={railArea} onChoose={area=>void chooseArea(area)} onUtility={chooseUtility} unavailable={railUnavailable} locked={railLocked}/>,railHost):topbar?createPortal(workspaceSwitch,topbar):workspaceSwitch}
 {props.adaptive&&topbar&&active==="gis"&&createPortal(<WorkbenchSearchButton onClick={()=>window.dispatchEvent(new Event("ovg:open-command-palette"))}/>,topbar)}
 {props.adaptive&&active!=="gis"&&<div className="ovg-adaptive-contextbar"><strong>{active==="cad"?"CAD · Bản vẽ kỹ thuật":"3D · Cảnh và địa hình"}</strong><span>{active==="cad"?"Dùng kho bản vẽ, thuộc tính và công cụ biên tập của tài liệu đang mở.":"Dùng công cụ cảnh 3D, lớp và điều hướng trên canvas."}</span></div>}
 {props.sceneDockHost&&active==="3d"&&props.canRead&&createPortal(<>{empty3d?<p role="status">Chưa có lớp trong cảnh 3D.</p>:sceneControls}</>,props.sceneDockHost)}
 
 {(restoringCad||session.error||session.pending)&&<div className="ovg-mode-status" role="status">{session.error??(restoringCad?"Đang mở CAD…":"Đang mở chế độ…")}</div>}
 {active!=="cad"&&!(active==="3d"&&tileset)&&props.canRead&&selectedRow&&sourceLinks.key===props.selectedKey&&sourceLinks.items.map(link=><button key={link.document_id+":"+link.version+":"+link.handle+":"+link.layer_id} title={link.original_revision?"Liên kết bản vẽ gốc":"GIS đã thay đổi từ lần nhập"} onClick={()=>void go("cad",link)}>CAD nguồn · v{link.version} · {link.handle}</button>)} {!props.canRead&&<div className="ovg-mode-access-note" role="status"><span>{props.accessReason??"CAD và 3D chưa khả dụng."}</span></div>}
 {syncMessage&&props.canRead&&<p role="status" className="ovg-3d-error">{syncMessage}</p>}{active==="gis"&&props.canRead&&tilesOpen&&<TilesetPanel client={client} path={tilesPath} layers={[...new Map(rows.map(r=>[r.layer.id,r.layer])).values()]} selected={tileset} onSelect={v=>{setTileset(v);setLegacyTiles(false);if(v){setSceneCatalog(false);setSettings(false)}}} canEdit={props.canEdit} enabled={!props.blocked&&!session.pending&&!catalogBusy&&!sceneBusy} onBusy={setTilesBusy} expire={props.expire}/>}
 {props.canRead&&!tileset&&sceneCatalog&&active!=="cad"&&<SavedScenePanel client={client} path={scenePath} modelPath={modelPath} mode={active} enabled={!props.blocked&&!session.pending&&!sceneBusy} canEdit={props.canEdit} selected={savedScene} onSave={r=>{setSavedScene(r);setSavedView(r.profile)}} onLoad={loadScene} capture={captureScene} onBusy={setCatalogBusy} expire={props.expire}/>}
 {active==="gis"&&props.canRead&&!tileset&&settings&&<Spatial3DSettings options={scene} onChange={setScene} rasters={props.rasters} row={selectedRow} rows={rows} enabled={!session.pending&&!props.blocked&&!catalogBusy} onBusy={setSceneBusy} client={client} modelPath={modelPath} canEdit={props.canEdit} expire={props.expire}/>}{active==="gis"&&sceneError&&<p role="alert" className="ovg-3d-error">{sceneError}</p>}
 <div className="ovg-spatial-body"><div style={{display:!restoringCad&&active!=="cad"?"contents":"none"}} inert={restoringCad||active==="cad"}>{props.children}</div>
 <div className="ovg-alternate-pane" data-ovg-alternate-active={active==="cad"?active:undefined} style={{display:active==="cad"&&props.canRead?undefined:"none"}} ref={host}>
 {active==="cad"&&props.canRead&&<CadDockview scope={{account:scope.accountId,project:scope.organizationId+":"+scope.projectId,workspace:"cad"}} drawing={cadDrawing} links={cadLinks} ai={props.aiPanel} activatePanel={props.aiActivation} comparisons={cadComparisons.map(d=>({id:compareKey(d),title:(d.filename.slice(0,120)+" · v"+d.version+" (chỉ đọc)"),content:<NativeDxfPanel key={compareKey(d)} client={client} path={path} document={d} scope={scope} writable={false} canEdit={false} snapshot expire={props.expire} close={()=>setCadComparisons(old=>old.filter(x=>compareKey(x)!==compareKey(d)))}/>}))} locked={cadBusy||props.blocked||!!session.pending}/>}
 </div>
 {props.mapHost===undefined&&<div ref={setFallbackHost} className="ovg-test-map-host"/>}
 {(props.mapHost??fallbackHost)&&createPortal(<><div className="ovg-map-3d-host" ref={map3dHost} data-ovg-alternate-active={active==="3d"?active:undefined} style={{visibility:active==="3d"&&props.canRead?"visible":"hidden",pointerEvents:active==="3d"&&props.canRead?"auto":"none"}}>
 {globeReady&&globeSearch&&<GlobePlaceSearch client={client} scope={scope} center={globeCenter} focusPlace={focusGlobePlace} close={closeGlobeSearch} importLayer={props.importNavigationLayer}/>}
 {active==="3d"&&props.canRead&&empty3d&&<small className="ovg-shared-3d-caption">GIS 3D · lớp vector đã tải · tối đa 5.000 đối tượng / 100.000 đỉnh</small>}{active==="3d"&&props.canRead&&!empty3d&&<><div className="ovg-3d-note">{tileset&&(tileset.provenance?.feature_picking===true||legacyTiles)?"3D Tiles · MapLibre (tương thích)":"CesiumJS · 3D"} · {sceneInfo}{picked&&" · Đối tượng: "+picked}</div>{!props.sceneDockHost&&sceneControls}</>}
 </div>{active!=="cad"&&mapSwitch}{surveyTerrain&&active==="gis"&&props.canRead&&!props.blocked&&terrainMap&&<SurveyTerrain map={terrainMap} onClose={()=>setSurveyTerrain(false)}/>}</>,(props.mapHost??fallbackHost)!)}</div></div>;
}
