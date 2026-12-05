import {useEffect,useRef,useState} from "react";
import type {ApiClient} from "@openvietgis/client-sdk";
import type {ProjectScope} from "@openvietgis/spatial-workspace/session";
import {NavigationBookmarks} from "./NavigationBookmarks";
import {parsePoint,validPoint,type Place,type Places,type Point,type RouteResult,type RouteTrip} from "./navigation";
import {downloadNavigationFile,navigationFile,osmAttribution,placeGeoJson,routeChoices,routeGeoJson,type RouteChoice} from "./navigation-output";
import {vietnameseManeuver} from "./navigation-instructions";
import {areasMatch,contourMinutes,locationList,matrixMatches,optimizedStopOrder,type IsochroneAreas,type IsochroneResult,type MatrixResult,type OptimizedRoute} from "./network-analysis";
import "./navigation.css";
type ImportNavigation=(file:File)=>void;
export type NavigationIntent={from?:Point;to?:Point;via?:Point;reverse?:Point};
type Props={client:ApiClient;scope:ProjectScope;center:()=>Point|null;fly:(place:Place)=>void;showRoute:(points:Point[],stops:Point[])=>void;clearRoute:()=>void;showAreas:(areas:IsochroneAreas|null,origin?:Point)=>void;initial?:NavigationIntent;importLayer?:ImportNavigation|undefined};
function bookmarkScopeKey({accountId,organizationId,projectId}:ProjectScope){return JSON.stringify([accountId,organizationId,projectId])}
type Waypoint={id:number;text:string;point:Point|null};
type RoutePreview={response:RouteResult;choices:RouteChoice[];active:number;profile:string;stops:Point[];checkedAlternatives:boolean;optimized?:boolean};
const maxWaypoints=8;
type AddressProps={
  client:ApiClient;
  label:string;
  value:string;
  setValue:(value:string)=>void;
  point:Point|null;
  setPoint:(point:Point|null)=>void;
  center:()=>Point|null;
  onChoose?:(place:Place)=>void;
  onPaste?:(text:string)=>boolean;
};

function Address({client,label,value,setValue,point,setPoint,center,onChoose,onPaste}:AddressProps){
  const [items,setItems]=useState<Place[]>([]);
  const [error,setError]=useState("");
  const [loading,setLoading]=useState(false);
  const input=useRef<HTMLInputElement>(null);
  const suggestions=useRef<HTMLDivElement>(null);
  const centerRef=useRef(center);
  centerRef.current=center;

  useEffect(()=>{
    setItems([]);
    setError("");
    setLoading(false);
    if(point||value.trim().length<3)return;
    const controller=new AbortController();
    const timer=window.setTimeout(()=>{
      setLoading(true);
      const bias=centerRef.current();
      const params=new URLSearchParams({q:value.trim()});
      if(bias){
        params.set("lon",String(bias[0]));
        params.set("lat",String(bias[1]));
      }
      void client.request<Places>("/search/suggest?"+params,{signal:controller.signal,cache:"no-store"})
        .then(response=>{
          if(!controller.signal.aborted)setItems(response.items.filter(place=>validPoint(place.point)).map(place=>({...place,attribution:response.attribution||osmAttribution})));
        })
        .catch(()=>{
          if(!controller.signal.aborted)setError("Không thể truy cập dịch vụ địa chỉ OSM.");
        })
        .finally(()=>{
          if(!controller.signal.aborted)setLoading(false);
        });
    },500);
    return ()=>{
      window.clearTimeout(timer);
      controller.abort();
    };
  },[client,value,point]);

  function choose(place:Place){
    input.current?.focus();
    setPoint(place.point);
    setValue(place.label);
    setItems([]);
    onChoose?.(place);
  }

  return <div className="ovg-address">
    <label>{label}<input ref={input} value={value} maxLength={200} placeholder="Tìm địa điểm, địa chỉ hoặc tọa độ"
      onChange={event=>{
        setValue(event.target.value);
        setPoint(parsePoint(event.target.value));
      }}
      onPaste={event=>{
        if(onPaste?.(event.clipboardData.getData("text/plain")))event.preventDefault();
      }}
      onKeyDown={event=>{
        if(event.key!=="ArrowDown"&&event.key!=="ArrowUp")return;
        const buttons=suggestions.current?.querySelectorAll("button");
        const target=event.key==="ArrowDown"?buttons?.[0]:buttons?.[buttons.length-1];
        if(!target)return;
        event.preventDefault();
        target.focus();
      }} autoComplete="off"/></label>
    {loading&&<small role="status">Đang tìm…</small>}
    {error&&<small role="status">{error}</small>}
    {items.length>0&&<div ref={suggestions} className="grid gap-1" role="group" aria-label="Địa điểm gợi ý">
      {items.map((place,index)=><button type="button" className="live-search-result" key={index} onClick={()=>choose(place)}
        onKeyDown={event=>{
          if(event.key==="Escape"){
            event.stopPropagation();
            input.current?.focus();
            setItems([]);
            return;
          }
          if(event.key!=="ArrowDown"&&event.key!=="ArrowUp")return;
          event.preventDefault();
          const buttons=suggestions.current?.querySelectorAll("button");
          const next=index+(event.key==="ArrowDown"?1:-1);
          (buttons?.[next]??input.current)?.focus();
        }}>{place.label}</button>)}
    </div>}
    {point&&<small>{point.map(value=>value.toFixed(6)).join(", ")} · EPSG:4326</small>}
    <button type="button" onClick={()=>{
      const current=center();
      if(!current)return;
      setValue(current.join(", "));
      setPoint(current);
    }}>Dùng tâm bản đồ</button>
  </div>;
}
function manualPlace(point:Point,label:string):Place{
 return {point,label:label.trim()||point.join(", "),source:"Tọa độ WGS 84"};
}
function OutputActions({label,file,importLayer}:{label:string;file:()=>File;importLayer?:ImportNavigation|undefined}){
 return <div className="live-actions">
  <button type="button" onClick={()=>downloadNavigationFile(file())}>Xuất {label} GeoJSON</button>
  {importLayer&&<button type="button" onClick={()=>importLayer(file())}>Tạo lớp từ {label}</button>}
 </div>;
}
function PlaceOutput({place,importLayer}:{place:Place;importLayer?:ImportNavigation|undefined}){
 const [message,setMessage]=useState("");
 async function copy(){
  try{
   await navigator.clipboard.writeText(place.point.join(", "));
   setMessage("Đã sao chép tọa độ EPSG:4326.");
  }catch{
   setMessage("Không thể truy cập bảng nhớ tạm.");
  }
 }
 return <>
  <button type="button" onClick={()=>void copy()}>Sao chép tọa độ</button>
  {message&&<small role="status">{message}</small>}
  <OutputActions label="địa điểm" file={()=>navigationFile(placeGeoJson(place),"openvietgis-place.geojson")} importLayer={importLayer}/>
 </>;
}
function routeSummary(trip:RouteTrip){
 return `${trip.summary.length.toFixed(1)} km · ${Math.round(trip.summary.time/60)} phút`;
}
function RouteInstructions({trip}:{trip:RouteTrip}){
 const steps=trip.legs.flatMap(leg=>Array.isArray(leg.maneuvers)?leg.maneuvers:[])
  .filter(step=>typeof step?.instruction==="string"&&Number.isFinite(step.length)&&step.length>=0);
 if(!steps.length)return null;
 return <ol aria-label="Các bước chỉ đường">{steps.map((step,index)=>{
  const localized=vietnameseManeuver(step);
  const streets=localized&&Array.isArray(step.street_names)
   ?step.street_names.filter(name=>typeof name==="string"&&name.trim()).slice(0,3).join(" / ")
   :"";
  return <li key={index}>
   <span>{localized??<span lang="en">{step.instruction}</span>}{streets&&" · "+streets} · {step.length.toFixed(2)} km</span>
   {localized&&step.instruction&&<small className="ovg-route-provider-instruction" lang="en">{step.instruction}</small>}
  </li>;
 })}</ol>;
}
export function GlobePlaceSearch({client,scope,center,focusPlace,close,importLayer}:{
 client: ApiClient;
 scope: ProjectScope;
 center: () => Point | null;
 focusPlace: (place: Place) => boolean;
 close: () => void;
 importLayer?: ImportNavigation|undefined;
}){
 const [text,setText]=useState("");
 const [point,setPoint]=useState<Point|null>(null);
 const [selected,setSelected]=useState<Place|null>(null);
 const [status,setStatus]=useState("");
 function focus(place:Place){
  const ok=focusPlace(place);
  setStatus(ok?"":"Địa cầu chưa sẵn sàng để đến vị trí này.");
  if(ok)setSelected(place);
 }
 return <aside className="ovg-map-navigation panel" aria-label="Tìm địa điểm trên địa cầu">
  <header>
   <strong>Địa điểm trên địa cầu</strong>
   <button type="button" aria-label="Đóng tìm địa điểm trên địa cầu" onClick={close}>✕</button>
  </header>
  <div className="ovg-navigation">
   <Address client={client} label="Tìm địa chỉ, địa danh" value={text} setValue={setText} point={point}
    setPoint={next=>{setPoint(next);setSelected(null);setStatus("")}} center={center} onChoose={focus}/>
   <button type="button" disabled={!point} onClick={()=>point&&focus(selected??manualPlace(point,text))}>Bay đến vị trí</button>
   {selected&&<small>{selected.source}</small>}
   {point&&<PlaceOutput key={point.join(",")+text} place={selected??manualPlace(point,text)} importLayer={importLayer}/>}
   <NavigationBookmarks key={bookmarkScopeKey(scope)} client={client} scope={scope}
    place={point?(selected??manualPlace(point,text)):null} onChoose={place=>{setText(place.label);setPoint(place.point);focus(place)}}/>
   {status&&<small role="status">{status}</small>}
   <small>© OpenStreetMap contributors</small>
  </div>
 </aside>;
}
export function NavigationPanel({client,scope,center,fly,showRoute,clearRoute,showAreas,initial,importLayer}:Props){
 const [mode,setMode]=useState<"place"|"route">(initial?.from||initial?.to||initial?.via?"route":"place");
 const [term,setTerm]=useState(initial?.reverse?.join(", ")??"");
 const [place,setPlace]=useState<Point|null>(initial?.reverse??null);
 const [selectedPlace,setSelectedPlace]=useState<Place|null>(null);
 const [fromText,setFromText]=useState(initial?.from?.join(", ")??"");
 const [toText,setToText]=useState(initial?.to?.join(", ")??"");
 const [from,setFrom]=useState<Point|null>(initial?.from??null);
 const [to,setTo]=useState<Point|null>(initial?.to??null);
 const [profile,setProfile]=useState("auto");
 const [waypoints,setWaypoints]=useState<Waypoint[]>([]);
 const [result,setResult]=useState<RoutePreview|null>(null);
 const [matrix,setMatrix]=useState<MatrixResult|null>(null);
 const [isochrone,setIsochrone]=useState<IsochroneResult|null>(null);
 const [intervals,setIntervals]=useState("10, 20");
 const [reverse,setReverse]=useState<Places|null>(null);
 const [error,setError]=useState(""),[busy,setBusy]=useState(false),[locating,setLocating]=useState(false);
 const alive=useRef(true),locationRequest=useRef(0),request=useRef<AbortController|null>(null);
 const nextWaypointId=useRef(0);
 const appliedVia=useRef<NavigationIntent|undefined>(undefined);
 useEffect(()=>{
  alive.current=true;
  return ()=>{alive.current=false;request.current?.abort()};
 },[]);

 function locate(){
  if(!navigator.geolocation){setError("Thiết bị không hỗ trợ định vị.");return}
  const sequence=++locationRequest.current;
  setLocating(true);
  setError("");
  navigator.geolocation.getCurrentPosition(pos=>{
   if(!alive.current||sequence!==locationRequest.current)return;
   const point:Point=[pos.coords.longitude,pos.coords.latitude];
   setLocating(false);
   if(!validPoint(point)){setError("Vị trí không hợp lệ.");return}
   changeRoute();
   setFrom(point);
   setFromText("Vị trí của tôi");
  },()=>{
   if(alive.current&&sequence===locationRequest.current){
    setLocating(false);
    setError("Không lấy được vị trí. Hãy cấp quyền hoặc chọn trên bản đồ.");
   }
  },{enableHighAccuracy:true,timeout:10000,maximumAge:30000});
 }

 function startRequest(){
  request.current?.abort();
  const controller=new AbortController();
  request.current=controller;
  setBusy(true);
  setError("");
  return controller;
 }
 function cancelRequest(){
  request.current?.abort();
  request.current=null;
  setBusy(false);
 }
 function changeRoute(){
  locationRequest.current++;
  setLocating(false);
  cancelRequest();
  setResult(null);
  setMatrix(null);
  setIsochrone(null);
  showAreas(null);
  setError("");
  clearRoute();
 }
 function changeMode(next:"place"|"route"){
  if(next!==mode)changeRoute();
  setError("");
  setMode(next);
 }
 function addWaypoint(point:Point|null){
  if(waypoints.length>=maxWaypoints){setError("Chỉ có thể thêm tối đa 8 điểm dừng.");return}
  const waypoint={id:++nextWaypointId.current,text:point?.join(", ")??"",point};
  changeRoute();
  setWaypoints(current=>[...current,waypoint]);
 }
 function updateWaypoint(id:number,patch:Partial<Pick<Waypoint,"text"|"point">>){
  setWaypoints(current=>current.map(waypoint=>waypoint.id===id?{...waypoint,...patch}:waypoint));
 }
 function moveWaypoint(index:number,offset:-1|1){
  const next=[...waypoints];
  const waypoint=next[index],other=next[index+offset];
  if(!waypoint||!other)return;
  next[index]=other;
  next[index+offset]=waypoint;
  changeRoute();
  setWaypoints(next);
 }
 function pasteWaypoints(index:number,value:string){
  const segments=value.split(";");
  if(segments.length<2)return false;
  const points=segments.map(parsePoint).filter((point):point is Point=>point!==null);
  if(points.length!==segments.length)return false;
  if(waypoints.length-1+points.length>maxWaypoints){
   setError("Chỉ có thể thêm tối đa 8 điểm dừng.");
   return true;
  }
  const replacement=points.map((point,position)=>({
   id:position===0?waypoints[index]!.id:++nextWaypointId.current,text:point.join(", "),point,
  }));
  changeRoute();
  setWaypoints([...waypoints.slice(0,index),...replacement,...waypoints.slice(index+1)]);
  return true;
 }
 function choosePlace(selected:Place){
  cancelRequest();
  setPlace(selected.point);
  setTerm(selected.label);
  setSelectedPlace(selected);
  setReverse(null);
  setError("");
  fly(selected);
 }

 async function lookup(point:Point){
  const controller=startRequest();
  setReverse(null);
  try{
   const query=new URLSearchParams({lon:String(point[0]),lat:String(point[1])});
   const response=await client.request<Places>("/geocode/reverse?"+query,{signal:controller.signal});
   if(!controller.signal.aborted)setReverse(response);
  }catch{
   if(!controller.signal.aborted)setError("Không thể tra cứu địa chỉ tại điểm này.");
  }finally{
   if(!controller.signal.aborted)setBusy(false);
  }
 }
 useEffect(()=>{
  if(initial?.reverse){
   const point=initial.reverse;
   changeMode("place");
   choosePlace(manualPlace(point,""));
   void lookup(point);
  }else if(initial?.via){
   if(appliedVia.current===initial)return;
   appliedVia.current=initial;
   changeMode("route");
   addWaypoint(initial.via);
  }else if(initial?.from||initial?.to){
   changeMode("route");
   changeRoute();
   if(initial.from){setFrom(initial.from);setFromText(initial.from.join(", "))}
   if(initial.to){setTo(initial.to);setToText(initial.to.join(", "))}
  }
 },[initial]);

 async function calculate(withAlternatives=false){
  const stops=waypoints.map(waypoint=>waypoint.point).filter((point):point is Point=>point!==null);
  if(!from||!to||busy||stops.length!==waypoints.length)return;
  if(withAlternatives&&(stops.length||!result?.response.alternatives_supported||result.checkedAlternatives||result.choices.length>1))return;
  const controller=startRequest();
  if(!withAlternatives){setResult(null);clearRoute()}
  const query=new URLSearchParams({
   from_lon:String(from[0]),from_lat:String(from[1]),to_lon:String(to[0]),to_lat:String(to[1]),profile,
  });
  if(stops.length)query.set("via",stops.map(point=>point.join(",")).join(";"));
  if(withAlternatives)query.set("alternatives","2");
  try{
   const response=await client.request<RouteResult>("/routing/route?"+query,{signal:controller.signal,cache:"no-store"});
   if(controller.signal.aborted)return;
   const choices=routeChoices(response);
   setResult({response,choices,active:0,profile,stops,checkedAlternatives:withAlternatives});
   showRoute(choices[0]!.points,stops);
  }catch{
   if(!controller.signal.aborted)setError(withAlternatives
    ?"Không thể tải tuyến thay thế. Bạn vẫn có thể dùng tuyến đang xem."
    :"Không tìm được tuyến đường hoặc dịch vụ chỉ đường chưa sẵn sàng.");
  }finally{
   if(!controller.signal.aborted)setBusy(false);
  }
 }
 function selectRoute(index:number){
  const choice=result?.choices[index];
  if(!result||!choice)return;
  setResult({...result,active:index});
  showRoute(choice.points,result.stops);
 }
 const completeRoute=!!from&&!!to&&waypoints.every(waypoint=>!!waypoint.point);
 const minutes=contourMinutes(intervals);
 async function analyze(kind:"matrix"|"isochrone"|"optimize"){
  if(busy||!from||kind==="isochrone"&&!minutes.length||kind!=="isochrone"&&(!completeRoute||!to))return;
  const controller=startRequest();
  const options={signal:controller.signal,cache:"no-store" as const};
  const query=new URLSearchParams({profile});
  try{
   if(kind==="isochrone"){
    query.set("lon",String(from[0]));
    query.set("lat",String(from[1]));
    query.set("minutes",minutes.join(","));
    const response=await client.request<IsochroneResult>("/routing/isochrone?"+query,options);
    if(controller.signal.aborted)return;
    if(!areasMatch(response,minutes))throw Error("Vùng tiếp cận không hợp lệ.");
    setIsochrone(response);
    showAreas(response.areas,from);
   }else{
    const itinerary=[from,...waypoints.map(waypoint=>waypoint.point!),to!];
    const coordinates=locationList(itinerary);
    if(kind==="matrix"){
     query.set("sources",coordinates);
     query.set("targets",coordinates);
     const response=await client.request<MatrixResult>("/routing/matrix?"+query,options);
     if(controller.signal.aborted)return;
     if(!matrixMatches(response,itinerary.length))throw Error("Ma trận không hợp lệ.");
     setMatrix(response);
    }else{
     query.set("locations",coordinates);
     const response=await client.request<OptimizedRoute>("/routing/optimize?"+query,options);
     if(controller.signal.aborted)return;
     const reordered=optimizedStopOrder(response,itinerary.length).map(index=>waypoints[index]!);
     const choices=routeChoices(response),stops=reordered.map(waypoint=>waypoint.point!);
     setWaypoints(reordered);
     setMatrix(null);
     setResult({response,choices,active:0,profile,stops,checkedAlternatives:false,optimized:true});
     showRoute(choices[0]!.points,stops);
    }
   }
  }catch{
   if(!controller.signal.aborted)setError("Không thể phân tích mạng với các điểm đã chọn. Kiểm tra điểm hoặc thử lại khi Valhalla sẵn sàng.");
  }finally{
   if(!controller.signal.aborted)setBusy(false);
  }
 }
 const matrixLabels=["A",...waypoints.map((_,index)=>String(index+1)),"B"];
 const currentPlace=place?(selectedPlace??manualPlace(place,term)):null;
 const chosen=result?.choices[result.active];
 return <section className="ovg-navigation">
  <div className="live-actions">
   <button type="button" aria-pressed={mode==="place"} onClick={()=>changeMode("place")}>Địa điểm</button>
   <button type="button" aria-pressed={mode==="route"} onClick={()=>changeMode("route")}>Chỉ đường</button>
  </div>
  {mode==="place"?<>
   <Address client={client} label="Tìm địa chỉ, địa danh" value={term} setValue={setTerm} point={place}
    setPoint={point=>{cancelRequest();setError("");setPlace(point);setSelectedPlace(null);setReverse(null)}} center={center} onChoose={choosePlace}/>
   <div className="live-actions">
    <button type="button" disabled={!currentPlace} onClick={()=>currentPlace&&fly(currentPlace)}>Bay đến vị trí</button>
    <button type="button" disabled={!place||busy} onClick={()=>place&&void lookup(place)}>Vị trí này là đâu?</button>
    <button type="button" disabled={!place} onClick={()=>{changeMode("route");setTo(place);setToText(term)}}>Chỉ đường đến đây</button>
   </div>
   {reverse?.items.filter(item=>validPoint(item.point)).map((item,index)=>
    <button key={index} type="button" className="live-search-result"
     onClick={()=>choosePlace({...item,attribution:reverse.attribution||osmAttribution})}>{item.label}</button>)}
   {currentPlace&&<PlaceOutput key={currentPlace.point.join(",")+currentPlace.label} place={currentPlace} importLayer={importLayer}/>}
   <NavigationBookmarks key={bookmarkScopeKey(scope)} client={client} scope={scope} place={currentPlace} onChoose={choosePlace}/>
  </>:<>
   <Address client={client} label="A · Điểm xuất phát" value={fromText} setValue={setFromText} point={from}
    setPoint={point=>{changeRoute();setFrom(point)}} center={center}/>
   <button type="button" disabled={locating} onClick={locate}>{locating?"Đang định vị…":"Dùng vị trí của tôi"}</button>
   <button type="button" onClick={()=>{changeRoute();setFrom(to);setFromText(toText);setTo(from);setToText(fromText);setWaypoints(current=>[...current].reverse())}}>Đảo chiều A ↔ B</button>
   <fieldset className="ovg-route-stops">
    <legend>Điểm dừng ({waypoints.length}/{maxWaypoints})</legend>
    <button type="button" disabled={waypoints.length>=maxWaypoints} onClick={()=>addWaypoint(null)}>Thêm điểm dừng</button>
    {waypoints.map((waypoint,index)=>{
     const label="Điểm dừng "+(index+1);
     return <div key={waypoint.id} className="ovg-route-stop">
      <Address client={client} label={label} value={waypoint.text} center={center} point={waypoint.point}
       setValue={text=>updateWaypoint(waypoint.id,{text})}
       setPoint={point=>{changeRoute();updateWaypoint(waypoint.id,{point})}}
       onPaste={text=>pasteWaypoints(index,text)}/>
      <div className="live-actions">
       <button type="button" disabled={index===0} aria-label={"Đưa "+label.toLowerCase()+" lên"} onClick={()=>moveWaypoint(index,-1)}>↑</button>
       <button type="button" disabled={index===waypoints.length-1} aria-label={"Đưa "+label.toLowerCase()+" xuống"} onClick={()=>moveWaypoint(index,1)}>↓</button>
       <button type="button" aria-label={"Xóa "+label.toLowerCase()}
        onClick={()=>{changeRoute();setWaypoints(current=>current.filter(item=>item.id!==waypoint.id))}}>Xóa</button>
      </div>
     </div>;
    })}
   </fieldset>
   <Address client={client} label="B · Điểm đến" value={toText} setValue={setToText} point={to}
    setPoint={point=>{changeRoute();setTo(point)}} center={center}/>
   <small>Nhấp chuột phải trên bản đồ để đặt điểm A, B hoặc thêm điểm dừng.</small>
   <label>Phương tiện<select value={profile} onChange={event=>{changeRoute();setProfile(event.target.value)}}>
    {[["auto","Ô tô"],["motorcycle","Xe mô tô"],["motor_scooter","Xe tay ga"],["pedestrian","Đi bộ"],["bicycle","Xe đạp"],["truck","Xe tải"]]
     .map(([value,label])=><option key={value} value={value}>{label}</option>)}
   </select></label>
   <div className="live-actions">
    <button type="button" className="primary" disabled={!completeRoute||busy} onClick={()=>void calculate()}>Tìm đường</button>
    <button type="button" onClick={changeRoute}>Xóa tuyến</button>
   </div>
   {chosen&&result&&<>
    {result.optimized&&<small role="status">Đã sắp xếp điểm dừng theo tuyến tối ưu.</small>}
    <strong>{routeSummary(chosen.trip)}</strong>
    {result.response.alternatives_supported===true&&!result.stops.length&&<button type="button"
     aria-disabled={busy||result.checkedAlternatives||result.choices.length>1} onClick={()=>void calculate(true)}>Tìm tuyến thay thế</button>}
    {result.choices.length>1?<label>Tuyến đường<select value={result.active} onChange={event=>selectRoute(Number(event.target.value))}>
     {result.choices.map((choice,index)=><option key={index} value={index}>
      {index===0?"Tuyến chính":"Tuyến thay thế "+index} · {routeSummary(choice.trip)}
     </option>)}
    </select></label>:result.checkedAlternatives&&<small role="status">Nhà cung cấp không trả về tuyến thay thế.</small>}
    <OutputActions label="tuyến" file={()=>navigationFile(routeGeoJson(chosen,result.response,result.profile),"openvietgis-route.geojson")} importLayer={importLayer}/>
    <RouteInstructions trip={chosen.trip}/>
   </>}
   <details className="ovg-network-analysis">
    <summary>Phân tích mạng</summary>
    <div className="live-actions">
     <button type="button" disabled={!completeRoute||busy} onClick={()=>void analyze("matrix")}>Tính ma trận hành trình</button>
     <button type="button" disabled={!completeRoute||busy||waypoints.length<2} onClick={()=>void analyze("optimize")}>Tối ưu thứ tự điểm dừng</button>
    </div>
    {matrix&&<div className="ovg-route-matrix" role="region" aria-label="Ma trận hành trình" tabIndex={0}>
     <table>
      <caption>Thời gian (phút) và quãng đường (km) theo chiều đi</caption>
      <thead><tr><th scope="col">Từ / đến</th>{matrixLabels.map(label=><th scope="col" key={label}>{label}</th>)}</tr></thead>
      <tbody>{matrix.durations_s.map((row,i)=><tr key={i}><th scope="row">{matrixLabels[i]}</th>{row.map((duration,j)=>{
       const distance=matrix.distances_km[i]![j];
       return <td key={j}>{duration===null||distance==null?"Không có tuyến":`${(duration/60).toLocaleString("vi-VN",{maximumFractionDigits:1})} phút · ${distance.toLocaleString("vi-VN",{maximumFractionDigits:2})} km`}</td>;
      })}</tr>)}</tbody>
     </table>
    </div>}
    <label>Mốc thời gian từ A (phút)
     <input value={intervals} onChange={event=>{cancelRequest();setError("");setIntervals(event.target.value);setIsochrone(null);showAreas(null)}} maxLength={24}
      aria-describedby="ovg-isochrone-hint"/>
    </label>
    <small id="ovg-isochrone-hint">Tối đa 4 mốc từ 1 đến 60, cách nhau bằng dấu phẩy.</small>
    <button type="button" disabled={!from||busy||!minutes.length} onClick={()=>void analyze("isochrone")}>Vẽ vùng tiếp cận từ A</button>
    {isochrone&&<>{isochrone.areas.features.length?<><p role="status">Mốc trên bản đồ · {[...new Set(isochrone.areas.features.map(feature=>feature.properties.minutes))].sort((a,b)=>a-b).join(", ")} phút</p>
     <OutputActions label="vùng tiếp cận" file={()=>navigationFile({...isochrone.areas,features:isochrone.areas.features.map(feature=>({
      ...feature,properties:{...feature.properties,source:isochrone.source,attribution:isochrone.attribution,profile},
     }))},"openvietgis-isochrone.geojson")}/></>:<p role="status">Không tìm được vùng tiếp cận tại điểm A.</p>}</>}
   </details>
  </>}
  {busy&&<p role="status">Đang xử lý…</p>}
  {error&&<p className="error" role="alert">{error}</p>}
  <small>Powered by Geoapify (khi sử dụng) · {osmAttribution} · Dữ liệu có thể chưa đầy đủ; không có giao thông thời gian thực.</small>
 </section>;
}
