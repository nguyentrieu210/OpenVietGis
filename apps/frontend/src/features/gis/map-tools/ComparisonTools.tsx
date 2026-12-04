import {useEffect,useState} from "react";
import type {StoredRaster} from "../../../../../web-next/src/raster/ProjectRaster";
import {readRasterCatalog} from "../../processing/RasterInputs";
import {loadProcessingAccess} from "../../processing/processing-access";
import {projectApiPath} from "../../../../../../packages/client-sdk/src/http";
import type {StudioFeatureCollection,StudioRow} from "../../../../../web-next/src/studio-contract";
import type {GeoJSONSource,LayerSpecification} from "../../../../../web-next/src/map-surface";
import {SecondaryMapView} from "../../../../../web-next/src/SecondaryMapView";
import {TemporalMapView} from "../../../../../web-next/src/TemporalMapView";
import {COMPARISON_LIMITS,comparisonCollection} from "../../../../../web-next/src/secondary-map-plan";
import {canRead,useGis} from "../context";
import {comparisonFeatures} from "./comparison";
import "./comparison.css";

// Comparison owner adds the layer ID filter. Keep the actual paint values of the primary renderer.
const templates:LayerSpecification[]=[
  {id:"areas",source:"core",type:"fill",filter:["==",["geometry-type"],"Polygon"],
    paint:{"fill-color":["get","ovgColor"],"fill-opacity":["get","ovgOpacity"]}},
  {id:"paths",source:"core",type:"line",filter:["==",["geometry-type"],"LineString"],
    paint:{"line-color":["get","ovgColor"],"line-width":["get","ovgWidth"],"line-opacity":["get","ovgOpacity"]}},
  {id:"points",source:"core",type:"circle",filter:["==",["geometry-type"],"Point"],
    paint:{"circle-color":["get","ovgColor"],"circle-radius":["get","ovgRadius"],"circle-opacity":["get","ovgOpacity"]}}
];
export function ComparisonTools({temporal,close}:{temporal:boolean;close:()=>void}){
  const {entries,mapDraft,surface,accountId,project,snapRows,client}=useGis();
  const map=surface.current,refs=mapDraft.references;
  const [snapshot,setSnapshot]=useState<{entries:typeof entries;refs:typeof refs;collection:StudioFeatureCollection;rows:StudioRow[]}|null>(null);
  const [error,setError]=useState("");
  const [revision,refresh]=useState(0);
  const [frames,setFrames]=useState<number[]>([1]);
  function addFrame(){
    setFrames(open=>{
      const next=[1,2,3].find(id=>!open.includes(id));
      return next?[...open,next].sort():open;
    });
  }
  function removeFrame(id:number){
    if(frames.length===1)close();
    else setFrames(open=>open.filter(f=>f!==id));
  }
  const [rasterRequest,requestRaster]=useState(0),[rasters,setRasters]=useState<StoredRaster[]|null>(null);
  const [rasterMessage,setRasterMessage]=useState("");
  const {organization_id:org,id:pid}=project;
  useEffect(()=>{
    if(!temporal || !rasterRequest)return;
    const controller=new AbortController();
    setRasters(null);setRasterMessage("Đang đọc danh mục raster…");
    async function read(){
      const access=await loadProcessingAccess(client,org,pid,accountId);
      controller.signal.throwIfAborted();
      if(!access.canRead || !access.unrestricted)throw Error("Cần quyền đọc toàn dự án để mở chuỗi raster.");
      const items=await readRasterCatalog(client,org,pid,controller.signal);
      if(!controller.signal.aborted){setRasters(items);setRasterMessage(items.length?"":"Dự án chưa có raster.");}
    }
    void read().catch(e=>{if(!controller.signal.aborted)setRasterMessage(e instanceof Error?e.message:String(e));});
    return ()=>controller.abort();
  },[temporal,rasterRequest,client,accountId,org,pid]);
  const selected=refs.flatMap(r=>{
    const entry=entries.get(r.layer_id);
    return r.visible && entry?.canDisplay && canRead(entry)?[entry]:[];
  });
  const layers=selected.map(({layer,view})=>({id:layer.id,name:layer.name,min:view.minZoom,max:view.maxZoom}));
  useEffect(()=>{
    if(!map)return;
    let live=true;
    setSnapshot(null);setError("");
    async function read(){
      const collection:StudioFeatureCollection={type:"FeatureCollection",features:[]};
      const visible=refs.flatMap(r=>{const e=entries.get(r.layer_id);return r.visible && e?.canDisplay && canRead(e)?[e]:[];});
      if(visible.length>COMPARISON_LIMITS.layers)throw Error("Số lớp vượt giới hạn khung so sánh.");
      const rows:StudioRow[]=[];
      for(const e of visible){
        const src=map!.getSource("layer-"+e.layer.id);
        if(src?.type!=="geojson")continue;
        const data=await (src as GeoJSONSource).getData();
        if(!live)return;
        if(data.type!=="FeatureCollection")continue;
        const features=comparisonFeatures(data,e.layer);
        if(collection.features.length+features.length>COMPARISON_LIMITS.features)throw Error("Tập hiển thị vượt 5.000 đối tượng.");
        for(const f of features){
          collection.features.push(f);
          const key=f.properties!.key as string,fid=key.slice(e.layer.source_id.length+1);
          const row=snapRows.current.get(JSON.stringify([e.layer.id,fid]));
          if(row?.key===key && row.layer.source_id===e.layer.source_id && row.layer.source.content_revision===e.layer.source.content_revision &&
            row.layer.source.schema_revision===e.layer.source.schema_revision)rows.push(row);
        }
      }
      const checked=comparisonCollection(collection,visible.map(({layer,view})=>({id:layer.id,name:layer.name,min:view.minZoom,max:view.maxZoom})));
      if(live)setSnapshot({entries,refs,collection:checked,rows});
    }
    void read().catch(e=>{if(live)setError(e instanceof Error?e.message:"Không đọc được dữ liệu đang hiển thị.");});
    return ()=>{live=false;};
  },[entries,refs,map,revision,snapRows]);
  const key="ovg:desk:comparison:"+JSON.stringify([accountId,project.organization_id,project.id,temporal]);
  return <div className="desk-comparison"><button type="button" onClick={()=>refresh(n=>n+1)}>Lấy lại dữ liệu từ bản đồ chính</button>
    {temporal && <><button type="button" onClick={()=>requestRaster(n=>n+1)}>Tải danh mục chuỗi raster</button>
      {rasterMessage && <p role="status">{rasterMessage}</p>}</>}
    {error && <p role="alert">{error}</p>}
    {snapshot?.entries===entries && snapshot.refs===refs && (temporal
      ? <TemporalMapView primary={surface} rows={snapshot.rows} collection={snapshot.collection} layers={selected.map(e=>e.layer)}
          templates={templates} storageKey={key} close={close} rasters={rasters??[]}
          {...(rasters?.length && {rasterTileUrl:(id:string)=>client.url(projectApiPath(org,pid)+"/raster/layers/"+encodeURIComponent(id)+"/tiles/{z}/{x}/{y}.png")})}/>
      : <><button type="button" onClick={addFrame} disabled={frames.length>=3}>Thêm khung so sánh</button>
        {frames.map(id=><fieldset key={id}><legend>Khung so sánh {id}</legend>
          <button type="button" onClick={()=>removeFrame(id)}>Bỏ khung so sánh {id}</button>
          <SecondaryMapView primary={surface} collection={snapshot.collection} layers={layers} templates={templates}
            storageKey={id===1?key:key+":"+id} close={()=>removeFrame(id)}/>
        </fieldset>)}</>)}
  </div>;
}
