import {LayerFilter, LayerName, LayerVisibility, ProjectLayerRow, ProjectLayerWindow, useProjectLayerWindow, layerSearchText, SymbolEditor, SymbolPreview} from "@openvietgis/ui-react/gis";
import {symbolFor,storedSymbol,presentationSignature} from "./layer-presentation";
import {Button,Input} from "@openvietgis/ui-react";
import {GisIcon} from "@openvietgis/ui-react/toolbar/gis-icons";
import {createContext,useContext,useCallback,useEffect,useRef,useState,type ReactNode,type ComponentProps} from "react";
import LocalWorkbench from "./LocalWorkbench";
import ProcessingPanel,{localProcessing} from "./ProcessingPanel";
import {ImportLayerSelect, localImportOptions, singleLocalImportLayer} from "../transfer/ImportLayerSelect";
import PhotoWorkspacePanel from "./PhotoWorkspacePanel";
import {Workbench,type PanelSpec} from "@openvietgis/ui-react/workbench";
import {projectMapPanels} from "@openvietgis/ui-react/workbench/project-panels";
import {STUDIO_COMMAND_EVENT,studioCommandFor,type StudioMode,type StudioDocumentActivity,type StudioDocumentLifecycle,type StudioMapStatus} from "./StudioShell";
import {desktop,type LayerInfo,type ProjectState,type ViewState,type LayerStyle,type ProcessingRef} from "../platform/desktop";
const StudioPanels=createContext<{layers:ReactNode;map:ReactNode;photo:ReactNode;processing:ReactNode;attributeRef:(el:HTMLDivElement|null)=>void}>({layers:null,map:null,photo:null,processing:null,attributeRef:()=>{}});
function LayersDock(){return <div className="studio-dock-panel">{useContext(StudioPanels).layers}</div>}
function MapDock(){return <div className="studio-dock-panel studio-dock-map">{useContext(StudioPanels).map}</div>}
function PhotoDock(){return <div className="studio-dock-panel">{useContext(StudioPanels).photo}</div>}
function ProcessingDock(){return <div className="studio-dock-panel">{useContext(StudioPanels).processing}</div>}
function AttributesDock(){return <div className="studio-dock-panel studio-attribute-host" ref={useContext(StudioPanels).attributeRef}/>}
const defaultPanels=["map","layers","inspector"];
const panels:PanelSpec[]=[
 ...projectMapPanels(MapDock,LayersDock,AttributesDock,true),
 {id:"inspector",title:"Xử lý ảnh Flycam",render:PhotoDock,persistent:true,placement:"within",referencePanel:"layers"},
 {id:"processing",title:"Xử lý không gian",render:ProcessingDock,persistent:true,placement:"within",referencePanel:"layers"},
];
export default function DesktopProject({rootHandle,projectId,mode,onActivity,onLifecycle,onStatus}:{rootHandle:string;projectId:string;mode:StudioMode;onActivity?:(state:StudioDocumentActivity)=>void;onLifecycle?:(api:StudioDocumentLifecycle|null)=>void;onStatus?:(status:StudioMapStatus)=>void}){
 const [toolbarHost,setToolbarHost]=useState<HTMLDivElement|null>(null);
 const [controlsHost,setControlsHost]=useState<HTMLDivElement|null>(null);
 const workbenchApi=useRef<Parameters<NonNullable<ComponentProps<typeof Workbench>["onReady"]>>[0]|null>(null);
 useEffect(()=>{workbenchApi.current?.getPanel(mode==="photo"?"inspector":"layers")?.api.setActive()},[mode]);
 const showAttributes=useCallback(()=>{
  const api=workbenchApi.current,map=api?.getPanel("map");
  if(!api||!map)return;
  const existing=api.getPanel("attributes");
  const panel=existing??api.addPanel({id:"attributes",component:"attributes",title:"Bảng thuộc tính",renderer:"always",position:{referencePanel:map,direction:"below"},initialHeight:220,minimumWidth:120,minimumHeight:80});
  if(existing&&(panel.group===map.group||panel.group===api.getPanel("layers")?.group))panel.api.moveTo({group:map.group,position:"bottom"});
  panel.api.setActive();
 },[]);
 useEffect(()=>{const onCommand=(event:Event)=>{const id=studioCommandFor(event,projectId);const panel=id==="view.layers"?"layers":id==="view.attributes"?"attributes":id==="view.photo"?"inspector":id==="workspace.processing"?"processing":null;if(panel==="attributes")showAttributes();else if(panel)workbenchApi.current?.getPanel(panel)?.api.setActive()};window.addEventListener(STUDIO_COMMAND_EVENT,onCommand);return()=>window.removeEventListener(STUDIO_COMMAND_EVENT,onCommand)},[projectId,showAttributes]);
 const [attributeHost,setAttributeHost]=useState<HTMLDivElement|null>(null);
 const [mapActivity,setMapActivity]=useState<StudioDocumentActivity>({busy:false,dirty:false}),[photoActivity,setPhotoActivity]=useState<StudioDocumentActivity>({busy:false,dirty:false});
 const mapLifecycle=useRef<StudioDocumentLifecycle|null>(null),photoLifecycle=useRef<StudioDocumentLifecycle|null>(null);
 const [layers,setLayers]=useState<LayerInfo[]>([]),[active,setActive]=useState("root"),[handles,setHandles]=useState<Record<string,string>>({root:rootHandle});
 const [visible,setVisible]=useState<string[]>(["root"]),[name,setName]=useState(""),[error,setError]=useState(""),[busy,setBusy]=useState(false);
 const [catalog,setCatalog]=useState<Awaited<ReturnType<typeof desktop.inspectGPKG>>>(null),[table,setTable]=useState("");
 const [preserveSchema,setPreserveSchema]=useState(true);
 const [presentation,setPresentation]=useState<ProjectState>();const [savedPresentation,setSavedPresentation]=useState<ProjectState>();const [layerQuery,setLayerQuery]=useState("");
 const [photoPreview,setPhotoPreview]=useState<string>();
 const [pickedFeature,setPickedFeature]=useState<string>(),[processingPreview,setProcessingPreview]=useState<GeoJSON.FeatureCollection>();
 const view=useRef<ViewState>({lon:106.7,lat:11,zoom:5,bearing:0,pitch:0});
 const layerViews=useRef<Record<string,ViewState>>({});
 const current=useRef(handles);current.current=handles;const alive=useRef(true);const lock=useRef(false);
 const reload=useCallback(async()=>{const x=await desktop.listLayers(rootHandle);if(alive.current)setLayers(x)},[rootHandle]);
 const run=useCallback(async(f:()=>Promise<void>)=>{
   if(lock.current)return;lock.current=true;setBusy(true);setError("");
   try{await f()}catch(e){if(alive.current)setError(String(e))}
   finally{lock.current=false;if(alive.current)setBusy(false)}
 },[]);
 useEffect(()=>{alive.current=true;void run(async()=>{
   await reload();const s=await desktop.projectState(rootHandle);
   if(!alive.current)return;
   view.current=s.view;layerViews.current[s.active]=s.view;
   const ids=s.layers.filter(l=>l.visible).map(l=>l.id);
   const opened:Record<string,string>={root:rootHandle};
   try{
     for(const id of [...new Set([s.active,...ids])].filter(i=>i!=="root").slice(0,7)){
       const w=await desktop.openLayer(rootHandle,id);if(!alive.current){await desktop.close(w.handle).catch(()=>{});throw Error("WORKSPACE_CLOSED")}
       opened[id]=w.handle;
     }
   }catch(e){for(const [id,h]of Object.entries(opened))if(id!=="root")await desktop.close(h).catch(()=>{});throw e}
   const activeId=opened[s.active]?s.active:"root";
   const visibleIds=[...new Set([...ids.filter(id=>!!opened[id]),activeId])];
   current.current=opened;
   setHandles(opened);
   setVisible(visibleIds);
   setActive(activeId);
   setPresentation(s);
   setSavedPresentation({...s,active:activeId,layers:s.layers.map(layer=>({...layer,visible:visibleIds.includes(layer.id)}))});
 });return()=>{alive.current=false;for(const [id,h]of Object.entries(current.current))if(id!=="root")void desktop.close(h).catch(()=>{})}},[reload,run,rootHandle]);
 const ensure=useCallback(async(id:string)=>{
   if(current.current[id])return current.current[id]!;
   const w=await desktop.openLayer(rootHandle,id);
   if(!alive.current){await desktop.close(w.handle).catch(()=>{});throw Error("WORKSPACE_CLOSED")}
   const next={...current.current,[id]:w.handle};current.current=next;setHandles(next);return w.handle;
 },[rootHandle]);
 const select=async(id:string)=>{if((mapActivity.busy||mapActivity.dirty)&&id!==active)throw Error("Hãy hoàn tất, lưu hoặc hủy bản nháp trước khi đổi lớp.");await ensure(id);if(id!==active){layerViews.current[active]=view.current;view.current=layerViews.current[id]??view.current;setActive(id)}setVisible(v=>v.includes(id)?v:[...v,id])};
 const toggle=async(id:string)=>{
   if(id===active)return;if(mapActivity.busy||mapActivity.dirty)throw Error("Hãy hoàn tất, lưu hoặc hủy bản nháp trước khi đổi hiển thị lớp.");
   if(visible.includes(id)){
     setVisible(v=>v.filter(x=>x!==id));
     if(id!=="root"&&current.current[id]){
       await desktop.close(current.current[id]!);const next={...current.current};delete next[id];current.current=next;setHandles(next);
     }
   }else{await ensure(id);setVisible(v=>[...v,id])}
 };
 const create=async()=>{
   if(mapActivity.busy||mapActivity.dirty)throw Error("Hãy hoàn tất, lưu hoặc hủy bản nháp trước khi tạo lớp.");const n=name.trim();if(!n)return;
   const x=await desktop.createLayer(rootHandle,n);setName("");await reload();await select(x.id);
 };
 const importSelected=async()=>{
   if(mapActivity.busy||mapActivity.dirty)throw Error("Hãy hoàn tất, lưu hoặc hủy bản nháp trước khi nhập lớp.");if(!catalog||!table)return;
   const x=await desktop.createLayer(rootHandle,table,catalog.id,table,preserveSchema).catch(error=>{
    if(["UNSUPPORTED_SOURCE_FIELD_TYPE","UNSUPPORTED_SOURCE_SCHEMA"].includes(String(error))){
     throw Error("Studio giữ được trường văn bản, số và boolean. Bỏ chọn “Giữ kiểu trường nguồn” để nhập các giá trị tương thích.");
    }
    throw error;
   });
   await reload();await select(x.id);
 };
 const order=presentation?.layers.map(l=>l.id)??[];
 const ordered=[...new Set([...order,"root",...layers.map(l=>l.id)])].filter(id=>id==="root"||layers.some(l=>l.id===id));
 const styleFor=(id:string):LayerStyle=>presentation?.layers.find(l=>l.id===id)?.style??{color:"#1976a3",opacity:.25};
 const changeStyle=(id:string,style:LayerStyle)=>{setPresentation(p=>p?{...p,layers:ordered.map(k=>({id:k,visible:visible.includes(k),style:k===id?style:styleFor(k)}))}:p)};
 const move=(id:string,d:number)=>{setPresentation(p=>{if(!p)return p;const i=ordered.indexOf(id),j=i+d;if(j<0||j>=ordered.length)return p;const ids=[...ordered];[ids[i],ids[j]]=[ids[j]!,ids[i]!];return {...p,layers:ids.map(k=>({id:k,visible:visible.includes(k),style:styleFor(k)}))}})};
 const save=useCallback(async()=>{if(!presentation)return;const next:ProjectState={...presentation,view:view.current,active,layers:ordered.map(id=>({id,visible:visible.includes(id),style:styleFor(id)}))};const saved=await desktop.saveProjectState(rootHandle,next);setPresentation(saved);setSavedPresentation(saved)},[presentation,active,ordered.join("|"),visible.join("|")]);
 const saveDocument=useCallback(async()=>{if(busy||mapActivity.busy||photoActivity.busy)return false;if(mapActivity.dirty&&mapLifecycle.current&&!await mapLifecycle.current.save())return false;if(photoActivity.dirty&&photoLifecycle.current&&!await photoLifecycle.current.save())return false;try{await save();return true}catch(e){if(alive.current)setError(String(e));return false}},[busy,mapActivity,photoActivity,save]);
 const configurationDirty=!!savedPresentation&&presentationSignature(savedPresentation.layers,savedPresentation.active)!==
   presentationSignature(ordered.map(id=>({id,visible:visible.includes(id),style:styleFor(id)})),active);
 useEffect(()=>{
   onActivity?.({busy:mapActivity.busy||photoActivity.busy||busy,dirty:mapActivity.dirty||photoActivity.dirty||configurationDirty});
   return ()=>onActivity?.({busy:false,dirty:false});
 },[mapActivity,photoActivity,busy,configurationDirty,onActivity]);
 const discardDocument=useCallback(async()=>{
   if(configurationDirty&&savedPresentation){
     const savedVisible=savedPresentation.layers.filter(layer=>layer.visible).map(layer=>layer.id);
     const previous=current.current;
     try{
       for(const id of savedVisible)await ensure(id);
     }catch(error){
       const added=Object.entries(current.current).filter(([id])=>!previous[id]);
       for(const [,handle] of added)await desktop.close(handle).catch(()=>{});
       current.current=previous;
       if(alive.current){setHandles(previous);setError(String(error))}
       return false;
     }
     const restored={...current.current};
     for(const [id,handle] of Object.entries(restored)){
       if(id==="root"||savedVisible.includes(id))continue;
       try{await desktop.close(handle);delete restored[id]}catch{/* Retain the handle for project cleanup. */}
     }
     if(!alive.current)return false;
     current.current=restored;
     setHandles(restored);
     setActive(savedPresentation.active);
     setVisible(savedVisible);
     setPresentation(savedPresentation);
   }
   return await mapLifecycle.current?.discard()!==false&&await photoLifecycle.current?.discard()!==false;
 },[configurationDirty,savedPresentation,ensure]);
 useEffect(()=>{onLifecycle?.({save:saveDocument,discard:discardDocument});return()=>onLifecycle?.(null)},[onLifecycle,saveDocument,discardDocument]);
 const overlays=ordered.filter(id=>visible.includes(id)).filter(id=>id!==active&&!!handles[id]).map(id=>({id,handle:handles[id]!,name:id==="root"?"Lớp mặc định":layers.find(l=>l.id===id)?.name??id,style:styleFor(id)}));
 const query=layerSearchText(layerQuery.trim());
 const layerNames=new Map(layers.map(layer=>[layer.id,layer.name]));
 const treeLayers=ordered.map(id=>({key:"layer:"+id,id,name:id==="root"?"Lớp mặc định":layerNames.get(id)??id})).filter(layer=>layerSearchText(layer.name).includes(query));
 const treeOrder=treeLayers.map(layer=>layer.id);
 const treeRef=useRef<HTMLDivElement>(null);
 const layerWindow=useProjectLayerWindow(treeRef,treeLayers);
 const renderLayer=(l:typeof treeLayers[number])=><ProjectLayerRow key={l.id} id={l.id} selected={active===l.id} className={active===l.id?"active":""}>
         <LayerVisibility label={"Hiển thị "+l.name} checked={visible.includes(l.id)} disabled={busy||active===l.id}
           title={active===l.id?"Chọn lớp khác để ẩn lớp đang làm việc":undefined} onChange={()=>void run(()=>toggle(l.id))}/>
         <SymbolPreview family="polygon" style={symbolFor(styleFor(l.id))}/>
         <LayerName id={l.id} name={l.name} order={treeOrder} title={l.name} aria-pressed={active===l.id} aria-disabled={busy}
           onClick={()=>void run(()=>select(l.id))}
           onNavigate={next=>{
             void run(async()=>{
               await select(next);
               layerWindow.focusLayer(next);
             });
           }}
           onKeyDown={event=>{
             if(event.altKey&&(event.key==="ArrowUp"||event.key==="ArrowDown")){
               event.preventDefault();
               if(!busy&&presentation)move(l.id,event.key==="ArrowUp"?-1:1);
             }
           }}/>
         <Button disabled={busy||!presentation||l.id===ordered[0]} aria-label={"Đưa lớp "+l.name+" lên"} onClick={()=>move(l.id,-1)}><GisIcon name="up" size={15}/></Button>
         <Button disabled={busy||!presentation||l.id===ordered.at(-1)} aria-label={"Đưa lớp "+l.name+" xuống"} onClick={()=>move(l.id,1)}><GisIcon name="down" size={15}/></Button>
       </ProjectLayerRow>;
 const layerPanel=<div className="ovg-project-layers" aria-label="Quản lý lớp">
     <strong>Lớp dự án</strong><LayerFilter value={layerQuery} onChange={setLayerQuery}/>
     <div role="tree" ref={treeRef} aria-label="Lớp dự án" data-windowed={layerWindow.enabled} className="ovg-local-layer-tree">
       {layerWindow.enabled
         ? <ProjectLayerWindow rows={treeLayers} virtual={layerWindow.virtual} renderRow={renderLayer}/>
         : treeLayers.map(renderLayer)}
     </div>
     {treeLayers.length===0&&<p role="status">Không có lớp phù hợp.</p>}
     <Input aria-label="Tên lớp mới" placeholder="Tên lớp mới" value={name} maxLength={128} onChange={e=>setName(e.target.value)}/><Button disabled={busy||mapActivity.busy||mapActivity.dirty||!name.trim()} onClick={()=>void run(create)} variant="primary">Tạo lớp</Button>
     <Button disabled={busy} onClick={()=>void run(async()=>{const c=await desktop.inspectGPKG(rootHandle);if(c){setCatalog(c);setTable(singleLocalImportLayer(c.layers))}})}>Nhập lớp từ GPKG</Button>
     {catalog&&<><ImportLayerSelect options={localImportOptions(catalog.layers)} value={table} onChange={setTable} disabled={busy}/>
      <label><input type="checkbox" checked={preserveSchema} onChange={e=>setPreserveSchema(e.target.checked)}/> Giữ kiểu trường nguồn</label>
      <Button disabled={busy||mapActivity.busy||mapActivity.dirty||!table} onClick={()=>void run(importSelected)}>Tạo lớp từ bảng</Button></>}
     <details><summary>Ký hiệu đơn</summary><SymbolEditor key={active} family="polygon" value={symbolFor(styleFor(active))} disabled={busy||!presentation} onApply={symbol=>changeStyle(active,storedSymbol(symbol))}/></details>
     <p>CRS lưu trữ: EPSG:4326 · WGS 84. {layers.find(l=>l.id===active)?.source_epsg?`CRS nguồn: EPSG:${layers.find(l=>l.id===active)?.source_epsg}`:'CRS nguồn: không có thông tin.'}</p>
     <Button disabled={busy||!presentation} onClick={()=>void run(save)}>Lưu cấu hình dự án</Button>{configurationDirty&&<span role="status">Cấu hình lớp chưa lưu</span>}
     {error&&<span role="alert">{error}</span>}
   </div>;
// Whole-layer input reads one bounded attribute page; the engine accepts at most 128 rows per side.
 const activeFeatures=async():Promise<ProcessingRef[]>=>{const handle=current.current[active];if(!handle)throw Error("Lớp đang làm việc chưa mở.");const page=await desktop.attributes(handle,"0",128,"");if(page.next)throw Error("Lớp vượt 128 đối tượng; hãy chọn từng đối tượng.");return page.rows.map(r=>({layer:active,feature:r.id}))};
 const processingPanel=presentation?<ProcessingPanel open backend={localProcessing(rootHandle,"gpkg",activeFeatures)} revision="gpkg" picked={pickedFeature?{layer:active,feature:pickedFeature}:undefined} onPreview={setProcessingPreview} onCommit={async id=>{await reload();try{await ensure(id);setVisible(v=>v.includes(id)?v:[...v,id])}catch{/* The layer stays listed when the open-layer limit is reached. */}}}/>:null;
 const photoPanel=presentation?<PhotoWorkspacePanel key={rootHandle} handle={rootHandle} selected={photoPreview} onSelect={setPhotoPreview} expanded={mode==="photo"} onActivity={setPhotoActivity} onLifecycle={api=>{photoLifecycle.current=api}}/>:null;
 const mapPanel=presentation&&handles[active]?<><nav className="studio-layer-tabs" aria-label="Lớp đang mở">{ordered.filter(id=>!!handles[id]).map(id=><button key={id} aria-pressed={id===active} disabled={busy||(mapActivity.busy||mapActivity.dirty)&&id!==active} onClick={()=>void run(()=>select(id))}>{id==="root"?"Lớp mặc định":layers.find(l=>l.id===id)?.name??id}</button>)}</nav><LocalWorkbench key={handles[active]} projectId={projectId} handle={handles[active]!} activeName={active==="root"?"Lớp mặc định":layers.find(l=>l.id===active)?.name??active} overlays={overlays} photoPreview={photoPreview?{handle:rootHandle,id:photoPreview}:undefined} attributeHost={attributeHost} toolbarHost={toolbarHost} onActivity={setMapActivity} onLifecycle={api=>{mapLifecycle.current=api}} onStatus={onStatus} initialView={view.current} onView={v=>{view.current=v;layerViews.current[active]=v}} onSelect={setPickedFeature} preview={processingPreview} layerStyle={styleFor(active)} layerOrder={ordered.map(id=>id===active?"active":handles[id]).filter((id):id is string=>!!id)}/></>:<p role="status">Đang mở bản đồ…</p>;
 return <StudioPanels.Provider value={{layers:layerPanel,map:mapPanel,photo:photoPanel,processing:processingPanel,attributeRef:setAttributeHost}}><div className="studio-project-frame"><div className="studio-toolstrip"><div className="studio-global-toolbar" ref={setToolbarHost}/><div className="studio-panel-shortcuts"><button onClick={()=>workbenchApi.current?.getPanel("layers")?.api.setActive()}>Lớp</button><button onClick={()=>workbenchApi.current?.getPanel("inspector")?.api.setActive()}>Flycam</button><button onClick={showAttributes}>Bảng thuộc tính</button><div ref={setControlsHost}/></div></div><Workbench scope={{account:"local",project:projectId,workspace:"studio-qgis-v2"}} panels={panels} visiblePanels={defaultPanels} preset="studio" locale="vi" compact controlsHost={controlsHost} locked={mapActivity.busy||photoActivity.busy||busy} canReset={()=>!mapActivity.busy&&!photoActivity.busy&&!busy} onReady={api=>{workbenchApi.current=api;api.getPanel(mode==="photo"?"inspector":"layers")?.api.setActive()}}/></div></StudioPanels.Provider>;
}
