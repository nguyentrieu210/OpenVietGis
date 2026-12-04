import {lazy,Suspense,useEffect,useMemo,useState} from "react";
import {attachPrimaryMapClick} from "../primary-map-click";
import {LngLatBounds} from "../../../../../web-next/src/map-surface";
import {derive,fmtLength,fmtArea} from "../../../../../web-next/src/geometry/geom-measure";
import {identifyHits} from "../../../../../web-next/src/identify-plan";
import {validPoint,type Place,type Point} from "../../../../../web-next/src/navigation/navigation";
import {goToPlace} from "./geocode";
import type {NavigationIntent} from "../../../../../web-next/src/navigation/NavigationPanel";
import type {MapMouseEvent} from "../../../../../web-next/src/map-surface";
import {canRead,useGis,type MapToolMode} from "../context";
import {currentHit} from "../map-interaction";
import {drawToolOverlay,emptyNavigation,measureDrawing,navigationDrawing,type MeasureMode} from "./overlay";

const NavigationPanel=lazy(()=>import("../../../../../web-next/src/navigation/NavigationPanel").then(m=>({default:m.NavigationPanel})));
const ComparisonTools=lazy(()=>import("./ComparisonTools").then(m=>({default:m.ComparisonTools})));
type Tool=MapToolMode;
const labels:Record<Tool,string>={distance:"Đo khoảng cách",area:"Đo diện tích",identify:"Nhận dạng tại điểm",navigation:"Địa điểm và chỉ đường",compare:"So sánh bản đồ",temporal:"Chuỗi thời gian vector và raster"};
type Identified={layerId:string;key:string;source:string;content:string;schema:string};

export function MapTools({visible=true,compact=false}:{visible?:boolean;compact?:boolean}){
  const gis=useGis();
  if(!visible)return null;
  const t=(vi:string,en:string)=>gis.lang==="vi"?vi:en;
  if(!gis.access.full)return <p role="status">{t("Cần quyền đọc toàn bộ dự án để sử dụng công cụ bản đồ.","Full project read access is required for map tools.")}</p>;
  if(gis.editBusy || gis.editDraft)return <p role="status">{t("Hoàn tất hoặc hủy bản nháp biên tập trước khi đo đạc.","Finish or discard the active edit draft before using map tools.")}</p>;
  if(!gis.surface.current)return <p role="status">{t("Đang chuẩn bị bản đồ…","Preparing map…")}</p>;
  return <ActiveTools compact={compact} key={JSON.stringify([gis.accountId,gis.project.organization_id,gis.project.id])}/>;
}

function ActiveTools({compact}:{compact:boolean}){
  const gis=useGis(),map=gis.surface.current!;
  const tool=gis.mapToolMode;
  const [points,setPoints]=useState<Point[]>([]);
  const [hits,setHits]=useState<Identified[]|null>(null);
  const [nav,setNav]=useState(emptyNavigation);
  const [location,setLocation]=useState<Point|null>(null);
  const [intent,setIntent]=useState<NavigationIntent>();
  const measuring=tool==="distance" || tool==="area";
  const drawing=useMemo(()=>measuring ? measureDrawing(tool,points) : navigationDrawing(nav),[tool,points,nav,measuring]);
  useEffect(()=>{if(drawing.features.length)return drawToolOverlay(map,drawing);},[map,drawing]);
  const visibleIds=useMemo(()=>new Set(gis.mapDraft.references.filter(l=>l.visible).map(l=>l.layer_id)),[gis.mapDraft.references]);
  useEffect(()=>{
    if(!measuring && tool!=="identify")return;
    return attachPrimaryMapClick(map,pixel=>{
      if(measuring){
        const center=map.unproject(pixel).wrap(),point:Point=[center.lng,center.lat];
        if(validPoint(point))setPoints(old=>old.length>=512?old:[...old,point]);
      }else{
        const candidates=map.queryRenderedFeatures(pixel).flatMap(f=>{
          const hit=currentHit(f,gis.entries,visibleIds);
          return hit && canRead(gis.entries.get(hit.layer)) ? [{properties:{layerId:hit.layer,key:hit.fid}}] : [];
        });
        setHits(identifyHits(candidates).map(hit=>{
          const layer=gis.entries.get(hit.layerId)!.layer;
          return {...hit,source:layer.source_id,content:layer.source.content_revision,schema:layer.source.schema_revision};
        }));
      }
    });
  },[gis.entries,map,tool,measuring,visibleIds]);
  useEffect(()=>{
    if(tool!=="navigation")return;
    const context=(event:MapMouseEvent)=>{
      const p=event.lngLat.wrap(),point:Point=[p.lng,p.lat];
      if(!validPoint(point))return;
      event.originalEvent.preventDefault();setLocation(point);
    };
    map.on("contextmenu",context);
    return ()=>{map.off("contextmenu",context);};
  },[map,tool]);
  useEffect(()=>{setPoints([]);setHits(null);setNav(emptyNavigation);setIntent(undefined);setLocation(null);},[tool]);
  useEffect(()=>{
    if(!tool)return;
    function escape(e:KeyboardEvent){if(e.key==="Escape"&&e.target===map.getCanvas()){e.preventDefault();e.stopPropagation();gis.setMapToolMode(null);}}
    window.addEventListener("keydown",escape,true);return ()=>window.removeEventListener("keydown",escape,true);
  },[tool,map,gis.setMapToolMode]);
  function choose(next:Tool){gis.setMapToolMode(tool===next?null:next);}
  function fly(place:Place){
    if(!validPoint(place.point))return;
    setNav(old=>({...old,pin:place.point}));goToPlace(map,place);
  }
  const currentHits=hits?.filter(h=>{
    const e=gis.entries.get(h.layerId);
    return canRead(e) && visibleIds.has(h.layerId) && e?.layer.source_id===h.source &&
      e.layer.source.content_revision===h.content && e.layer.source.schema_revision===h.schema;
  });
  const geom=measuring ? drawing.features[0]?.geometry : null;
  const crossing=geom?.type==="Polygon" && geom.coordinates[0]!.some((p,i,a)=>i>0 && Math.abs(p[0]!-a[i-1]![0]!)>180);
  const result=geom && !crossing?derive(geom):null;
  const saved=gis.map?.configuration.default_viewpoint;
  return <fieldset className="gis-map-tools"><legend className="gis-map-tools-sr">Công cụ bản đồ</legend>
    {compact?<div className="gis-map-hud-title"><strong>{tool?labels[tool]:(gis.lang==="vi"?"Công cụ bản đồ":"Map tools")}</strong>
      <button type="button" aria-label={gis.lang==="vi"?"Dừng công cụ":"Stop tool"} onClick={()=>gis.setMapToolMode(null)}>×</button></div>:<>
      <button type="button" disabled={!saved} onClick={()=>{if(saved)map.jumpTo({center:[saved.longitude,saved.latitude],zoom:saved.zoom,bearing:saved.bearing,pitch:saved.pitch});}}>{gis.lang==="vi"?"Về góc nhìn đã lưu":"Go to saved view"}</button>
      {Object.entries(labels).map(([id,label])=><button type="button" aria-pressed={id===tool} key={id} onClick={()=>choose(id as Tool)}>{label}</button>)}
    </>}
    {measuring && <div><p>{compact?"Bấm bản đồ để đo":"Chọn lần lượt các điểm trên bản đồ"} · WGS 84 · {points.length}/512</p>
      <output>{crossing ? "Chưa hỗ trợ đo diện tích qua kinh tuyến 180°." : result?.area!==undefined ? fmtArea(result.area)+" · "+fmtLength(result.perimeter!) :
        result?.length!==undefined ? fmtLength(result.length) : "Chưa đủ điểm để đo"}</output>
      <button type="button" disabled={!points.length} onClick={()=>setPoints(old=>old.slice(0,-1))}>Bỏ điểm cuối</button>
      <button type="button" disabled={!points.length} onClick={()=>setPoints([])}>Xóa nét đo</button></div>}
    {tool==="identify" && <div><p>{currentHits ? (currentHits.length+" đối tượng tại điểm chọn") : "Bấm vào đối tượng trên bản đồ."}</p>
      {currentHits?.map(h=><button type="button" key={JSON.stringify([h.layerId,h.key])} onClick={()=>compact?gis.selectFeatures(h.layerId,[h.key],"replace"):gis.pick(h.layerId,h.key)}>
        {gis.entries.get(h.layerId)?.layer.name} · {h.key}</button>)}
      {compact&&currentHits?.length&&gis.selectedFeatureId?<button type="button" onClick={()=>{gis.setMapToolMode(null);gis.openPanel("feature-editor");}}>Xem thuộc tính</button>:null}</div>}
    {(tool==="compare" || tool==="temporal") && <Suspense fallback={<p role="status">Đang mở khung phụ…</p>}>
      <ComparisonTools temporal={tool==="temporal"} close={()=>gis.setMapToolMode(null)}/></Suspense>}
    {tool==="navigation" && <Suspense fallback={<p role="status">Đang mở công cụ điều hướng…</p>}>
      {location && <fieldset><legend>{location.map(v=>v.toFixed(5)).join(", ")} · EPSG:4326</legend>
        {([["from","Điểm đầu A"],["to","Điểm cuối B"],["via","Điểm dừng"],["reverse","Tra địa chỉ"]] as const)
          .map(([k,v])=><button type="button" key={k} onClick={()=>{setIntent({[k]:location});setLocation(null);}}>{v}</button>)}
      </fieldset>}
      <NavigationPanel client={gis.client} scope={{accountId:gis.accountId,organizationId:gis.project.organization_id,projectId:gis.project.id}}
        importLayer={gis.project.status==="active" && gis.access.write && !gis.navigationImport ? gis.stageNavigationImport : undefined}
        {...(intent && {initial:intent})}
        center={()=>{const p=map.getCenter().wrap(),point:Point=[p.lng,p.lat];return validPoint(point)?point:null;}} fly={fly}
        clearRoute={()=>setNav(old=>({...old,route:[],stops:[]}))}
        showRoute={(route,stops)=>{
          if(route.length<2 || !route.every(validPoint) || !stops.every(validPoint))return;
          setNav(old=>({...old,route,stops}));
          const bounds=new LngLatBounds();
          for(const p of route)bounds.extend(p);
          for(const stop of stops)bounds.extend(stop);
          map.fitBounds(bounds,{padding:24,maxZoom:17});
        }} showAreas={(areas,origin)=>{
          setNav(old=>({...old,areas}));
          if(!areas?.features.length || !origin)return;
          const bounds=new LngLatBounds(origin,origin);
          for(const f of areas.features){
            const positions=f.geometry.type==="Polygon"?f.geometry.coordinates.flat():f.geometry.coordinates.flat(2);
            for(const [lon,lat] of positions)bounds.extend([origin[0]+(lon!-origin[0]+540)%360-180,lat!]);
          }
          map.fitBounds(bounds,{padding:24,maxZoom:17});
        }}/>
    </Suspense>}
  </fieldset>;
}
