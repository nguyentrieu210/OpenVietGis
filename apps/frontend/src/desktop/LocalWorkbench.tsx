import {useNativeWriteFence} from "../platform/use-native-write-fence";
import type {EditInput,Attributes} from "../platform/desktop";
import {useGeometryEditController} from "@openvietgis/spatial-workspace/use-geometry-edit-controller";
import {DockableWorkbenchToolbar} from "@openvietgis/ui-react/toolbar";
import {attachSpacePanController} from "../../../../packages/spatial-workspace/src/space-pan";
import {visibleModal} from "@openvietgis/ui-react";
import {AttributeEditAction, AttributeEditorDialog} from "../attributes/AttributeEditor";
import {AttributeGrid, AttributePager, AttributeTableToolbar} from "@openvietgis/ui-react/gis";
import {useLocalAttributePage} from "./useLocalAttributePage";
import {LocalAttributeForm} from "./LocalAttributeForm";
import {readLocalDraft,validateLocalAttributes,type LocalAttributeDraft} from "./local-attribute-draft";
import {Modal} from "../studio-ui";
import {uiConfirm} from "../ui-dialog";
import {MapScaleControl} from "../MapScaleControl";
import {ImportLayerSelect, localImportOptions, singleLocalImportLayer} from "../transfer/ImportLayerSelect";
import {attributeColumns,attributeText} from "./layer-presentation";
import {previewGeometry,validateDrawing,snapLocalPoint,hasUnsavedFields,type SnapSettings} from "@openvietgis/spatial-workspace/edit-session";
import {snapLabel} from "@openvietgis/spatial-workspace/snap-math";
import {observeMapSize,isLayoutResize} from "@openvietgis/spatial-workspace/map-resize";
import {Button,Input,Textarea,Select} from "@openvietgis/ui-react";
import {GisIcon,type IconName} from "@openvietgis/ui-react/toolbar/gis-icons";
import {useCallback,useEffect,useMemo,useRef,useState} from "react";
import {createPortal} from "react-dom";
import * as maplibregl from "maplibre-gl";
import type {GeoJSONSource} from "maplibre-gl";
import "maplibre-gl/dist/maplibre-gl.css";
import {desktop,type FeatureRecord,type AssetInfo,type ViewState,type LayerStyle,type AttributeField} from "../platform/desktop";
import {STUDIO_COMMAND_EVENT,studioCommandFor,type StudioDocumentActivity,type StudioDocumentLifecycle,type StudioMapStatus} from "./StudioShell";

import {vertices,moveVertex} from "@openvietgis/spatial-workspace/vertices";
import {exportMapLayout,type LayoutLayer} from "./mapLayout";
import type {SpatialLayer} from "@openvietgis/client-sdk";
import type {StudioRow} from "../studio-contract";
import {LayerLabels,type LayerView} from "../LayerProperties";
import {COLOR_PROPERTY,styleFields,styleViewport} from "./local-symbology";
import LocalAttributeTools from "./LocalAttributeTools";
import {measureLength,measureArea,formatDistance,formatArea} from "../measure";
const lineVertices=(g:unknown)=>{const x=g as {type?:unknown;coordinates?:unknown}|null;return x?.type==="LineString"&&Array.isArray(x.coordinates)?x.coordinates.length:0};
import type {AttributeUpdate} from "./local-attribute-tools";
// shortcut: the style document colors the GeoJSON viewport only; MVT tiles and overlays carry no attributes and stay single-symbol, upgrade when tiles encode style fields.
import {EXCHANGE_CRS,displayInEpsg} from "../crs-display";
type Kind="point"|"line"|"polygon";
const empty=():GeoJSON.FeatureCollection=>({type:"FeatureCollection",features:[]});
type Overlay={id:string;handle:string;name:string;style:LayerStyle};
// All local maps use the same typed native resource router. Only the last
// mounted map may unregister it; photo handlers are isolated per handle.
let localProtocolUsers=0;
function acquireLocalProtocol(){
 if(localProtocolUsers===0)maplibregl.addProtocol("ovg",async(params,abort)=>{
  if(abort.signal.aborted)throw new DOMException("Aborted","AbortError");
  const data=await desktop.resource(params.url,abort.signal);
  if(abort.signal.aborted)throw new DOMException("Aborted","AbortError");
  return {data};
 });
 localProtocolUsers++;
 return ()=>{if(--localProtocolUsers===0)maplibregl.removeProtocol("ovg")};
}

export default function LocalWorkbench({projectId,handle,layerCrs=4326,activeName="Lớp mặc định",overlays=[],layerOrder=[],initialView,onView,layerStyle,photoPreview,attributeHost,toolbarHost,onActivity,onLifecycle,onStatus,onSelect,preview,symbology,jumpTo}:{projectId:string;handle:string;layerCrs?:number;symbology?:{layer:SpatialLayer;view:LayerView};jumpTo?:ViewState;onSelect?:(id:string|undefined)=>void;preview?:GeoJSON.FeatureCollection;activeName?:string;toolbarHost?:HTMLDivElement|null;attributeHost?:HTMLDivElement|null;onActivity?:(state:StudioDocumentActivity)=>void;onLifecycle?:(api:StudioDocumentLifecycle|null)=>void;onStatus?:(status:StudioMapStatus)=>void;photoPreview?:{handle:string;id:string};overlays?:Overlay[];layerOrder?:string[];initialView?:ViewState;onView?:(v:ViewState)=>void;layerStyle?:LayerStyle}){
  const viewAtStart=useRef(initialView);const viewCallback=useRef(onView);viewCallback.current=onView;
  const statusCallback=useRef(onStatus);statusCallback.current=onStatus;const statusRef=useRef<StudioMapStatus>({crs:"EPSG:4326",selection:0,snap:"Tắt"});
  const emitStatus=(partial:Partial<StudioMapStatus>)=>{statusRef.current={...statusRef.current,...partial};statusCallback.current?.({...statusRef.current})};
  const symbologyRef=useRef(symbology);symbologyRef.current=symbology;const [labelRows,setLabelRows]=useState<StudioRow[]>([]);
  const labelMap=useMemo(()=>({get current(){return map.current??null}}),[]);
  const styleRef=useRef(layerStyle);styleRef.current=layerStyle;const orderRef=useRef(layerOrder);orderRef.current=layerOrder;
  const applyLayerOrder=(m:maplibregl.Map)=>{if(!m.getLayer("draft-fill"))return;for(const key of [...orderRef.current].reverse()){const prefix=key==="active"?(tileMode.current?"mvt":"local"):"overlay-"+key;for(const suffix of ["fill","line","point"]){const id=prefix+"-"+suffix;if(m.getLayer(id))m.moveLayer(id,"draft-fill")}}};
  const [direct,setDirect]=useState<Awaited<ReturnType<typeof desktop.directOpen>>>(null),[directTable,setDirectTable]=useState("");
  const directRef=useRef<{id:string;table:string}|null>(null);
  const [report,setReport]=useState("");
  const [layoutOpen,setLayoutOpen]=useState(false),[printTitle,setPrintTitle]=useState(activeName),[portrait,setPortrait]=useState(false);
  const [printGrid,setPrintGrid]=useState(true);
  const displayedGenerations=useRef(new Map<string,string>());
  const loadedBounds=useRef("");
  const directIncomplete=useRef(false);
  const [csvOpen,setCsvOpen]=useState(false),[csvX,setCsvX]=useState("lon"),[csvY,setCsvY]=useState("lat"),[csvCrs,setCsvCrs]=useState("4326"),[csvDelimiter,setCsvDelimiter]=useState<","|";"|"tab">(",");
  const [schemaText,setSchemaText]=useState("[]"),[schemaOpen,setSchemaOpen]=useState(false);
  const canvas=useRef<HTMLDivElement>(null);
  const map=useRef<maplibregl.Map|undefined>(undefined);
  type LocalWrite={kind:"edit";input:EditInput}|{kind:"reshape";id:string;revision:string;geometry:unknown;attributes?:Attributes}|{kind:"attributes";id:string;revision:string;attributes:Attributes};
  const {fence,write}=useNativeWriteFence<LocalWrite>();
  const [ready,setReady]=useState(false),[executing,setBusy]=useState(false),[notice,setNotice]=useState("");
  const busy=executing||write.phase!=="idle";
  const sendLocal=(create:()=>LocalWrite)=>fence.send(projectId+":"+handle,create,p=>{
   if(p.kind==="edit")return desktop.edit(handle,p.input);
   if(p.kind==="attributes")return desktop.updateAttributes(handle,p.id,p.revision,p.attributes);
   return p.attributes===undefined?desktop.reshape(handle,p.id,p.revision,p.geometry):desktop.updateFeature(handle,p.id,p.revision,p.geometry,p.attributes);
  },"no-replay");
  const tablePage=useLocalAttributePage(handle);
  const [selected,setSelected]=useState<FeatureRecord>(),[attributeDraft,setAttributeDraft]=useState<LocalAttributeDraft>({text:"{}"});
  const {controller:vertexEdit,state:vertexState}=useGeometryEditController<"vertex",string>("");
  const geometryText=vertexState.history.present,setGeometryText=vertexEdit.record;
  const vertexMode=vertexState.mode==="vertex",setVertexMode=(value:boolean)=>vertexEdit.setMode(value?"vertex":null);
  const resetGeometryText=(text:string)=>vertexEdit.reset(text,null);
  const [attrEditor,setAttrEditor]=useState<{id:string;revision:string;original:LocalAttributeDraft}>();
  const [attrError,setAttrError]=useState("");
  const newFeatureId=useRef<string|undefined>(undefined);
  const [createFields,setCreateFields]=useState<AttributeField[]|null>();
  const [createError,setCreateError]=useState("");
  const [catalog,setCatalog]=useState<Awaited<ReturnType<typeof desktop.inspectGPKG>>>(null),[table,setTable]=useState("");
  const vertexMarkers=useRef<maplibregl.Marker[]>([]);
  const vertexGeometry=useRef<Exclude<GeoJSON.Geometry,GeoJSON.GeometryCollection>|undefined>(undefined);
  const [tiles,setTiles]=useState(false);const tileMode=useRef(false);
  const [raster,setRaster]=useState<{id:string;attribution:string}>();
  const styleReady=useRef(false);
  const parsedAttributes=useMemo(()=>readLocalDraft(attributeDraft),[attributeDraft]);
  const attrs=parsedAttributes.text;
  const createIssues=useMemo(()=>createFields&&!parsedAttributes.problem
    ?validateLocalAttributes(createFields,JSON.parse(attrs)):new Map<string,string>(),[createFields,parsedAttributes.problem,attrs]);
  const setAttrs=(text:string)=>{if(fence.getSnapshot().phase==="idle")setAttributeDraft({text})};
  const [asset,setAsset]=useState<AssetInfo>(),[assetPreview,setAssetPreview]=useState("");
  const cad=useRef<AssetInfo|undefined>(undefined);
  const [lasEpsg,setLasEpsg]=useState("4326");
  const [copcBounds,setCopcBounds]=useState("0,0,0,1,1,1"),[copcLevel,setCopcLevel]=useState("0"),[pointPage,setPointPage]=useState(0);
  const {controller:drawingEdit,state:drawingState}=useGeometryEditController<Kind,number[]>([]);const kind=drawingState.mode??undefined,count=drawingState.history.present.length/2;
  const [snap,setSnap]=useState<SnapSettings>({enabled:false,mode:"smart",tolerance:10});const snapRef=useRef(snap);snapRef.current=snap;
  const snapFeatures=useRef<GeoJSON.Feature[]>([]);const [snapAvailable,setSnapAvailable]=useState(false);
  const draftGuard=useRef(false),selectedRef=useRef(selected);selectedRef.current=selected;
  draftGuard.current=!!kind||vertexMode||!!parsedAttributes.problem||hasUnsavedFields(selected,attrs,geometryText);
  const allowDiscard=()=>fence.getSnapshot().phase==="idle"&&(!draftGuard.current||window.confirm("Bỏ bản nháp chưa ghi?"));
  const snapPoint=(m:maplibregl.Map,raw:[number,number],exclude?:string):[number,number]=>{if(tileMode.current||!snapRef.current.enabled)return raw;try{const hit=snapLocalPoint(snapFeatures.current,raw,snapRef.current,p=>{const q=m.project(p);return [q.x,q.y]},p=>{const q=m.unproject(p);return [q.lng,q.lat]},exclude);if(hit){emitStatus({snap:snapLabel[hit.kind]});return hit.point}emitStatus({snap:snapFeatures.current.length?"Bật · lớp hiện hành":"Chưa có dữ liệu bắt điểm"})}catch{emitStatus({snap:"Vượt giới hạn bắt điểm"})}return raw};
  const selectCallback=useRef(onSelect);selectCallback.current=onSelect;
  useEffect(()=>{selectCallback.current?.(selected?.id)},[selected?.id]);
  useEffect(()=>{if(ready)(map.current?.getSource("processing") as GeoJSONSource|undefined)?.setData(preview??empty())},[ready,preview]);
  useEffect(()=>{emitStatus({selection:selected?1:0,snap:!snap.enabled?"Tắt":snapAvailable?"Bật · lớp hiện hành":"Chưa có dữ liệu bắt điểm",job:busy?"Đang xử lý":undefined})},[selected,snap.enabled,snapAvailable,busy]);
  const draft=drawingEdit.valueRef,mode=drawingEdit.modeRef,alive=useRef(true);
  const sequence=useRef(0),pending=useRef(false),dirty=useRef(false),working=useRef(false);
  const dataSource=()=>map.current?.getSource("local") as GeoJSONSource|undefined;
  const draftSource=()=>map.current?.getSource("draft") as GeoJSONSource|undefined;
  const refreshMap=useCallback(async()=>{
    dirty.current=true;
    if(pending.current)return;
    pending.current=true;
    try{
      while(dirty.current&&alive.current){
        dirty.current=false;const id=sequence.current;
        const m=map.current;if(!m||!styleReady.current)return;
        const b=m.getBounds();
        const west=Math.max(-180,b.getWest()),east=Math.min(180,b.getEast());
        const south=Math.max(-90,b.getSouth()),north=Math.min(90,b.getNorth());
        if(west>east||south>north||b.getWest() < -180||b.getEast()>180){
          snapFeatures.current=[];setSnapAvailable(false);dataSource()?.setData(empty());setNotice("Khung nhìn vượt phạm vi kinh độ hỗ trợ; hãy thu phóng vào vùng dữ liệu.");continue;
        }
        const d=directRef.current;
        if(d){
          const page=await desktop.directPage(handle,d.id,d.table,[west,south,east,north]);
          if(!alive.current||id!==sequence.current||dirty.current)continue;
          (m.getSource("direct") as GeoJSONSource|undefined)?.setData(page.data);
          directIncomplete.current=!!page.next;
          if(page.next)setNotice("Lớp chỉ đọc vượt giới hạn khung nhìn; hãy phóng to.");
        }
        const currentCad=cad.current;
        if(currentCad){
          const v=await desktop.cadViewport(handle,currentCad.id,[west,south,east,north]);
          if(!alive.current||id!==sequence.current||dirty.current)continue;
          (m.getSource("cad") as GeoJSONSource|undefined)?.setData(v);
        }
        if(tileMode.current){loadedBounds.current=b.toString();setLabelRows([]);continue}
        const s=symbologyRef.current;
        const v=await desktop.viewport(handle,[west,south,east,north],styleFields(s?.view,s?.layer.source.schema.fields.map(f=>f.name)??[]));
        if(!alive.current||id!==sequence.current||dirty.current)continue;
        const shown=s?styleViewport(v.data,s.layer,s.view,styleRef.current?.color??"#1976a3"):undefined;
        snapFeatures.current=v.data.features;setSnapAvailable(v.data.features.length>0);dataSource()?.setData(shown?.data??v.data);setLabelRows(shown?.rows??[]);
        loadedBounds.current=b.toString();
        if(!v.truncated)displayedGenerations.current.set(handle,v.generation);
        setNotice(v.truncated?"Khung nhìn vượt giới hạn 512 đối tượng/1 MiB; hãy phóng to.":"Dữ liệu cục bộ · EPSG:4326");
      }
    }catch(e){if(alive.current){if(String(e).includes("SOURCE_CHANGED"))(map.current?.getSource("direct") as GeoJSONSource|undefined)?.setData(empty());setNotice(String(e))}}
    finally{pending.current=false}
  },[handle]);
  const invalidate=useCallback(()=>{loadedBounds.current="";if(!tileMode.current)displayedGenerations.current.delete(handle);snapFeatures.current=[];setSnapAvailable(false);sequence.current++;void refreshMap()},[refreshMap,handle]);
  const select=useCallback(async(id:string)=>{
    const f=await desktop.feature(handle,id);
    if(alive.current){setAttrEditor(undefined);setVertexMode(false);setSelected(f);setAttrs(JSON.stringify(f.attributes,null,2));resetGeometryText(JSON.stringify(f.geometry,null,2))}
  },[handle]);
  const run=useCallback(async(f:()=>Promise<void>)=>{
    if(working.current||fence.getSnapshot().phase!=="idle")return;
    working.current=true;setBusy(true);
    try{await f()}catch(e){if(alive.current)setNotice(String(e))}
    finally{working.current=false;if(alive.current)setBusy(false)}
  },[]);
  const clearDraft=()=>{if(fence.getSnapshot().phase!=="idle")return;if(mode.current)setAttrs("{}");newFeatureId.current=undefined;setCreateFields(undefined);setCreateError("");drawingEdit.reset([],null);draftSource()?.setData(empty())};
  const begin=(k:Kind)=>{if(!allowDiscard())return;setMeasuring(null);measurePoints.current=[];setSelected(undefined);setAttrs("{}");resetGeometryText("");setVertexMode(false);clearDraft();newFeatureId.current=crypto.randomUUID();drawingEdit.reset([],k)};
  const setVectorTiles=async(on:boolean)=>{
    const m=map.current;if(!m||!styleReady.current)return;
    for(const suffix of ["fill","line","point"])if(m.getLayer("mvt-"+suffix))m.removeLayer("mvt-"+suffix);
    if(m.getSource("mvt"))m.removeSource("mvt");
    displayedGenerations.current.delete(handle);
    tileMode.current=on;snapFeatures.current=[];setSnapAvailable(false);setTiles(on);sequence.current++;
    for(const suffix of ["fill","line","point"])m.setLayoutProperty("local-"+suffix,"visibility",on?"none":"visible");
    if(!on){invalidate();return}
    const rev=await desktop.generation(handle);
    if(!alive.current||!tileMode.current)return;
    m.addSource("mvt",{type:"vector",tiles:[`ovg://v1/workspaces/${handle}/layers/${handle}/revisions/${rev}/tiles/{z}/{x}/{y}.mvt`],minzoom:0,maxzoom:22,promoteId:"stable_id"});
    const layer={"source":"mvt","source-layer":"local"} as const;
    m.addLayer({id:"mvt-fill",...layer,type:"fill",filter:["==",["geometry-type"],"Polygon"],paint:{"fill-color":styleRef.current?.color??"#1976a3","fill-opacity":styleRef.current?.opacity??.25}},"draft-fill");
    m.addLayer({id:"mvt-line",...layer,type:"line",filter:["in",["geometry-type"],["literal",["LineString","Polygon"]]],paint:{"line-color":styleRef.current?.stroke??styleRef.current?.color??"#1976a3","line-width":styleRef.current?.size??2}},"draft-fill");
    m.addLayer({id:"mvt-point",...layer,type:"circle",filter:["==",["geometry-type"],"Point"],paint:{"circle-color":styleRef.current?.color??"#1976a3","circle-radius":styleRef.current?.size??5,"circle-stroke-color":styleRef.current?.stroke??"#ffffff","circle-stroke-width":1}},"draft-fill");
    displayedGenerations.current.set(handle,rev);
    applyLayerOrder(m);setNotice("MVT · Tile theo revision "+rev);
  };
  const [measuring,setMeasuring]=useState<"distance"|"area"|null>(null);const measureRef=useRef(measuring);measureRef.current=measuring;const measurePoints=useRef<[number,number][]>([]);const crsRef=useRef(layerCrs);crsRef.current=layerCrs;
  const toggleMeasure=(next:"distance"|"area")=>{const on=measureRef.current===next?null:next;measurePoints.current=[];draftSource()?.setData(empty());setMeasuring(on);setNotice(on?"Nhấp bản đồ để đo; nhấp lại nút đo để kết thúc.":"")};
  const [splitIndex,setSplitIndex]=useState("1"),[mergePin,setMergePin]=useState<{id:string;revision:string}>();
  useEffect(()=>setSplitIndex("1"),[selected?.id,selected?.revision]);
  const splitSelected=()=>run(async()=>{if(!selected||!allowDiscard())return;await desktop.splitFeature(handle,selected.id,selected.revision,Number(splitIndex));await afterMutation();setNotice("Đã tách đường; có thể hoàn tác.")});
  const mergeSelected=()=>run(async()=>{if(!selected||!mergePin||!allowDiscard()||!(await uiConfirm("Gộp hai đường tại đầu mút chung? Đường đã ghim giữ ID, đường đang chọn bị xóa; có thể hoàn tác.")))return;await desktop.mergeFeatures(handle,mergePin.id,mergePin.revision,selected.id,selected.revision);setMergePin(undefined);await afterMutation();setNotice("Đã gộp đường; có thể hoàn tác.")});
  const writeAttributes=async(updates:AttributeUpdate[])=>{let ok=false;await run(async()=>{const n=await desktop.updateAttributesBatch(handle,updates);await afterMutation();setNotice(`Đã ghi thuộc tính ${n} đối tượng; mỗi nhóm tối đa 32 đối tượng là một bước Hoàn tác.`);ok=true});return ok};
  const afterMutation=async()=>{setAttrEditor(undefined);snapFeatures.current=[];setSnapAvailable(false);clearDraft();setVertexMode(false);setSelected(undefined);setAttrs("{}");resetGeometryText("");tablePage.refresh();if(tileMode.current)await setVectorTiles(true);else invalidate()};
  useEffect(()=>{
    alive.current=true;styleReady.current=false;
    if(!canvas.current)return;
    const releaseProtocol=acquireLocalProtocol();
    let m:maplibregl.Map|undefined;
    try{
      m=new maplibregl.Map({container:canvas.current,trackResize:false,style:{version:8,sources:{},layers:[{id:"background",type:"background",paint:{"background-color":"#e8edf0"}}]},center:[viewAtStart.current?.lon??106.7,viewAtStart.current?.lat??11],zoom:viewAtStart.current?.zoom??5,bearing:viewAtStart.current?.bearing??0,pitch:viewAtStart.current?.pitch??0,renderWorldCopies:false,attributionControl:false});
      map.current=m;m.addControl(new maplibregl.NavigationControl(),"top-right");
      m.on("load",()=>{
        if(!m)return;
        m.addSource("local",{type:"geojson",data:empty()});m.addSource("processing",{type:"geojson",data:empty()});m.addSource("draft",{type:"geojson",data:empty()});m.addSource("cad",{type:"geojson",data:empty()});m.addSource("direct",{type:"geojson",data:empty()});
        for(const src of ["local","cad","direct","processing","draft"]){
          const color=src==="local"?(styleRef.current?.color??"#1976a3"):src==="cad"?"#7048ab":src==="direct"?"#247d55":src==="processing"?"#c2185b":"#d77718";
          m.addLayer({id:src+"-fill",source:src,type:"fill",filter:["==",["geometry-type"],"Polygon"],paint:{"fill-color":color,"fill-opacity":src==="local"?(styleRef.current?.opacity??.25):.25}});
          m.addLayer({id:src+"-line",source:src,type:"line",filter:["in",["geometry-type"],["literal",["LineString","Polygon"]]],paint:{"line-color":src==="local"?(styleRef.current?.stroke??color):color,"line-width":src==="local"?(styleRef.current?.size??2):2}});
          m.addLayer({id:src+"-point",source:src,type:"circle",filter:["==",["geometry-type"],"Point"],paint:{"circle-color":color,"circle-radius":src==="local"?(styleRef.current?.size??5):5,"circle-stroke-color":src==="local"?(styleRef.current?.stroke??"#ffffff"):"#ffffff","circle-stroke-width":1}});
        }
        styleReady.current=true;setReady(true);invalidate();
      });
      m.on("moveend",e=>{if(isLayoutResize(e))return;invalidate();if(m){const p=m.getCenter(),zoom=m.getZoom(),lon=((p.lng+180)%360+360)%360-180;viewCallback.current?.({lon,lat:p.lat,zoom,bearing:m.getBearing(),pitch:m.getPitch()});const scale=156543.03392*Math.cos(p.lat*Math.PI/180)/2**zoom*3779.527559;emitStatus({lon,lat:p.lat,zoom,scale})}});
      let statusStamp=0;const statusMap=m;if(statusMap)statusMap.on("mousemove",e=>{const now=performance.now();if(now-statusStamp<80)return;statusStamp=now;const zoom=statusMap.getZoom(),lat=e.lngLat.lat,scale=156543.03392*Math.cos(lat*Math.PI/180)/2**zoom*3779.527559;emitStatus({lon:((e.lngLat.lng+180)%360+360)%360-180,lat,zoom,scale})});
      m.on("click",e=>{
        if(!m||!styleReady.current||working.current||fence.getSnapshot().phase!=="idle"||document.body.dataset.ovgSpacePan)return;
        if(measureRef.current){
          const pts=[...measurePoints.current,[e.lngLat.lng,e.lngLat.lat] as [number,number]].slice(-1000),area=measureRef.current==="area";measurePoints.current=pts;
          const shape:GeoJSON.Geometry|null=area&&pts.length>=3?{type:"Polygon",coordinates:[[...pts,pts[0]!]]}:pts.length>=2?{type:"LineString",coordinates:pts}:null;
          draftSource()?.setData({type:"FeatureCollection",features:[...pts.map(p=>({type:"Feature" as const,properties:{},geometry:{type:"Point" as const,coordinates:p}})),...(shape?[{type:"Feature" as const,properties:{},geometry:shape}]:[])]});
          // SPEC 101: on a layer stored in another CRS, also show the clicked point in that CRS.
          const crs=crsRef.current,at=crs!==4326?displayInEpsg(e.lngLat.lng,e.lngLat.lat,crs):undefined,deg=crs===4756;
          const where=at?" · điểm vừa chọn EPSG:"+crs+": "+at.map(n=>n.toFixed(deg?8:2)).join(", ")+(deg?"°":" m"):"";
          setNotice((area?"Diện tích: "+formatArea(measureArea(pts)):"Khoảng cách: "+formatDistance(measureLength(pts)))+where);
          return;
        }
        const k=mode.current;
        if(k){
          if(draft.current.length>=8190||(k==="point"&&draft.current.length))return;
          const point=snapPoint(m,[e.lngLat.lng,e.lngLat.lat]);const next=[...draft.current,...point];const geometry=previewGeometry(k,next);if(!geometry){setNotice("Tọa độ ngoài phạm vi bản đồ");return}if(!drawingEdit.record(next))return;
          draftSource()?.setData({type:"FeatureCollection",features:[{type:"Feature",geometry,properties:{}}]});
          return;
        }
        const layers=(tileMode.current?["mvt-point","mvt-line","mvt-fill"]:["local-point","local-line","local-fill"]).filter(l=>!!m?.getLayer(l));
        if(!layers.length)return;
        const hits=m.queryRenderedFeatures(e.point,{layers});
        if(typeof hits[0]?.id==="string"&&hits[0]!.id!==selectedRef.current?.id&&allowDiscard())void run(()=>select(hits[0]!.id as string));
      });
      m.on("error",e=>{if(alive.current)setNotice(String(e.error))});
    }catch(e){setNotice(String(e))}
    const stopResize=canvas.current&&m?observeMapSize(canvas.current,m,()=>{if(map.current===m)invalidate()}):undefined;
    let beforePan="";
    const visible=()=>!!m?.getCanvas().checkVisibility()&&!m?.getContainer().closest("[inert],[hidden]");
    const stopPan=m&&attachSpacePanController({map:()=>m,enabled:visible,modalOpen:()=>!!visibleModal(),
      target:(surface,t)=>surface.getCanvas().contains(t)&&!t.closest(".maplibregl-ctrl"),
      canStart:(surface,target,pointer)=>{const c=surface.getCanvas();if(!visible()||target!==c&&!(target===document.body&&pointer&&c.contains(document.elementFromPoint(pointer.x,pointer.y))))return false;beforePan=c.style.cursor;return true;},
      preserveView:()=>{},cursor:()=>beforePan});
    return()=>{stopPan?.();stopResize?.();alive.current=false;sequence.current++;dirty.current=false;styleReady.current=false;map.current=undefined;m?.remove();releaseProtocol()};
  },[handle,invalidate,run,select]);
  useEffect(()=>{
    const m=map.current;
    if(!m||!ready||!selected||!vertexMode)return;
    try{
      const g=JSON.parse(geometryText) as Exclude<GeoJSON.Geometry,GeoJSON.GeometryCollection>;
      vertexGeometry.current=g;
      const draw=()=>{if(vertexGeometry.current) (m.getSource("draft") as GeoJSONSource|undefined)?.setData({type:"FeatureCollection",features:[{type:"Feature",geometry:vertexGeometry.current,properties:{}}]})};
      for(const v of vertices(g)){
        const element=document.createElement("button");element.type="button";element.className="ovg-vertex";element.title="Kéo đỉnh";element.setAttribute("aria-label","Kéo đỉnh "+v.path.join("."));
        element.addEventListener("click",e=>e.stopPropagation());
        const marker=new maplibregl.Marker({element,draggable:true}).setLngLat(v.xy).addTo(m);
        marker.on("drag",()=>{if(working.current||fence.getSnapshot().phase!=="idle"||vertexEdit.getSnapshot().locked)return;try{const p=marker.getLngLat();if(vertexGeometry.current){vertexGeometry.current=moveVertex(vertexGeometry.current,v,[p.lng,p.lat]);draw()}}catch(e){setNotice(String(e))}});
        marker.on("dragend",()=>{if(working.current||fence.getSnapshot().phase!=="idle"||vertexEdit.getSnapshot().locked)return;if(vertexGeometry.current){try{const p=marker.getLngLat();const q=snapPoint(m,[p.lng,p.lat],selected.id);vertexGeometry.current=moveVertex(vertexGeometry.current,v,q);marker.setLngLat(q);setGeometryText(JSON.stringify(vertexGeometry.current,null,2))}catch(e){setNotice(String(e))}}});
        vertexMarkers.current.push(marker);
      }
      draw();
    }catch(e){setNotice(String(e));setVertexMode(false)}
    return()=>{for(const marker of vertexMarkers.current)marker.remove();vertexMarkers.current=[];vertexGeometry.current=undefined;if(map.current===m)(m.getSource("draft") as GeoJSONSource|undefined)?.setData(empty())};
    // Geometry text updates on drag end, rebuilding marker coordinates.
  },[vertexMode,selected,geometryText,ready]);
  useEffect(()=>{
    const m=map.current;
    if(!ready||!m||!styleReady.current)return;
    let disposed=false;
    const installed:string[]=[];
    void (async()=>{
      for(const o of overlays){
        const generation=await desktop.generation(o.handle);
        if(disposed||!alive.current)return;
        const id="overlay-"+o.handle;
        const url=`ovg://v1/workspaces/${o.handle}/layers/${o.handle}/revisions/${generation}/tiles/{z}/{x}/{y}.mvt`;
        m.addSource(id,{type:"vector",tiles:[url],minzoom:0,maxzoom:22,promoteId:"stable_id"});
        installed.push(id);
        const color=o.style.color;
        const l={source:id,"source-layer":"local"} as const;
        m.addLayer({id:id+"-fill",...l,type:"fill",filter:["==",["geometry-type"],"Polygon"],paint:{"fill-color":color,"fill-opacity":o.style.opacity}},"local-fill");
        m.addLayer({id:id+"-line",...l,type:"line",filter:["in",["geometry-type"],["literal",["LineString","Polygon"]]],paint:{"line-color":o.style.stroke??color,"line-width":o.style.size??1.5}},"local-fill");
        m.addLayer({id:id+"-point",...l,type:"circle",filter:["==",["geometry-type"],"Point"],paint:{"circle-color":color,"circle-radius":o.style.size??4,"circle-stroke-color":o.style.stroke??"#ffffff","circle-stroke-width":1}},"local-fill");
        displayedGenerations.current.set(o.handle,generation);
      }
      if(!disposed)applyLayerOrder(m);
    })().catch(e=>{if(!disposed&&alive.current)setNotice(String(e))});
    return()=>{
      disposed=true;
      for(const o of overlays)displayedGenerations.current.delete(o.handle);
      if(map.current!==m)return;
      for(const id of installed){
        for(const suffix of ["fill","line","point"])if(m.getLayer(id+"-"+suffix))m.removeLayer(id+"-"+suffix);
        if(m.getSource(id))m.removeSource(id);
      }
    };
  },[ready,JSON.stringify(overlays)]);
  const view=symbology?.view;
  useEffect(()=>{
    const m=map.current;if(!m||!ready||!layerStyle)return;
    const opacity=layerStyle.opacity*(view?.opacity??1);
    for(const prefix of ["local","mvt"]){
      if(m.getLayer(prefix+"-fill")){m.setPaintProperty(prefix+"-fill","fill-color",["coalesce",["get",COLOR_PROPERTY],layerStyle.color]);m.setPaintProperty(prefix+"-fill","fill-opacity",opacity)}
      if(m.getLayer(prefix+"-line")){m.setPaintProperty(prefix+"-line","line-color",["coalesce",["get",COLOR_PROPERTY],layerStyle.stroke??layerStyle.color]);m.setPaintProperty(prefix+"-line","line-width",layerStyle.size??2)}
      if(m.getLayer(prefix+"-point")){m.setPaintProperty(prefix+"-point","circle-color",["coalesce",["get",COLOR_PROPERTY],layerStyle.color]);m.setPaintProperty(prefix+"-point","circle-radius",layerStyle.size??5);m.setPaintProperty(prefix+"-point","circle-stroke-color",layerStyle.stroke??"#ffffff")}
      for(const suffix of ["fill","line","point"])if(m.getLayer(prefix+"-"+suffix))m.setLayerZoomRange(prefix+"-"+suffix,view?.minZoom??0,view?.maxZoom??24);
    }
  },[ready,tiles,layerStyle?.color,layerStyle?.opacity,layerStyle?.stroke,layerStyle?.size,view?.opacity,view?.minZoom,view?.maxZoom]);
  // A new style document may need other attribute fields: reload the viewport.
  const symbologyKey=symbology?JSON.stringify([symbology.view,symbology.layer.source.schema.fields]):"";
  useEffect(()=>{if(styleReady.current)invalidate()},[symbologyKey]);
  // Bookmark jumps; the value present at mount is already the initial view.
  const jumped=useRef(jumpTo);
  useEffect(()=>{const m=map.current;if(!ready||!m||!jumpTo||jumped.current===jumpTo)return;jumped.current=jumpTo;m.jumpTo({center:[jumpTo.lon,jumpTo.lat],zoom:jumpTo.zoom,bearing:jumpTo.bearing,pitch:jumpTo.pitch})},[ready,jumpTo]);
  const labelViews=useMemo<Record<string,LayerView>>(()=>symbology?{[symbology.layer.id]:symbology.view}:{},[symbologyKey]);
  useEffect(()=>{if(ready&&map.current)applyLayerOrder(map.current)},[ready,layerOrder.join("|"),tiles]);
  useEffect(()=>{
    const m=map.current;if(!ready||!m||!styleReady.current||!photoPreview)return;
    const selected=photoPreview;const abort=new AbortController();const id="photo-overview";
    const protocol="ovgphoto-"+handle.replace(/[^a-z0-9-]/gi,"").toLowerCase();let registered=false;
    let timer:ReturnType<typeof setTimeout>|undefined;
    let warm:AbortController|undefined;
    let warmHandler:(()=>void)|undefined;
    let warmStart:(()=>void)|undefined;
    const stopWarm=()=>{if(timer!==undefined){clearTimeout(timer);timer=undefined}warm?.abort();warm=undefined};
    const remove=()=>{
      if(map.current===m){if(m.getLayer(id))m.removeLayer(id);if(m.getSource(id))m.removeSource(id)}
      stopWarm();if(warmHandler)m.off("moveend",warmHandler);if(warmStart)m.off("movestart",warmStart);
      if(registered){maplibregl.removeProtocol(protocol);registered=false;}
    };
    void (async()=>{
      // Reuse verified overview metadata for initial extent; native detail comes from XYZ.
      const o=await desktop.photoOverview(selected.handle,selected.id,abort.signal);
      if(abort.signal.aborted||map.current!==m)return;
      const bounds=new maplibregl.LngLatBounds();for(const corner of o.corners)bounds.extend(corner);
      const extent:[number,number,number,number]=[bounds.getWest(),bounds.getSouth(),bounds.getEast(),bounds.getNorth()];
      if(extent[2]-extent[0]>180)throw Error("ANTIMERIDIAN_UNSUPPORTED");
      maplibregl.addProtocol(protocol,async(params,request)=>{
        const prefix=protocol+"://"+selected.id+"/";
        if(!params.url.startsWith(prefix))throw Error("INVALID_TILE");
        const match=/^(\d{1,2})\/(\d{1,8})\/(\d{1,8})\.png$/.exec(params.url.slice(prefix.length));
        if(!match)throw Error("INVALID_TILE");
        const signal=AbortSignal.any([abort.signal,request.signal]);
        const b=await desktop.photoXYZ(selected.handle,selected.id,Number(match[1]),Number(match[2]),Number(match[3]),signal);
        if(signal.aborted)throw new DOMException("Aborted","AbortError");
        const c=document.createElement("canvas");c.width=256;c.height=256;
        const ctx=c.getContext("2d");if(!ctx)throw Error("CANVAS_UNAVAILABLE");
        const image=ctx.createImageData(256,256);image.data.set(b);ctx.putImageData(image,0,0);
        const blob=await new Promise<Blob>((resolve,reject)=>c.toBlob(v=>v?resolve(v):reject(Error("TILE_ENCODE_FAILED")),"image/png"));
        const data=await blob.arrayBuffer();if(signal.aborted)throw new DOMException("Aborted","AbortError");
        return {data};
      });
      registered=true;
      m.addSource(id,{type:"raster",tiles:[protocol+"://"+selected.id+"/{z}/{x}/{y}.png"],bounds:extent,tileSize:256,minzoom:0,maxzoom:24});
      m.addLayer({id,type:"raster",source:id,paint:{"raster-opacity":0.9,"raster-fade-duration":0,"raster-resampling":"nearest"}},"local-fill");
      m.fitBounds(bounds,{padding:48,maxZoom:20,duration:0});
      // Idle-only best-effort warm-up; never request an unbounded viewport ring.
      // MapLibre raster tiles use 256px; its 512px nominal world adds one zoom.
      const xy=(lon:number,lat:number,z:number):[number,number]=>{
        const n=2**z;const y=(1-Math.asinh(Math.tan(Math.max(-85,Math.min(85,lat))*Math.PI/180))/Math.PI)/2*n;
        return [Math.max(0,Math.min(n-1,Math.floor((lon+180)/360*n))),Math.max(0,Math.min(n-1,Math.floor(y)))];
      };
      let lastCenter=m.getCenter();
      warmStart=stopWarm;
      warmHandler=()=>{
        stopWarm();
        const center=m.getCenter(),dx=center.lng-lastCenter.lng,dy=center.lat-lastCenter.lat;lastCenter=center;
        timer=setTimeout(()=>{
          if(abort.signal.aborted||map.current!==m||m.isMoving())return;
          const z=Math.min(24,Math.max(0,Math.floor(m.getZoom()+1)));
          const b=m.getBounds();
          if(b.getEast()-b.getWest()>180||b.getWest()< -180||b.getEast()>180)return;
          const [left,top]=xy(b.getWest(),b.getNorth(),z),[right,bottom]=xy(b.getEast(),b.getSouth(),z);
          const [ex0,ey0]=xy(extent[0],extent[3],z),[ex1,ey1]=xy(extent[2],extent[1],z);
          const [cx,cy]=xy(center.lng,center.lat,z);
          const horiz:[number,number]=[dx<0?left-1:right+1,cy];
          const vert:[number,number]=[cx,dy>0?top-1:bottom+1];
          const candidates=(Math.abs(dx)>=Math.abs(dy)?[horiz,vert]:[vert,horiz]).filter(([x,y])=>x>=ex0&&x<=ex1&&y>=ey0&&y<=ey1);
          const controller=new AbortController();warm=controller;
          const signal=AbortSignal.any([abort.signal,controller.signal]);
          void(async()=>{for(const [x,y]of candidates.slice(0,2)){
            if(signal.aborted||m.isMoving())break;
            try{await desktop.photoXYZ(selected.handle,selected.id,z,x,y,signal)}catch{break}
          }})().finally(()=>{if(warm===controller)warm=undefined});
        },700);
      };
      m.on("movestart",warmStart);m.on("moveend",warmHandler);
      warmHandler();
      setNotice("Orthomosaic · XYZ, cache RAM/đĩa và tải trước khi rảnh");
    })().catch(e=>{if(!abort.signal.aborted){remove();setNotice(String(e))}});
    return()=>{abort.abort();remove()};
  },[ready,photoPreview?.handle,photoPreview?.id]);
  const saveSchema=()=>run(async()=>{
    const f:unknown=JSON.parse(schemaText);
    if(!Array.isArray(f)||f.length>128)throw Error("Schema phải là danh sách tối đa 128 trường");
    if(!(await uiConfirm("Áp dụng schema mới? Tất cả dữ liệu hiện có phải hợp lệ; lịch sử Undo/Redo của lớp sẽ được đặt lại.")))return;
    await desktop.setSchema(handle,f as AttributeField[],true);setSchemaOpen(false);await afterMutation();
  });
  const openDirect=()=>run(async()=>{
    const d=await desktop.directOpen(handle);if(!d)return;
    setDirect(d);const table=d.layers.find(l=>l.epsg===4326&&l.z===0&&l.m===0)?.table??"";
    setDirectTable(table);directRef.current=table?{id:d.id,table}:null;
    (map.current?.getSource("direct") as GeoJSONSource|undefined)?.setData(empty());invalidate();
  });
  const closeDirect=()=>run(async()=>{
    if(!direct)return;await desktop.directClose(handle,direct.id);directRef.current=null;setDirect(null);setDirectTable("");
    (map.current?.getSource("direct") as GeoJSONSource|undefined)?.setData(empty());invalidate();
  });
  const openAsset=(kind:"cad"|"las"|"laz"|"copc"|"glb")=>run(async()=>{
    if(asset)throw Error("Đóng tài nguyên hiện tại trước khi mở tài nguyên khác");
    const epsg=kind==="cad"?4326:kind==="glb"?null:Number(lasEpsg);
    if(kind==="cad"&&!(await uiConfirm("Xác nhận DXF POINT/LINE sử dụng tọa độ XY WGS84, không phải hệ mét CAD?")))return;
    if(kind!=="cad"&&kind!=="glb"&&(!Number.isSafeInteger(epsg)||Number(epsg)<=0||Number(epsg)>4294967295))throw Error("EPSG không hợp lệ");
    const a=await desktop.openAsset(handle,kind,epsg);if(!a)return;
    setAsset(a);setPointPage(0);
    const prefix=`ovg://v1/workspaces/${handle}`;
    if(a.kind==="cad"){cad.current=a;invalidate();setAssetPreview(a.count+" đối tượng DXF")}
    else if(a.kind==="las"||a.kind==="laz"||a.kind==="copc"){
      const b=await desktop.resource(`${prefix}/pointcloud/${a.id}/revisions/0/nodes/0`);
      if(b.byteLength%24!==0)throw Error("INVALID_LAS_CHUNK");
      const d=new DataView(b);const first=b.byteLength>=24?[d.getFloat64(0,true),d.getFloat64(8,true),d.getFloat64(16,true)]:[];
      setAssetPreview(`${a.count} điểm, EPSG:${a.epsg}; khối 0: ${b.byteLength/24} điểm; XYZ đầu: ${first.join(", ")}`);
    }else{
      const b=await desktop.resource(`${prefix}/assets/${a.id}/revisions/0/content`);
      setAssetPreview(`GLB tự chứa: ${b.byteLength} byte; renderer 3D ở Wave 3`);
    }
  });
  const readPointPage=(n:number)=>run(async()=>{
    if(!asset||asset.kind==="cad"||asset.kind==="glb"||n<0||n*2048>=asset.count)return;
    const b=await desktop.resource(`ovg://v1/workspaces/${handle}/pointcloud/${asset.id}/revisions/0/nodes/${n}`);
    if(b.byteLength%24)throw Error("INVALID_POINT_CHUNK");
    setPointPage(n);setAssetPreview(`Khối ${n}: ${b.byteLength/24} / ${asset.count} điểm; EPSG:${asset.epsg}`);
  });
  const queryCopc=()=>run(async()=>{
    if(asset?.kind!=="copc")return;
    const b=copcBounds.split(",").map(Number),level=Number(copcLevel);
    if(b.length!==6||b.some(n=>!Number.isFinite(n))||!Number.isInteger(level))throw Error("INVALID_QUERY");
    const data=await desktop.copcQuery(handle,asset.id,b as [number,number,number,number,number,number],level);
    setAssetPreview(`COPC LOD ${level}: ${data.byteLength/24} điểm trong bbox`);
  });
  const closeAsset=()=>run(async()=>{
    if(!asset)return;
    await desktop.closeAsset(handle,asset.id);cad.current=undefined;sequence.current++;
    (map.current?.getSource("cad") as GeoJSONSource|undefined)?.setData(empty());setAsset(undefined);setAssetPreview("");
  });
  const openRaster=()=>run(async()=>{
    const m=map.current;if(!m||!styleReady.current)return;
    const a=await desktop.openRaster(handle);if(!a)return;
    if(m.getLayer("offline-raster"))m.removeLayer("offline-raster");
    if(m.getSource("offline-raster"))m.removeSource("offline-raster");
    m.addSource("offline-raster",{type:"raster",tiles:[`ovg://v1/workspaces/${handle}/rasters/${a.id}/revisions/0/tiles/{z}/{x}/{y}.png`],tileSize:256,minzoom:0,maxzoom:22});
    m.addLayer({id:"offline-raster",type:"raster",source:"offline-raster"},"local-fill");setRaster(a);
  });
  const closeRaster=()=>run(async()=>{
    const m=map.current;
    if(m?.getLayer("offline-raster"))m.removeLayer("offline-raster");
    if(m?.getSource("offline-raster"))m.removeSource("offline-raster");
    await desktop.closeRaster(handle);setRaster(undefined);
  });
  const reviewDrawing=()=>run(async()=>{
    if(!mode.current)return;
    validateDrawing(mode.current,draft.current);
    const fields=await desktop.attributeSchema(handle);
    if(alive.current){setCreateError("");setCreateFields(fields)}
  });
  const saveDrawing=async(fields:AttributeField[]|null)=>{
    const k=mode.current,id=newFeatureId.current;
    if(!k||!id)throw Error("Chưa có đối tượng đang vẽ.");
    validateDrawing(k,draft.current);
    if(parsedAttributes.problem)throw Error(parsedAttributes.problem);
    const attributes=JSON.parse(attrs);
    const issue=validateLocalAttributes(fields,attributes).entries().next().value;
    if(issue)throw Error(issue.join(" · "));
    drawingEdit.setLocked(true);
    try{await sendLocal(()=>({kind:"edit",input:{command:crypto.randomUUID(),id,revision:"0",kind:k,xy:[...draft.current],attributes}}))}finally{drawingEdit.setLocked(fence.getSnapshot().phase!=="idle")}
    await afterMutation();
  };
  const saveSelected=async()=>{
    if(!selected)return;
    if(parsedAttributes.problem)throw Error(parsedAttributes.problem);
    const attrsChanged=attrs!==JSON.stringify(selected.attributes,null,2);
    const geometryChanged=geometryText!==JSON.stringify(selected.geometry,null,2);
    if(!attrsChanged&&!geometryChanged)return;
    let attributes:Record<string,unknown>|undefined;
    if(attrsChanged){
      const value:unknown=JSON.parse(attrs);
      if(typeof value!=="object"||value===null||Array.isArray(value))throw Error("Thuộc tính phải là JSON object");
      attributes=value as Record<string,unknown>;
    }
    if(geometryChanged){
      const geometry:unknown=JSON.parse(geometryText);
      if(!geometry||typeof geometry!=="object")throw Error("Hình học không hợp lệ");
      vertexEdit.setLocked(true);
      try{await sendLocal(()=>({kind:"reshape",id:selected.id,revision:selected.revision,geometry,attributes}))}
      finally{vertexEdit.setLocked(fence.getSnapshot().phase!=="idle")}
    }else if(attributes){
      const values=attributes;
      await sendLocal(()=>({kind:"attributes",id:selected.id,revision:selected.revision,attributes:values}));
    }
    await afterMutation();
  };
  const remove=()=>run(async()=>{
    if(!selected||!allowDiscard()||!(await uiConfirm("Xóa đối tượng đã chọn? Có thể hoàn tác.")))return;
    await sendLocal(()=>({kind:"edit",input:{command:crypto.randomUUID(),id:selected.id,revision:selected.revision,kind:null,xy:[],attributes:{}}}));
    await afterMutation();
  });
  const [toolsExpanded,setToolsExpanded]=useState(false);
  const dirtyFields=!!parsedAttributes.problem||hasUnsavedFields(selected,attrs,geometryText);
  const draftDirty=!!kind||vertexMode||dirtyFields;
  const saveLifecycle=useCallback(async()=>{
    if(working.current||fence.getSnapshot().phase!=="idle")return false;
    working.current=true;setBusy(true);
    try{
      if(mode.current){
        validateDrawing(mode.current,draft.current);
        const fields=createFields===undefined?await desktop.attributeSchema(handle):createFields;
        try{await saveDrawing(fields)}catch(error){
          if(alive.current&&mode.current){setCreateFields(fields);setCreateError(String(error))}
          throw error;
        }
        return true;
      }
      if(selected&&dirtyFields){await saveSelected();return true}
      if(vertexMode){setVertexMode(false);return true}
      return true;
    }catch(e){if(alive.current)setNotice(String(e));return false}
    finally{working.current=false;if(alive.current)setBusy(false)}
  },[handle,selected,dirtyFields,attrs,parsedAttributes.problem,geometryText,vertexMode,createFields]);
  const discardLifecycle=useCallback(async()=>{if(fence.getSnapshot().phase!=="idle")return false;clearDraft();setVertexMode(false);if(selected){setAttrs(JSON.stringify(selected.attributes,null,2));resetGeometryText(JSON.stringify(selected.geometry,null,2))}return true},[selected]);
  useEffect(()=>{onActivity?.({busy,dirty:draftDirty});return()=>onActivity?.({busy:false,dirty:false})},[busy,draftDirty,onActivity]);
  useEffect(()=>{onLifecycle?.({save:saveLifecycle,discard:discardLifecycle});return()=>onLifecycle?.(null)},[onLifecycle,saveLifecycle,discardLifecycle]);
  const runHistory=(redo:boolean)=>{
    if(working.current||fence.getSnapshot().phase!=="idle")return;
    if(drawingEdit.getSnapshot().mode){
      const changed=redo?drawingEdit.redo():drawingEdit.undo();
      if(changed){const k=drawingEdit.getSnapshot().mode!,geometry=previewGeometry(k,draft.current);draftSource()?.setData(geometry?{type:"FeatureCollection",features:[{type:"Feature",geometry,properties:{}}]}:empty());setNotice(redo?"Đã làm lại đỉnh":"Đã hoàn tác đỉnh")}
      else setNotice(redo?"Không có đỉnh để làm lại":"Không có đỉnh để hoàn tác");
      return;
    }
    if(vertexEdit.getSnapshot().mode==="vertex"){
      const changed=redo?vertexEdit.redo():vertexEdit.undo();
      setNotice(changed?(redo?"Đã làm lại chỉnh đỉnh":"Đã hoàn tác chỉnh đỉnh"):(redo?"Không có thay đổi để làm lại":"Không có thay đổi để hoàn tác"));return;
    }
    if(allowDiscard())void run(async()=>{await desktop.history(handle,redo);await afterMutation()});
  };
  useEffect(()=>{const onCommand=(event:Event)=>{const id=studioCommandFor(event,projectId);if(id==="workspace.layout")setLayoutOpen(true);else if(id==="edit.undo")runHistory(false);else if(id==="edit.redo")runHistory(true);else if(id==="layer.import_geojson"&&allowDiscard())void run(async()=>{const n=await desktop.importGeoJSON(handle);if(n!==null)await afterMutation()});else if(id==="layer.export_geojson")void run(async()=>{await desktop.exportFile(handle,"geojson")})};window.addEventListener(STUDIO_COMMAND_EVENT,onCommand);return()=>window.removeEventListener(STUDIO_COMMAND_EVENT,onCommand)},[projectId,handle,run,afterMutation]);
  const editingAttributes=!!attrEditor&&selected?.id===attrEditor.id&&selected.revision===attrEditor.revision;
  const formIssues=editingAttributes&&parsedAttributes.base&&selected?.fields?validateLocalAttributes(selected.fields,JSON.parse(parsedAttributes.text)):undefined;
  const canEditAttributes=selected&&!busy&&!kind&&!vertexMode&&geometryText===JSON.stringify(selected.geometry,null,2)&&tablePage.rows.some(r=>r.id===selected.id);
  const columns=attributeColumns(tablePage.rows);
  const attributes=<section className="ovg-local-table studio-attributes" aria-label="Bảng thuộc tính">
      <AttributeTableToolbar showTitle={false} scope={<span>{activeName}</span>}
        filter={{value:tablePage.query,onChange:tablePage.changeQuery}}
        summary={tablePage.loading?"Đang tải trang thuộc tính…":tablePage.error?"":tablePage.rows.length+" đối tượng trên trang"}>
        <AttributeEditAction disabledReason={selected&&!busy&&(kind||vertexMode||geometryText!==JSON.stringify(selected.geometry,null,2))?"Hoàn tất bản nháp hình học trước khi mở biểu mẫu thuộc tính.":undefined} open={canEditAttributes?()=>{setAttrError("");setAttrEditor({id:selected.id,revision:selected.revision,original:attributeDraft})}:undefined}/>
      </AttributeTableToolbar>
      <LocalAttributeTools handle={handle} disabled={busy||!!kind||vertexMode} write={writeAttributes}/>
      {tablePage.error&&<div role="alert">{tablePage.error} <button type="button" onClick={tablePage.refresh}>Thử lại</button></div>}
      <AttributeGrid rows={tablePage.rows} rowKey={r=>r.id} columnCount={2+columns.length} identityColumn={1}
        selected={r=>r.id===selected?.id} canOpen={()=>!busy&&!kind}
        open={r=>{if(r.id!==selected?.id&&allowDiscard())void run(()=>select(r.id))}}
        header={<><th>ID đối tượng</th><th>Phiên bản</th>{columns.map(c=><th key={c}>{c}</th>)}</>}
        cells={r=><><td title={r.id}>{r.id}</td><td>{r.revision}</td>
          {columns.map(c=><td key={c} title={attributeText(r.attributes[c])}>{attributeText(r.attributes[c])}</td>)}</>}/>
      {!tablePage.loading&&!tablePage.error&&!tablePage.rows.length&&<p role="status">Không có đối tượng phù hợp.</p>}
      <AttributePager first={tablePage.previous?tablePage.refresh:undefined} label={"Trang "+tablePage.number} previous={tablePage.previous} next={tablePage.next}/>
      {editingAttributes&&selected&&<AttributeEditorDialog layerName={activeName} featureId={selected.id}
        json={selected.fields&&!parsedAttributes.problem&&!formIssues?.size?parsedAttributes.text:undefined}
        dirty={parsedAttributes.problem?attributeDraft!==attrEditor.original:parsedAttributes.text!==readLocalDraft(attrEditor.original).text} closeBlocked={busy} saveDisabled={busy||!dirtyFields||!!parsedAttributes.problem||!!formIssues?.size}
        close={()=>{setAttributeDraft(attrEditor.original);setAttrEditor(undefined)}}
        save={()=>void run(async()=>{
          setAttrError("");
          try{await saveSelected();setAttrEditor(undefined)}catch(error){setAttrError(String(error));throw error}
        })}>
        <LocalAttributeForm rawEditor={!selected.fields} record={selected} draft={attributeDraft} parsed={parsedAttributes} fieldErrors={formIssues} disabled={busy} change={setAttributeDraft}/>
        {Array.from(formIssues??[]).filter(([name])=>!selected.fields?.some(f=>f.name===name)).map(([name,error])=><p key={name} role="alert">{name} · {error}</p>)}
        {attrError&&<p role="alert">{attrError}</p>}
      </AttributeEditorDialog>}
      {selected&&<details className="ovg-feature-inspector" hidden={editingAttributes}><summary>Thuộc tính và hình học</summary><LocalAttributeForm key={selected.id} record={selected} draft={attributeDraft} parsed={parsedAttributes} disabled={busy} change={setAttributeDraft}/><label>Tọa độ hình học GeoJSON<Textarea disabled={busy} rows={4} value={geometryText} onChange={e=>setGeometryText(e.target.value)}/></label>{selected.native&&<label>Tọa độ đang lưu theo EPSG:{selected.native.crs} (chỉ đọc)<Textarea readOnly rows={3} value={JSON.stringify(selected.native.geometry)}/></label>}<Button disabled={busy||!!kind||!!measuring} aria-pressed={vertexMode} onClick={()=>setVertexMode(!vertexMode)}>Kéo đỉnh trên bản đồ</Button>{lineVertices(selected.geometry)>=3&&<span className="ovg-line-tools"><label>Tách tại đỉnh<input type="number" aria-label="Đỉnh tách" min={1} max={lineVertices(selected.geometry)-2} value={splitIndex} onChange={e=>setSplitIndex(e.target.value)}/></label><Button disabled={busy||!!kind||vertexMode} onClick={()=>void splitSelected()}>Tách đường</Button></span>}{lineVertices(selected.geometry)>=2&&<span className="ovg-line-tools"><Button disabled={busy} aria-pressed={mergePin?.id===selected.id} onClick={()=>setMergePin(mergePin?.id===selected.id?undefined:{id:selected.id,revision:selected.revision})}>Ghim đường để gộp</Button>{mergePin&&mergePin.id!==selected.id&&<Button disabled={busy||!!kind||vertexMode} onClick={()=>void mergeSelected()}>Gộp đường đã ghim với đường này</Button>}</span>}<Button disabled={busy||!dirtyFields||!!parsedAttributes.problem} onClick={()=>void run(saveSelected)}>Ghi thay đổi đối tượng</Button><Button disabled={busy} onClick={()=>{setVertexMode(false);setAttrs(JSON.stringify(selected.attributes,null,2));resetGeometryText(JSON.stringify(selected.geometry,null,2))}}>Hủy bản nháp</Button><Button disabled={busy} onClick={()=>void remove()}>Xóa đối tượng</Button></details>}
    </section>;
  const printMap=()=>run(async()=>{
    const m=map.current;
    if(!m)throw Error("Chưa mở bản đồ.");
    // Resizing the print panel schedules both a map resize and a viewport query.
    const deadline=performance.now()+5000;
    let stableFrames=0,lastSequence=sequence.current;
    while(stableFrames<2){
      await new Promise<void>(resolve=>requestAnimationFrame(()=>resolve()));
      if(!alive.current||map.current!==m||performance.now()>deadline)throw Error("Bản đồ chưa tải đủ dữ liệu để in.");
      const stable=!pending.current&&!dirty.current&&!m.isMoving()&&m.loaded()&&m.areTilesLoaded()&&loadedBounds.current===m.getBounds().toString()&&lastSequence===sequence.current;
      stableFrames=stable?stableFrames+1:0;
      lastSequence=sequence.current;
    }
    if(directRef.current&&directIncomplete.current)throw Error("Hãy phóng to để in đầy đủ lớp chỉ đọc.");
    const shown=[{handle,name:activeName,prefix:tileMode.current?"mvt":"local"},...overlays.map(o=>({...o,prefix:"overlay-"+o.handle}))];
    const pins:[string,string][]=shown.map(layer=>{
      const generation=displayedGenerations.current.get(layer.handle);
      if(generation===undefined||!m.getLayer(layer.prefix+"-line"))throw Error("Lớp bản đồ chưa tải đủ. Hãy chờ hoặc phóng to để in.");
      return [layer.handle,generation];
    });
    const legend:LayoutLayer[]=shown.map(layer=>({label:layer.name,lineId:layer.prefix+"-line"}));
    if(directRef.current)legend.push({label:directRef.current.table,lineId:"direct-line"});
    if(cad.current)legend.push({label:"DXF",lineId:"cad-line"});
    if(raster)legend.push({label:"MBTiles"});
    if(m.getLayer("photo-overview"))legend.push({label:"Ảnh UAV"});
    if(draft.current.length||vertexGeometry.current)legend.push({label:"Bản nháp",lineId:"draft-line"});
    const captured=sequence.current;
    if(printGrid&&Math.abs(m.getPitch())>.001)throw Error("Đặt góc nghiêng về 0° để in lưới kinh vĩ tuyến, hoặc bỏ chọn lưới.");
    const jpeg=await exportMapLayout(m,printTitle.trim(),"",legend,portrait,"jpeg",{attribution:raster?.attribution,grid:printGrid});
    if(!alive.current||captured!==sequence.current||pins.some(([id,gen])=>displayedGenerations.current.get(id)!==gen))throw Error("Khung nhìn đã đổi. Hãy xuất lại.");
    if(await desktop.exportLayoutPdf(handle,pins,jpeg))setNotice("Đã xuất PDF A4");
  });
  const nativeGroups={file:<div className="studio-ribbon-group"><span>Tệp</span><Button disabled={busy} onClick={()=>void run(async()=>{await desktop.checkpoint(handle);setNotice("Đã lưu dữ liệu")})} title="Lưu dữ liệu" aria-label="Lưu dữ liệu"><StudioToolIcon name="save"/></Button><Button disabled={busy} onClick={()=>{if(allowDiscard())void run(async()=>{const n=await desktop.importGeoJSON(handle);if(n!==null)await afterMutation()})}} title="Nhập GeoJSON" aria-label="Nhập GeoJSON"><StudioToolIcon name="import"/></Button></div>,
navigation:<div className="studio-ribbon-group"><span>Điều hướng</span><Button aria-label="Phóng to bản đồ" disabled={!ready} onClick={()=>map.current?.zoomIn()} title="Phóng to"><StudioToolIcon name="zoomIn"/></Button><Button aria-label="Thu nhỏ bản đồ" disabled={!ready} onClick={()=>map.current?.zoomOut()} title="Thu nhỏ"><StudioToolIcon name="zoomOut"/></Button><Button disabled={!ready} onClick={()=>map.current?.resetNorth()} title="Hướng Bắc" aria-label="Hướng Bắc"><StudioToolIcon name="north"/></Button><Button aria-pressed={measuring==="distance"} disabled={!ready||!!kind||vertexMode} onClick={()=>toggleMeasure("distance")} title="Đo khoảng cách" aria-label="Đo khoảng cách"><StudioToolIcon name="ruler"/></Button><Button aria-pressed={measuring==="area"} disabled={!ready||!!kind||vertexMode} onClick={()=>toggleMeasure("area")} title="Đo diện tích" aria-label="Đo diện tích"><StudioToolIcon name="area"/></Button></div>,
editing:<div className="studio-ribbon-group"><span>Biên tập</span>{(["point","line","polygon"] as const).map(k=><Button key={k} aria-pressed={kind===k} disabled={!ready||busy} onClick={()=>begin(k)} title={{point:"Vẽ điểm",line:"Vẽ đường",polygon:"Vẽ vùng"}[k]} aria-label={{point:"Vẽ điểm",line:"Vẽ đường",polygon:"Vẽ vùng"}[k]}><StudioToolIcon name={k}/></Button>)}<Button disabled={busy||!kind||count<(kind==="polygon"?3:kind==="line"?2:1)} onClick={()=>void reviewDrawing()} title="Ghi đối tượng" aria-label="Ghi đối tượng"><StudioToolIcon name="check"/></Button><Button disabled={busy||!kind} onClick={clearDraft} title="Hủy bản nháp" aria-label="Hủy bản nháp"><StudioToolIcon name="cancel"/></Button></div>,
snapping:<div className="studio-ribbon-group"><span>Bắt điểm</span><Button disabled={!ready||tiles} aria-pressed={snap.enabled&&!tiles} className="studio-snap-toggle" title="Bắt điểm lớp đang sửa (hình học gốc)" onClick={()=>setSnap(s=>({...s,enabled:!s.enabled}))}>Snap</Button>{snap.enabled&&!tiles&&<><Select aria-label="Chế độ snapping" value={snap.mode} onChange={e=>setSnap(s=>({...s,mode:e.target.value as SnapSettings["mode"]}))}><option value="smart">Thông minh</option><option value="both">Đỉnh và cạnh</option><option value="vertex">Đỉnh</option><option value="edge">Cạnh</option><option value="midpoint">Trung điểm</option><option value="intersection">Giao điểm</option></Select><Select aria-label="Dung sai snapping" value={snap.tolerance} onChange={e=>setSnap(s=>({...s,tolerance:Number(e.target.value)}))}>{[4,6,10,15,20,25].map(n=><option key={n} value={n}>{n}px</option>)}</Select></>}</div>,
history:<div className="studio-ribbon-group"><span>Lịch sử</span><Button disabled={busy} onClick={()=>runHistory(false)} title="Hoàn tác" aria-label="Hoàn tác"><StudioToolIcon name="undo"/></Button><Button disabled={busy} onClick={()=>runHistory(true)} title="Làm lại" aria-label="Làm lại"><StudioToolIcon name="redo"/></Button></div>};
  const ribbon=<div className="studio-ribbon" role="toolbar" aria-label="Công cụ bản đồ">
   <DockableWorkbenchToolbar key={projectId} storageKey={"ovg:desktop:toolbar:"+projectId} mapHost={ready?canvas.current:null} groupIds={["file","navigation","editing","snapping","history"]} groupNames={{"file": "Tệp", "navigation": "Điều hướng", "editing": "Biên tập", "snapping": "Bắt điểm", "history": "Lịch sử"}} groups={nativeGroups} showDetail={false} labelText="Công cụ GIS native" extra={<Button className="studio-ribbon-more" aria-expanded={toolsExpanded} onClick={()=>setToolsExpanded(v=>!v)}>{toolsExpanded?"Thu gọn":"Công cụ khác"}</Button>}/>
  </div>;
  return <section className="ovg-local-workbench studio-gis-workbench">
    {write.phase==="unknown"&&<p role="alert">Chưa xác định kết quả giao dịch GeoPackage. Yêu cầu ban đầu đang được giữ nguyên; kho hiện tại chưa có API biên nhận theo payload. Không gửi lại, đổi lớp hoặc bỏ nháp trước khi xác minh dữ liệu.</p>}
    {kind&&newFeatureId.current&&createFields!==undefined&&createPortal(<div className="ovg-feature-dialog">
      <Modal id="desktop.create-feature" title="Tạo đối tượng GIS" size="sm" close={()=>{if(!working.current&&fence.getSnapshot().phase==="idle")setCreateFields(undefined)}} footer={<>
        <Button disabled={busy} onClick={()=>setCreateFields(undefined)}>Trở lại bản đồ</Button>
        <Button variant="primary" disabled={busy||!!parsedAttributes.problem||createIssues.size>0} onClick={()=>void run(async()=>{
          try{await saveDrawing(createFields)}catch(error){if(alive.current)setCreateError(String(error));throw error}
        })}>Tạo đối tượng</Button>
      </>}>
      <p>{activeName} · {{point:"Điểm",line:"Đường",polygon:"Vùng"}[kind]}</p>
      <LocalAttributeForm record={{id:newFeatureId.current,fields:createFields}} draft={attributeDraft} parsed={parsedAttributes}
        disabled={busy} fieldErrors={createIssues} change={value=>{setCreateError("");setAttributeDraft(value)}}/>
      {createError&&!parsedAttributes.problem&&!createIssues.size&&<p role="alert">{createError}</p>}
      {Array.from(createIssues).filter(([name])=>!createFields?.some(f=>f.name===name)).map(([name,error])=><p role="alert" key={name}>{name} · {error}</p>)}
      </Modal></div>,document.body)}
    {toolbarHost?createPortal(ribbon,toolbarHost):ribbon}
    {layoutOpen&&<section className="ovg-local-tools" aria-label="In bản đồ GeoPackage">
      <label>Tiêu đề bản đồ <Input value={printTitle} maxLength={100} onChange={e=>setPrintTitle(e.target.value)}/></label>
      <label><input type="checkbox" checked={portrait} onChange={e=>setPortrait(e.target.checked)}/> A4 dọc</label>
      <label><input type="checkbox" checked={printGrid} onChange={e=>setPrintGrid(e.target.checked)}/> Lưới kinh vĩ tuyến</label>
      <Button disabled={busy||!ready||!printTitle.trim()} onClick={()=>void printMap()}>Xuất PDF A4</Button>
      <Button disabled={busy} onClick={()=>setLayoutOpen(false)}>Đóng bảng in</Button>
    </section>}
    <div hidden={!toolsExpanded} className="ovg-local-tools studio-more-tools" role="toolbar" aria-label="Công cụ GIS nâng cao">
      <button disabled={busy||!ready||!!direct} onClick={()=>void openDirect()}>Mở GPKG chỉ đọc</button>
      {direct&&<><select aria-label="Lớp chỉ đọc" value={directTable} onChange={e=>{const table=e.target.value;setDirectTable(table);directRef.current=table?{id:direct.id,table}:null;(map.current?.getSource("direct") as GeoJSONSource|undefined)?.setData(empty());invalidate()}}><option value="">Chọn lớp</option>{direct.layers.filter(l=>l.epsg===4326&&l.z===0&&l.m===0).map(l=><option key={l.table} value={l.table}>{l.table}</option>)}</select><button disabled={busy} onClick={()=>void closeDirect()}>Đóng lớp chỉ đọc</button></>}
      <button disabled={busy} onClick={()=>void run(async()=>setReport(JSON.stringify(await desktop.integrity(handle),null,2)))}>Kiểm tra CSDL</button><button disabled={busy} onClick={()=>void run(async()=>{if(await desktop.compactLayer(handle))setNotice("Đã xuất bản sao GPKG compact; nguồn giữ nguyên.")})}>Compact bản sao GPKG</button><button disabled={busy} aria-expanded={csvOpen} onClick={()=>setCsvOpen(!csvOpen)}>Nhập CSV tọa độ</button><button disabled={busy} onClick={()=>void run(async()=>setReport(JSON.stringify(await desktop.providers(),null,2)))}>Data Provider</button>
      <button disabled={busy||!ready} aria-pressed={tiles} onClick={()=>void run(()=>setVectorTiles(!tiles))}>MVT vector tile</button>
      <button disabled={busy} onClick={()=>void run(async()=>{const c=await desktop.inspectGPKG(handle);if(c){setCatalog(c);setTable(singleLocalImportLayer(c.layers))}})}>Mở danh sách lớp GPKG</button>
      {catalog&&<><ImportLayerSelect options={localImportOptions(catalog.layers)} value={table} onChange={setTable} disabled={busy}/><button disabled={busy||!table} onClick={()=>void run(async()=>{await desktop.importLayer(handle,catalog.id,table);await afterMutation()})}>Nhập lớp vào dự án hiện tại</button></>}
      <button disabled={busy||!ready||!!asset} onClick={()=>void openAsset("cad")}>Mở DXF XY</button><label>EPSG LAS <input aria-label="EPSG LAS" value={lasEpsg} maxLength={10} onChange={e=>setLasEpsg(e.target.value)}/></label><button disabled={busy||!!asset} onClick={()=>void openAsset("las")}>Đọc LAS</button><button disabled={busy||!!asset} onClick={()=>void openAsset("laz")}>Đọc LAZ</button><button disabled={busy||!!asset} onClick={()=>void openAsset("copc")}>Đọc COPC</button><button disabled={busy||!!asset} onClick={()=>void openAsset("glb")}>Đọc GLB</button><button disabled={busy||!asset} onClick={()=>void closeAsset()}>Đóng tài nguyên</button>
      <button disabled={busy||!ready} onClick={()=>void openRaster()}>Mở MBTiles PNG</button>
      <button disabled={busy||!raster} onClick={()=>void closeRaster()}>Đóng raster</button>
      <button disabled={busy} onClick={()=>void run(async()=>{await desktop.exportFile(handle,"gpkg")})}>Lưu bản sao GPKG</button>
      <button disabled={busy} onClick={()=>void run(async()=>{
        try{if(await desktop.exportFile(handle,"gpkg_layer"))setNotice("Đã xuất lớp GeoPackage");}
        catch(error){
          if(String(error)==="UNSUPPORTED_GPKG_ATTRIBUTE_TYPE_OR_NAME")throw Error("Hãy khai báo kiểu cho cột chỉ có NULL và kiểm tra các cột trùng tên, khác kiểu, chứa giá trị phức hợp hoặc vượt độ chính xác.");
          throw error;
        }
      })}>Xuất lớp GeoPackage</button>
      <button disabled={busy} title="Giữ CRS lưu trữ của lớp, kèm tệp .prj" onClick={()=>void run(async()=>{if(await desktop.exportFile(handle,"shp"))setNotice("Đã xuất lớp Shapefile (ZIP)");})}>Xuất lớp Shapefile</button>
      <button disabled={busy} onClick={()=>void run(async()=>{await desktop.exportFile(handle,"geojson")})}>Xuất GeoJSON</button>
      <button disabled={busy} aria-expanded={schemaOpen} onClick={()=>setSchemaOpen(!schemaOpen)}>Trường thuộc tính</button>
    </div>
    {schemaOpen&&<div className="ovg-local-tools"><label>Định nghĩa trường (JSON)<textarea rows={4} value={schemaText} onChange={e=>setSchemaText(e.target.value)}/></label><button disabled={busy} onClick={()=>void saveSchema()}>Áp dụng schema</button></div>}
    {csvOpen&&<div className="ovg-local-tools"><label>Cột X <input value={csvX} onChange={e=>setCsvX(e.target.value)} maxLength={128}/></label><label>Cột Y <input value={csvY} onChange={e=>setCsvY(e.target.value)} maxLength={128}/></label><label>CRS nguồn <select value={csvCrs} onChange={e=>setCsvCrs(e.target.value)}>{EXCHANGE_CRS.map(c=><option key={c.code} value={c.code}>EPSG:{c.code} · {c.label}</option>)}</select></label><select aria-label="Dấu phân cách CSV" value={csvDelimiter} onChange={e=>setCsvDelimiter(e.target.value as ","|";"|"tab")}><option value=",">Phẩy</option><option value=";">Chấm phẩy</option><option value="tab">Tab</option></select><button disabled={busy} onClick={()=>void run(async()=>{const epsg=Number(csvCrs);if(!Number.isSafeInteger(epsg)||epsg<=0||epsg>4294967295)throw Error("EPSG không hợp lệ");const n=await desktop.importCSV(handle,{x:csvX,y:csvY,epsg,delimiter:csvDelimiter});if(n!==null){setCsvOpen(false);await afterMutation()}})}>Chọn file CSV</button></div>}
    {report&&<section className="ovg-local-table"><button onClick={()=>setReport("")}>Đóng báo cáo</button><pre>{report}</pre></section>}
    <div className={"studio-map-frame"+(layoutOpen?(portrait?" print-portrait":" print-landscape"):"")}>
      <div ref={canvas} className="ovg-local-map" aria-label="Bản đồ dữ liệu cục bộ"/>
      <LayerLabels map={labelMap} ready={ready} rows={labelRows} views={labelViews}/>
    </div>
    {asset&&["las","laz","copc"].includes(asset.kind)&&<div className="ovg-local-tools"><button disabled={busy||pointPage===0} onClick={()=>void readPointPage(pointPage-1)}>Khối điểm trước</button><button disabled={busy||(pointPage+1)*2048>=asset.count} onClick={()=>void readPointPage(pointPage+1)}>Khối điểm tiếp</button>{asset.kind==="copc"&&<><input aria-label="COPC bbox XYZ min max" value={copcBounds} onChange={e=>setCopcBounds(e.target.value)}/><input aria-label="LOD" value={copcLevel} onChange={e=>setCopcLevel(e.target.value)}/><button disabled={busy} onClick={()=>void queryCopc()}>Truy vấn COPC LOD</button></>}</div>}
    <div className="studio-map-status"><div role="status" className="ovg-local-status">{notice}{assetPreview&&" · "+assetPreview}{raster&&" · Nguồn: "+raster.attribution}{kind&&" · Nhấp bản đồ để vẽ: "+count+" đỉnh"}</div><MapScaleControl map={map} ready={ready}/></div>
    {attributeHost?createPortal(attributes,attributeHost):attributeHost===undefined?attributes:null}
  </section>;
}
function StudioToolIcon({name}:{name:string}){
 const icons:Record<string,IconName>={ruler:"ruler",area:"area",save:"save",import:"import",zoomIn:"plus",zoomOut:"minus",north:"north",point:"point",line:"line",polygon:"polygon",check:"check",cancel:"close",undo:"undo",redo:"redo"};
 return <GisIcon name={icons[name]??"info"} size={19}/>;
}
