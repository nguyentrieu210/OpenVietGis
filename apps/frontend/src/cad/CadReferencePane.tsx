// SPEC 102: read-only CAD ↔ GIS references beside the map in the one Studio Workbench.
// CAD in GIS: server-decoded DXF (handles kept) drawn on the map. GIS and raster in CAD:
// drawn under the same-origin viewer through the server's reviewed placement. Nothing is written back.
import {useEffect,useLayoutEffect,useRef,useState,type RefObject} from "react";
import type * as ml from "../map-surface";
import {ApiError,loadCsrfToken,readSpatialFeatures,type ApiClient,type SpatialLayer} from "@openvietgis/client-sdk";
import type {ProjectScope} from "@openvietgis/spatial-workspace/session";
import {gisLayerReference,rasterReference,type CadPlacement,type ReferenceRejection,type SpatialReference} from "@openvietgis/spatial-workspace/spatial-reference";
import {NativeDxfPanel} from "../NativeDxfPanel";
import type {DxfView} from "./native-dxf";
import type {CadFileVersion} from "./CadEditorPanel";
import type {StoredRaster} from "../raster/ProjectRaster";
import {cadReferenceEndpoint,parseCadReference,referenceMessage,rejectionFromStatus,type CadReferenceLayer} from "./cad-reference";
import {cadReferenceAt,syncCadReferenceLayers} from "./cad-reference-overlay";
import {checkGisPage,gisReferenceState,gisToDrawing,type SvgShape} from "./gis-reference";
import {planRasterUnderlay,rasterTilePath} from "./raster-underlay";
import {validLink,type CadLink} from "../TileFeaturePanel";

type Frame={doc:CadFileVersion;layer:CadReferenceLayer};
type MapRef=Frame&{visible:boolean};
type GisRef={ref:SpatialReference;frame:string;shapes:SvgShape[]};
const MAX_PAGES=50;
const RASTER_TEXT={outside:"Ảnh nền nằm ngoài vùng đang xem.",limit:"Vùng xem cần quá nhiều ô ảnh; hãy phóng to.",unsupported:"Ảnh nền không dùng được với bản vẽ này."};
const lossText=(l:CadReferenceLayer)=>l.loss.partial||l.loss.unsupported||l.loss.dropped?"Đã hiện "+l.featureCount+" đối tượng; bỏ qua "+(l.loss.unsupported+l.loss.dropped)+" đối tượng không hỗ trợ (chỉ đọc).":"Đã hiện "+l.featureCount+" đối tượng CAD (chỉ đọc).";

/** Raster tiles under the drawing, planned for the viewer's measured size. A refusal is reported, never drawn as a guess. */
function RasterTiles({client,scope,raster,placement,view,onStatus}:{client:ApiClient;scope:ProjectScope;raster:StoredRaster|undefined;placement:CadPlacement;view:DxfView;onStatus:(text:string)=>void}){
 const g=useRef<SVGGElement>(null),[box,setBox]=useState<readonly [number,number]|null>(null);
 useLayoutEffect(()=>{const svg=g.current?.ownerSVGElement;if(!svg)return;const measure=()=>setBox([svg.clientWidth,svg.clientHeight]);measure();const o=new ResizeObserver(measure);o.observe(svg);return()=>o.disconnect()},[]);
 // The viewer letterboxes the drawing (xMidYMid meet), so the drawn width is bounded by both sides.
 const px=box&&view.h>0?Math.min(box[0],box[1]*view.w/view.h):0,ref=raster?rasterReference(scope,raster,{read:true}):null;
 const plan=raster&&ref?.ok&&px>0?planRasterUnderlay(placement,view,{reference:ref.reference,bounds:raster.bounds,maxzoom:raster.maxzoom},{pixelWidth:px}):null;
 const status=ref&&!ref.ok?referenceMessage(ref.reason):plan&&!plan.ok?RASTER_TEXT[plan.reason]:"";
 useEffect(()=>{onStatus(status)},[status]);
 useEffect(()=>()=>onStatus(""),[]);
 return <g ref={g} data-ovg-raster-pixels={Math.round(px)}>{raster&&plan?.ok&&plan.tiles.map(t=><image key={t.z+"/"+t.x+"/"+t.y} href={client.url(rasterTilePath(scope.organizationId,scope.projectId,raster.id,t))} x={0} y={0} width={t.size} height={t.size} preserveAspectRatio="none" transform={t.transform} opacity={0.85}/>)}</g>;
}

export function CadReferencePane({client,scope,map,ready,layers,rasters,expire}:{client:ApiClient;scope:ProjectScope;map:RefObject<ml.Map|null>;ready:boolean;layers:readonly SpatialLayer[];rasters:readonly StoredRaster[];expire:()=>void}){
 const base="/organizations/"+encodeURIComponent(scope.organizationId)+"/projects/"+encodeURIComponent(scope.projectId)+"/cad";
 const [docs,setDocs]=useState<CadFileVersion[]>([]),[docId,setDocId]=useState(""),[versions,setVersions]=useState<CadFileVersion[]>([]),[ver,setVer]=useState(0);
 const [frame,setFrame]=useState<Frame|null>(null),[onMap,setOnMap]=useState<MapRef[]>([]),[gis,setGis]=useState<Record<string,GisRef>>({}),[rasterId,setRasterId]=useState("");
 const [message,setMessage]=useState(""),[busy,setBusy]=useState(false),[rasterNote,setRasterNote]=useState("");
 // Bumped only when the project scope changes; late results from the old scope are dropped.
 const epoch=useRef(0),frameKey=useRef("");
 frameKey.current=frame?.layer.reference.key??"";
 const doc=versions.find(v=>v.version===ver)??null;
 const fail=(e:unknown)=>{if(e instanceof ApiError){if(e.status===401){expire();return}void e.readPayload().then(p=>setMessage(referenceMessage(rejectionFromStatus(e.status,p.code))))}else if(!(e instanceof DOMException&&e.name==="AbortError"))setMessage(e instanceof Error?e.message:"Không thể mở tham chiếu.")};
 const reject=(reason:ReferenceRejection)=>setMessage(referenceMessage(reason));
 // One canonical lookup: the server decodes this exact version with its reviewed placement.
 const fetchReference=async(d:CadFileVersion,signal?:AbortSignal)=>{await loadCsrfToken(client);return parseCadReference(await client.request<unknown>(cadReferenceEndpoint(scope.organizationId,scope.projectId,d),{method:"POST",body:"{}",cache:"no-store",...(signal?{signal}:{})}),scope,d)};
 // A new project scope never inherits another project's references.
 useEffect(()=>{epoch.current++;setDocs([]);setDocId("");setOnMap([]);setGis({});setRasterId("");setBusy(false);setMessage("");const a=new AbortController();
  client.request<{items:CadFileVersion[]}>(base+"/documents",{signal:a.signal,cache:"no-store"}).then(r=>setDocs(r.items.filter(d=>d.format==="dxf"))).catch(fail);return()=>a.abort()},[client,base]);
 useEffect(()=>{setVersions([]);setVer(0);if(!docId)return;const a=new AbortController();
  client.request<{items:CadFileVersion[]}>(base+"/documents/"+encodeURIComponent(docId)+"/versions",{signal:a.signal,cache:"no-store"}).then(r=>{const v=r.items.filter(d=>d.format==="dxf"&&d.id===docId).sort((x,y)=>y.version-x.version);setVersions(v);setVer(v[0]?.version??0)}).catch(fail);return()=>a.abort()},[docId]);
 useEffect(()=>{setFrame(null);setGis({});setMessage("");if(!doc)return;const a=new AbortController(),e=epoch.current;
  fetchReference(doc,a.signal).then(r=>{if(a.signal.aborted||e!==epoch.current)return;if(r.ok){setFrame({doc,layer:r.layer});setMessage(lossText(r.layer))}else reject(r.reason)}).catch(fail);return()=>a.abort()},[doc?.id,doc?.version,doc?.sha256]);
 // Fail closed: a reference that can no longer be proven leaves the map.
 const drop=(d:CadFileVersion)=>setOnMap(old=>old.filter(x=>x.doc.id!==d.id));
 const refresh=async(d:CadFileVersion)=>{
  const e=epoch.current;setBusy(true);setMessage("");
  try{const r=await fetchReference(d);if(e!==epoch.current)return;if(!r.ok){drop(d);reject(r.reason);return}
   setOnMap(old=>old.map(x=>x.doc.id===d.id?{doc:d,layer:r.layer,visible:x.visible}:x));setMessage(lossText(r.layer))}
  catch(x){if(e===epoch.current){drop(d);fail(x)}}finally{if(e===epoch.current)setBusy(false)}
 };
 useEffect(()=>{const m=map.current;if(!ready||!m)return;const items=onMap.map(r=>({key:r.layer.reference.key,collection:r.layer.collection,visible:r.visible}));
  // The renderer refuses sources while the style is still loading; retry once it settles.
  const sync=()=>{try{syncCadReferenceLayers(m,items)}catch{m.once("idle",sync)}};sync();m.on("style.load",sync);
  return()=>{m.off("style.load",sync);m.off("idle",sync)}},[ready,onMap]);
 // Identify reuses the existing CAD↔feature link lookup (cad_bridge links route); links are only read.
 useEffect(()=>{const m=map.current;if(!ready||!m)return;let a:AbortController|null=null;
  const click=(e:ml.MapMouseEvent)=>{const hit=cadReferenceAt(m,[e.point.x,e.point.y]),d=hit&&onMap.find(x=>x.layer.reference.key===hit.reference_key)?.doc;if(!hit||!d)return;
   const text="Handle CAD "+hit.handle+" · lớp "+hit.cad_layer+" · "+hit.cad_entity;setMessage(text);a?.abort();const c=a=new AbortController();
   client.request<{items:CadLink[]}>(base+"/documents/"+encodeURIComponent(d.id)+"/versions/"+d.version+"/links?handle="+encodeURIComponent(hit.handle),{signal:c.signal,cache:"no-store"})
    .then(r=>{if(c.signal.aborted)return;const l=r.items.filter(x=>validLink(x)&&x.document_id===d.id&&x.version===d.version&&x.handle.toUpperCase()===hit.handle.toUpperCase());
     setMessage(text+(l.length?" · liên kết GIS: "+[...new Set(l.map(x=>x.layer_name))].join(", ")+" ("+l.length+")":" · chưa liên kết GIS"))})
    .catch(x=>{if(!c.signal.aborted)fail(x)})};
  m.on("click",click);return()=>{m.off("click",click);a?.abort()}},[ready,onMap]);
 useEffect(()=>()=>{const m=map.current;if(!m)return;const clear=()=>{try{syncCadReferenceLayers(m,[])}catch{m.once("idle",clear)}};clear()},[]);
 // Lost access or a new source revision stops drawing that layer until the user refreshes it.
 useEffect(()=>{const lost=Object.entries(gis).flatMap(([id,g])=>{const s=gisReferenceState(g.ref,layers.find(l=>l.id===id),scope);return s.ok?[]:[[id,s.reason] as const]});if(!lost.length)return;
  setGis(old=>{const next={...old};for(const [id] of lost)delete next[id];return next});reject(lost[0]![1])},[layers,gis]);
 const loadGis=async(l:SpatialLayer)=>{
  const f=frame;if(!f?.layer.reference.placement)return;const r=gisLayerReference(scope,l);if(!r.ok){reject(r.reason);return}
  const e=epoch.current,key=f.layer.reference.key,placement=f.layer.reference.placement;setBusy(true);setMessage("");
  try{const items:{feature_id:string;geometry?:unknown}[]=[];let after:string|null=null;
   for(let page=0;page<MAX_PAGES;page++){const p=await readSpatialFeatures(client,scope.organizationId,scope.projectId,l.id,{content_revision:l.source.content_revision,schema_revision:l.source.schema_revision,include_geometry:true,response_crs:3857,limit:100,...(after?{after_feature_id:after}:{})});
    if(!checkGisPage(p,l,scope)){reject("stale");return}items.push(...p.items);after=p.next_after_feature_id;if(!after)break}
   if(after){setMessage("Lớp có hơn "+MAX_PAGES*100+" đối tượng; chưa hỗ trợ hiển thị trong CAD.");return}
   const t=gisToDrawing(placement,items);if(!t.ok){reject("invalid");return}
   // Shapes belong to the drawing frame they were computed for; a switched drawing drops them.
   if(e!==epoch.current||key!==frameKey.current)return;
   setGis(old=>({...old,[l.id]:{ref:r.reference,frame:key,shapes:t.shapes}}));
   setMessage(t.skipped?"Đã vẽ lớp "+l.name+"; bỏ qua "+t.skipped+" đối tượng không có hình học hỗ trợ.":"Đã vẽ lớp "+l.name+" dưới bản vẽ (chỉ đọc).");
  }catch(x){if(e===epoch.current)fail(x)}finally{setBusy(false)}
 };
 const raster=rasters.find(r=>r.id===rasterId);
 const underlay=(view:DxfView)=>{
  const placement=frame?.layer.reference.placement;if(!placement)return null;
  return <><RasterTiles client={client} scope={scope} raster={raster} placement={placement} view={view} onStatus={setRasterNote}/>
   <g fill="none" stroke="#7bd88f" strokeWidth={Math.max(view.w,view.h)/500}>{Object.entries(gis).filter(([,g])=>g.frame===frameKey.current).flatMap(([id,g])=>g.shapes.map(s=>s.kind==="point"?<circle key={id+s.id} cx={s.x} cy={s.y} r={Math.max(view.w,view.h)/180} fill="#7bd88f"/>:<path key={id+s.id} d={s.d}/>))}</g></>;
 };
 return <section className="ovg-cad-reference" aria-label="Tham chiếu CAD và GIS" aria-busy={busy}>
  <header><strong>Tham chiếu CAD ↔ GIS</strong><small>Chỉ đọc · không ghi ngược nguồn · không xuất/nhập</small></header>
  <label>Bản vẽ DXF <select value={docId} disabled={busy} onChange={e=>setDocId(e.target.value)}><option value="">Chọn bản vẽ</option>{docs.map(d=><option key={d.id} value={d.id}>{d.filename}</option>)}</select></label>
  {versions.length>0&&<label>Phiên bản <select value={ver} disabled={busy} onChange={e=>setVer(Number(e.target.value))}>{versions.map(v=><option key={v.version} value={v.version}>v{v.version} · {v.created_at.slice(0,10)}</option>)}</select></label>}
  <button type="button" disabled={!frame||busy} onClick={()=>{const f=frame;if(f)setOnMap(old=>[...old.filter(x=>x.doc.id!==f.doc.id),{...f,visible:true}])}}>Hiện trên bản đồ GIS</button>
  {onMap.length>0&&<fieldset><legend>Bản vẽ CAD trên bản đồ</legend>{onMap.map(r=><div key={r.layer.reference.key}><label><input type="checkbox" checked={r.visible} onChange={()=>setOnMap(old=>old.map(x=>x.layer.reference.key===r.layer.reference.key?{...x,visible:!x.visible}:x))}/>{r.doc.filename} · v{r.doc.version} · {r.layer.featureCount} đối tượng</label>
   <button type="button" disabled={busy} onClick={()=>void refresh(r.doc)}>Làm mới</button><button type="button" onClick={()=>drop(r.doc)}>Gỡ</button></div>)}</fieldset>}
  {frame&&<>
   <fieldset disabled={busy}><legend>Lớp GIS trong bản vẽ</legend>{layers.filter(l=>gisLayerReference(scope,l).ok).map(l=><label key={l.id}><input type="checkbox" checked={gis[l.id]?.frame===frameKey.current} onChange={()=>{if(gis[l.id])setGis(old=>{const next={...old};delete next[l.id];return next});else void loadGis(l)}}/>{l.name}</label>)}</fieldset>
   <label>Ảnh nền <select value={rasterId} onChange={e=>setRasterId(e.target.value)}><option value="">Không dùng</option>{rasters.map(r=><option key={r.id} value={r.id}>{r.name}</option>)}</select></label>
   {rasterNote&&<p>{rasterNote}</p>}
   <NativeDxfPanel key={frame.layer.reference.key} client={client} path={base+"/documents"} document={frame.doc} scope={scope} writable={false} canEdit={false} snapshot close={()=>setDocId("")} expire={expire} underlay={underlay}/>
  </>}
  <p role="status">{message}</p>
 </section>;
}
