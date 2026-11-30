import {useEffect,useRef,useState} from "react";
import type {ApiClient} from "@openvietgis/client-sdk";
import {decodeRoute,parsePoint,validPoint,type Place,type Places,type Point,type RouteResult} from "./navigation";
import "./navigation.css";
type Props={client:ApiClient;center:()=>Point|null;fly:(place:Place)=>void;showRoute:(points:Point[])=>void;clearRoute:()=>void;initial?:{from?:Point;to?:Point;reverse?:Point}};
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
          if(!controller.signal.aborted)setItems(response.items.filter(place=>validPoint(place.point)));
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
export function GlobePlaceSearch({client,center,focusPlace,close}:{
 client: ApiClient;
 center: () => Point | null;
 focusPlace: (place: Place) => boolean;
 close: () => void;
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
   <button type="button" disabled={!point} onClick={()=>point&&focus(selected??{label:text,point,source:"EPSG:4326"})}>Bay đến vị trí</button>
   {selected&&<small>{selected.source}</small>}
   {status&&<small role="status">{status}</small>}
   <small>© OpenStreetMap contributors</small>
  </div>
 </aside>;
}
export function NavigationPanel({client,center,fly,showRoute,clearRoute,initial}:Props){
 const [mode,setMode]=useState(initial?.from||initial?.to?"route":"place"),[term,setTerm]=useState(initial?.reverse?.join(", ")??""),[place,setPlace]=useState<Point|null>(initial?.reverse??null),[fromText,setFromText]=useState(initial?.from?.join(", ")??""),[toText,setToText]=useState(initial?.to?.join(", ")??""),[from,setFrom]=useState<Point|null>(initial?.from??null),[to,setTo]=useState<Point|null>(initial?.to??null),[profile,setProfile]=useState("auto"),[result,setResult]=useState<RouteResult|null>(null),[reverse,setReverse]=useState<Places|null>(null),[error,setError]=useState(""),[busy,setBusy]=useState(false);
 const [via,setVia]=useState("");
 const [locating,setLocating]=useState(false);
 const alive=useRef(true),locationRequest=useRef(0);
 useEffect(()=>{alive.current=true;return()=>{alive.current=false}},[alive]);
 function locate(){if(!navigator.geolocation){setError("Thiết bị không hỗ trợ định vị.");return}const request=++locationRequest.current;setLocating(true);setError("");navigator.geolocation.getCurrentPosition(pos=>{if(!alive.current||request!==locationRequest.current)return;const p:Point=[pos.coords.longitude,pos.coords.latitude];setLocating(false);if(!validPoint(p)){setError("Vị trí không hợp lệ.");return}changeRoute();setFrom(p);setFromText("Vị trí của tôi");},()=>{if(alive.current&&request===locationRequest.current){setLocating(false);setError("Không lấy được vị trí. Hãy cấp quyền hoặc chọn trên bản đồ.")}},{enableHighAccuracy:true,timeout:10000,maximumAge:30000})}
 const request=useRef<AbortController|null>(null);
 useEffect(()=>()=>request.current?.abort(),[]);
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
 async function lookup(p:Point){const c=startRequest();setReverse(null);try{const r=await client.request<Places>("/geocode/reverse?"+new URLSearchParams({lon:String(p[0]),lat:String(p[1])}),{signal:c.signal});if(!c.signal.aborted)setReverse(r)}catch{if(!c.signal.aborted)setError("Không thể tra cứu địa chỉ tại điểm này.")}finally{if(!c.signal.aborted)setBusy(false)}}
 useEffect(()=>{if(initial?.reverse){changeMode("place");setTerm(initial.reverse.join(", "));setPlace(initial.reverse);fly({label:initial.reverse.join(", "),point:initial.reverse,source:"OpenStreetMap"});void lookup(initial.reverse)}else if(initial?.from||initial?.to){changeMode("route");changeRoute();if(initial.from){setFrom(initial.from);setFromText(initial.from.join(", "))}if(initial.to){setTo(initial.to);setToText(initial.to.join(", "))}}},[initial]);
 async function calculate(){if(!from||!to)return;const c=startRequest();setResult(null);clearRoute();try{const r=await client.request<RouteResult>("/routing/route?"+new URLSearchParams({from_lon:String(from[0]),from_lat:String(from[1]),to_lon:String(to[0]),to_lat:String(to[1]),profile,...(via.trim()?{via:via.trim().split(";").map(v=>v.split(",").map(n=>n.trim()).join(",")).join(";")}:{})}),{signal:c.signal,cache:"no-store"});if(c.signal.aborted)return;const points=r.route.trip.legs.flatMap(l=>decodeRoute(l.shape));if(points.length<2)throw Error("empty route");setResult(r);showRoute(points)}catch{if(!c.signal.aborted)setError("Không tìm được tuyến đường hoặc dịch vụ chỉ đường chưa sẵn sàng.")}finally{if(!c.signal.aborted)setBusy(false)}}
 function exportRoute(){if(!result)return;const coordinates=result.route.trip.legs.flatMap(l=>decodeRoute(l.shape));const geojson={type:"FeatureCollection",features:[{type:"Feature",properties:{source:result.source??"OpenStreetMap / Valhalla",distance_km:result.route.trip.summary.length,duration_s:result.route.trip.summary.time,profile,attribution:result.attribution},geometry:{type:"LineString",coordinates}}]};const url=URL.createObjectURL(new Blob([JSON.stringify(geojson)],{type:"application/geo+json"}));const a=document.createElement("a");a.href=url;a.download="openvietgis-route.geojson";a.click();window.setTimeout(()=>URL.revokeObjectURL(url),1000)}
 function changeMode(m:string){
   if(m!==mode)changeRoute();
   setError("");
   setMode(m);
 }
 function changeRoute(){locationRequest.current++;setLocating(false);cancelRequest();setResult(null);clearRoute()}
 return <section className="ovg-navigation"><div className="live-actions"><button type="button" aria-pressed={mode==="place"} onClick={()=>changeMode("place")}>Địa điểm</button><button type="button" aria-pressed={mode==="route"} onClick={()=>changeMode("route")}>Chỉ đường</button></div>{mode==="place"?<><Address client={client} label="Tìm địa chỉ, địa danh" value={term} setValue={setTerm} point={place} setPoint={p=>{cancelRequest();setError("");setPlace(p);setReverse(null)}} center={center} onChoose={fly}/><div className="live-actions"><button type="button" disabled={!place} onClick={()=>place&&fly({label:term,point:place,source:"OpenStreetMap"})}>Bay đến vị trí</button><button type="button" disabled={!place||busy} onClick={()=>place&&void lookup(place)}>Vị trí này là đâu?</button><button type="button" disabled={!place} onClick={()=>{changeMode("route");setTo(place);setToText(term)}}>Chỉ đường đến đây</button></div>{reverse?.items.filter(p=>validPoint(p.point)).map((p,i)=><button key={i} type="button" className="live-search-result" onClick={()=>fly(p)}>{p.label}</button>)}</>:<><Address client={client} label="A · Điểm xuất phát" value={fromText} setValue={setFromText} point={from} setPoint={p=>{changeRoute();setFrom(p)}} center={center}/><button type="button" disabled={locating} onClick={locate}>{locating?"Đang định vị…":"Dùng vị trí của tôi"}</button><button type="button" onClick={()=>{changeRoute();setFrom(to);setFromText(toText);setTo(from);setToText(fromText)}}>Đảo chiều A ↔ B</button><Address client={client} label="B · Điểm đến" value={toText} setValue={setToText} point={to} setPoint={p=>{changeRoute();setTo(p)}} center={center}/><small>Nhấp chuột phải trên bản đồ để đặt điểm A hoặc B.</small><label>Điểm dừng (kinh độ,vĩ độ; tối đa 8 điểm)<input value={via} maxLength={512} placeholder="106.8,10.9;106.9,11.0" onChange={e=>{changeRoute();setVia(e.target.value)}}/></label><label>Phương tiện<select value={profile} onChange={e=>{changeRoute();setProfile(e.target.value)}}>{[["auto","Ô tô"],["motorcycle","Xe máy"],["pedestrian","Đi bộ"],["bicycle","Xe đạp"],["truck","Xe tải"]].map(([v,l])=><option key={v} value={v}>{l}</option>)}</select></label><div className="live-actions"><button type="button" className="primary" disabled={!from||!to||busy} onClick={()=>void calculate()}>Tìm đường</button><button type="button" onClick={changeRoute}>Xóa tuyến</button></div>{result&&<><strong>{result.route.trip.summary.length.toFixed(1)} km · {Math.round(result.route.trip.summary.time/60)} phút</strong><button type="button" onClick={exportRoute}>Xuất tuyến GeoJSON</button><ol>{result.route.trip.legs.flatMap(l=>l.maneuvers).map((m,i)=><li key={i}>{m.instruction} · {m.length.toFixed(2)} km</li>)}</ol></>}</>}{busy&&<p role="status">Đang xử lý…</p>}{error&&<p className="error" role="alert">{error}</p>}<small>Powered by Geoapify (khi sử dụng) · © OpenStreetMap contributors · Dữ liệu có thể chưa đầy đủ; không có giao thông thời gian thực.</small></section>
}
