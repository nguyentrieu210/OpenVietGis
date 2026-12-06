import {useEffect,useRef,useState} from "react";
import {unifiedAssets,type UnifiedAsset} from "../platform/desktop";
const n=(v:number)=>v.toLocaleString("vi-VN");
/** Desktop-only PMF ground classification: DTM GeoTIFF and classified LAS 1.2 through native save dialogs. */
export function PointGroundPanel({handle,revision,asset}:{handle:string;revision:string;asset:UnifiedAsset}){
 const [gsd,setGsd]=useState("1"),[tolerance,setTolerance]=useState("0.3"),[object,setObject]=useState("20"),[dtm,setDtm]=useState(true),[las,setLas]=useState(true);
 const [busy,setBusy]=useState(false),[status,setStatus]=useState(""),run=useRef<AbortController|null>(null);
 useEffect(()=>()=>run.current?.abort(),[]);
 const start=async()=>{
  const controller=new AbortController();run.current=controller;setBusy(true);setStatus("Đang phân loại: đọc toàn bộ đám mây hai lượt…");
  try{
   const r=await unifiedAssets.pointGround(handle,asset.id,revision,{gsd:Number(gsd),tolerance:Number(tolerance),object:Number(object),dtm,las},controller.signal);
   setStatus(r?`${n(r.points)} điểm · lưới ${r.width}×${r.height} ô: ${n(r.accepted)} ô mặt đất, ${n(r.rejected)} ô bị loại, ${n(r.unsupported)} ô thiếu điểm lân cận`+(r.ground===null?"":` · ${n(r.ground)} điểm lớp 2`)+" · đã lưu.":"Đã hủy chọn tệp.");
  }catch(e){setStatus(String(e))}finally{if(run.current===controller){run.current=null;setBusy(false)}}
 };
 return <fieldset><legend>Phân loại mặt đất (PMF) · DTM / LAS</legend>
  <label>Kích thước ô (m)<input type="number" min={0.1} max={100} step={0.1} value={gsd} disabled={busy} onChange={e=>setGsd(e.target.value)}/></label>
  <label>Dung sai mặt đất (m)<input type="number" min={0.01} max={10} step={0.05} value={tolerance} disabled={busy} onChange={e=>setTolerance(e.target.value)}/></label>
  <label>Công trình lớn nhất (m)<input type="number" min={0.1} max={2000} step={1} value={object} disabled={busy} onChange={e=>setObject(e.target.value)}/></label>
  <label><input type="checkbox" checked={dtm} disabled={busy} onChange={e=>setDtm(e.target.checked)}/> DTM GeoTIFF</label>
  <label><input type="checkbox" checked={las} disabled={busy} onChange={e=>setLas(e.target.checked)}/> LAS 1.2 đã phân loại</label>
  <button type="button" disabled={busy||(!dtm&&!las)} onClick={()=>void start()}>Chạy</button>{busy&&<button type="button" onClick={()=>run.current?.abort()}>Hủy</button>}
  <small>CRS nguồn EPSG:{asset.epsg??"?"} phải là mét (WGS84 UTM hoặc VN-2000). Mặt đất → lớp 2; điểm 0–2 còn lại → lớp 1; nhiễu 7/18 và lớp khác giữ nguyên. Không nội suy: ô thiếu điểm để trống. Tối đa 50 triệu điểm, 4 triệu ô.</small>
  <p role="status">{status}</p>
 </fieldset>;
}
