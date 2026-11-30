import {useEffect,useRef,useState} from "react";
import type {ApiClient} from "@openvietgis/client-sdk";
import {parsePoint,validPoint,type Place,type Places,type Point,type RouteResult} from "./navigation";
import {downloadNavigationFile,navigationFile,osmAttribution,placeGeoJson,routeGeoJson,routeGeometry} from "./navigation-output";
import "./navigation.css";
type ImportNavigation=(file:File)=>void;
type Props={client:ApiClient;center:()=>Point|null;fly:(place:Place)=>void;showRoute:(points:Point[])=>void;clearRoute:()=>void;initial?:{from?:Point;to?:Point;reverse?:Point};importLayer?:ImportNavigation|undefined};
type AddressProps={
  client:ApiClient;
  label:string;
  value:string;
  setValue:(value:string)=>void;
  point:Point|null;
  setPoint:(point:Point|null)=>void;
  center:()=>Point|null;
  onChoose?:(place:Place)=>void;
};

function Address({client,label,value,setValue,point,setPoint,center,onChoose}:AddressProps){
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
export function GlobePlaceSearch({client,center,focusPlace,close,importLayer}:{
 client: ApiClient;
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
   {status&&<small role="status">{status}</small>}
   <small>© OpenStreetMap contributors</small>
  </div>
 </aside>;
}
export function NavigationPanel({client,center,fly,showRoute,clearRoute,initial,importLayer}:Props){
 const [mode,setMode]=useState<"place"|"route">(initial?.from||initial?.to?"route":"place");
 const [term,setTerm]=useState(initial?.reverse?.join(", ")??"");
 const [place,setPlace]=useState<Point|null>(initial?.reverse??null);
 const [selectedPlace,setSelectedPlace]=useState<Place|null>(null);
 const [fromText,setFromText]=useState(initial?.from?.join(", ")??"");
 const [toText,setToText]=useState(initial?.to?.join(", ")??"");
 const [from,setFrom]=useState<Point|null>(initial?.from??null);
 const [to,setTo]=useState<Point|null>(initial?.to??null);
 const [profile,setProfile]=useState("auto"),[via,setVia]=useState("");
 const [result,setResult]=useState<{response:RouteResult;points:Point[];profile:string}|null>(null);
 const [reverse,setReverse]=useState<Places|null>(null);
 const [error,setError]=useState(""),[busy,setBusy]=useState(false),[locating,setLocating]=useState(false);
 const alive=useRef(true),locationRequest=useRef(0),request=useRef<AbortController|null>(null);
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
  setError("");
  clearRoute();
 }
 function changeMode(next:"place"|"route"){
  if(next!==mode)changeRoute();
  setError("");
  setMode(next);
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
  }else if(initial?.from||initial?.to){
   changeMode("route");
   changeRoute();
   if(initial.from){setFrom(initial.from);setFromText(initial.from.join(", "))}
   if(initial.to){setTo(initial.to);setToText(initial.to.join(", "))}
  }
 },[initial]);

 async function calculate(){
  if(!from||!to)return;
  const controller=startRequest();
  setResult(null);
  clearRoute();
  const query=new URLSearchParams({
   from_lon:String(from[0]),from_lat:String(from[1]),to_lon:String(to[0]),to_lat:String(to[1]),profile,
  });
  if(via.trim())query.set("via",via.trim().split(";").map(value=>value.split(",").map(part=>part.trim()).join(",")).join(";"));
  try{
   const response=await client.request<RouteResult>("/routing/route?"+query,{signal:controller.signal,cache:"no-store"});
   if(controller.signal.aborted)return;
   const points=routeGeometry(response);
   setResult({response,points,profile});
   showRoute(points);
  }catch{
   if(!controller.signal.aborted)setError("Không tìm được tuyến đường hoặc dịch vụ chỉ đường chưa sẵn sàng.");
  }finally{
   if(!controller.signal.aborted)setBusy(false);
  }
 }
 const currentPlace=place?(selectedPlace??manualPlace(place,term)):null;
 const trip=result?.response.route.trip;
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
  </>:<>
   <Address client={client} label="A · Điểm xuất phát" value={fromText} setValue={setFromText} point={from}
    setPoint={point=>{changeRoute();setFrom(point)}} center={center}/>
   <button type="button" disabled={locating} onClick={locate}>{locating?"Đang định vị…":"Dùng vị trí của tôi"}</button>
   <button type="button" onClick={()=>{changeRoute();setFrom(to);setFromText(toText);setTo(from);setToText(fromText)}}>Đảo chiều A ↔ B</button>
   <Address client={client} label="B · Điểm đến" value={toText} setValue={setToText} point={to}
    setPoint={point=>{changeRoute();setTo(point)}} center={center}/>
   <small>Nhấp chuột phải trên bản đồ để đặt điểm A hoặc B.</small>
   <label>Điểm dừng (kinh độ,vĩ độ; tối đa 8 điểm)<input value={via} maxLength={512} placeholder="106.8,10.9;106.9,11.0"
    onChange={event=>{changeRoute();setVia(event.target.value)}}/></label>
   <label>Phương tiện<select value={profile} onChange={event=>{changeRoute();setProfile(event.target.value)}}>
    {[["auto","Ô tô"],["motorcycle","Xe máy"],["pedestrian","Đi bộ"],["bicycle","Xe đạp"],["truck","Xe tải"]]
     .map(([value,label])=><option key={value} value={value}>{label}</option>)}
   </select></label>
   <div className="live-actions">
    <button type="button" className="primary" disabled={!from||!to||busy} onClick={()=>void calculate()}>Tìm đường</button>
    <button type="button" onClick={changeRoute}>Xóa tuyến</button>
   </div>
   {trip&&result&&<>
    <strong>{trip.summary.length.toFixed(1)} km · {Math.round(trip.summary.time/60)} phút</strong>
    <OutputActions label="tuyến" file={()=>navigationFile(routeGeoJson(result.response,result.points,result.profile),"openvietgis-route.geojson")} importLayer={importLayer}/>
    <ol>{trip.legs.flatMap(leg=>Array.isArray(leg.maneuvers)?leg.maneuvers:[])
     .filter(step=>typeof step?.instruction==="string"&&Number.isFinite(step.length))
     .map((step,index)=><li key={index}>{step.instruction} · {step.length.toFixed(2)} km</li>)}</ol>
   </>}
  </>}
  {busy&&<p role="status">Đang xử lý…</p>}
  {error&&<p className="error" role="alert">{error}</p>}
  <small>Powered by Geoapify (khi sử dụng) · {osmAttribution} · Dữ liệu có thể chưa đầy đủ; không có giao thông thời gian thực.</small>
 </section>;
}
