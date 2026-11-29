import {useEffect,useState} from "react";
import {desktop,type PhotoCamera,type PhotoSparseReceipt} from "./transport";
type Mark={id:string;role:"control"|"checkpoint";target:[number,number,number];sigma_m:number;images:{view_id:number;pixel:[number,number];sigma_px:number}[]};
export default function PhotoGcpEditor({handle,sparse}:{handle:string;sparse:PhotoSparseReceipt}){
 const [cameras,setCameras]=useState<PhotoCamera[]>([]),[view,setView]=useState(0),[url,setUrl]=useState(""),[error,setError]=useState("");
 const [marks,setMarks]=useState<Mark[]>([]),[selected,setSelected]=useState(0),[epsg,setEpsg]=useState("32648"),[datum,setDatum]=useState("");
 const [threshold,setThreshold]=useState("0.1");
 useEffect(()=>{let live=true;desktop.photoCameras(handle,sparse.job_id).then(v=>{if(live){setCameras(v);setView(v[0]?.id??0)}}).catch(e=>{if(live)setError(String(e))});return()=>{live=false}},[handle,sparse.job_id]);
 useEffect(()=>{let live=true;let object="";setUrl("");if(view)desktop.photoCameraImage(handle,sparse.job_id,view).then(b=>{if(live){object=URL.createObjectURL(new Blob([new Uint8Array(b)],{type:"image/jpeg"}));setUrl(object)}}).catch(e=>{if(live)setError(String(e))});return()=>{live=false;if(object)URL.revokeObjectURL(object)}},[handle,sparse.job_id,view]);
 const camera=cameras.find(v=>v.id===view),mark=marks[selected],obs=mark?.images.find(v=>v.view_id===view);
 const update=(patch:Partial<Mark>)=>setMarks(v=>v.map((m,i)=>i===selected?{...m,...patch}:m));
 const save=()=>{
  const t=Number(threshold),code=Number(epsg);
  if(!Number.isInteger(code)||!((code>=32601&&code<=32660)||(code>=32701&&code<=32760))||!datum.trim()||!Number.isFinite(t)||t<=0||t>10||marks.filter(m=>m.role==="control").length<3||marks.filter(m=>m.role==="checkpoint").length<3||new Set(marks.map(m=>m.id)).size!==marks.length||marks.some(m=>!m.id.trim()||m.images.length<3||!m.target.every(Number.isFinite)||!Number.isFinite(m.sigma_m)||m.sigma_m<=0)){setError("Cần EPSG UTM, datum, ít nhất 3 GCP và 3 checkpoint; mỗi điểm có 3 ảnh trở lên và sai số hợp lệ.");return;}
  const json={version:1,model_sha256:sparse.model_sha256,epsg:code,vertical_datum:datum,max_control_residual_m:t,max_xy_rmse_m:t,max_z_rmse_m:t,max_check_3d_m:t,marks};
  const object=URL.createObjectURL(new Blob([JSON.stringify(json,null,2)],{type:"application/json"}));const a=document.createElement("a");a.href=object;a.download="gcp-"+sparse.job_id.slice(0,8)+".json";a.click();setTimeout(()=>URL.revokeObjectURL(object),1000);
 };
 return <details><summary>Đánh dấu GCP trên ảnh đã khử méo</summary>
 <p>Nhập tọa độ khảo sát thật (E,N,Z) và datum. Click cùng một điểm trên ít nhất ba ảnh, sau đó xuất JSON để nhập ở bước kiểm tra GCP. Không dùng tọa độ ước đoán.</p>
 <label>EPSG <input value={epsg} onChange={e=>setEpsg(e.target.value)}/></label> <label>Datum cao độ <input value={datum} onChange={e=>setDatum(e.target.value)}/></label>
 <label>Ngưỡng kiểm tra (m) <input type="number" min="0.001" step="0.01" value={threshold} onChange={e=>setThreshold(e.target.value)}/></label>
 <button disabled={marks.length>=512} onClick={()=>{setSelected(marks.length);setMarks(v=>[...v,{id:"P"+(v.length+1),role:"control",target:[NaN,NaN,NaN],sigma_m:0.03,images:[]}])}}>Thêm điểm</button>
 <select value={selected} onChange={e=>setSelected(Number(e.target.value))}>{marks.map((m,i)=><option key={i} value={i}>{m.id} · {m.images.length} ảnh</option>)}</select>
 {mark&&<div><label>ID <input value={mark.id} onChange={e=>update({id:e.target.value})}/></label><label>Vai trò <select value={mark.role} onChange={e=>update({role:e.target.value as Mark["role"]})}><option value="control">Khống chế</option><option value="checkpoint">Kiểm tra độc lập</option></select></label>
 {(["E","N","Z"] as const).map((k,i)=><label key={k}>{k} <input type="number" step="any" value={Number.isFinite(mark.target[i])?mark.target[i]:""} onChange={e=>{const t=[...mark.target] as Mark["target"];t[i]=e.target.value===""?NaN:Number(e.target.value);update({target:t})}}/></label>)}
 <label>Sigma (m) <input type="number" step="0.01" value={mark.sigma_m} onChange={e=>update({sigma_m:Number(e.target.value)})}/></label>
 <button onClick={()=>{setMarks(v=>v.filter((_,i)=>i!==selected));setSelected(0)}}>Xóa điểm</button>
 </div>}
 <label>Ảnh <select value={view} onChange={e=>setView(Number(e.target.value))}>{cameras.map(c=><option key={c.id} value={c.id}>{c.id} · {c.name}</option>)}</select></label>
 {url&&camera&&<div style={{position:"relative",display:"inline-block",maxWidth:"100%"}}><img src={url} alt="Ảnh đã khử méo" style={{display:"block",maxWidth:"100%",cursor:mark?"crosshair":"default"}} onClick={e=>{if(!mark)return;const r=e.currentTarget.getBoundingClientRect();if(!r.width||!r.height)return;const x=Math.max(0,Math.min(camera.width-1,(e.clientX-r.left)*camera.width/r.width));const y=Math.max(0,Math.min(camera.height-1,(e.clientY-r.top)*camera.height/r.height));update({images:[...mark.images.filter(v=>v.view_id!==view),{view_id:view,pixel:[x,y],sigma_px:1}]})}}/>{obs&&<span style={{position:"absolute",left:(obs.pixel[0]/camera.width*100)+"%",top:(obs.pixel[1]/camera.height*100)+"%",transform:"translate(-50%,-50%)",color:"#f43f5e",fontSize:24,pointerEvents:"none"}}>+</span>}</div>}
 <button disabled={!marks.length} onClick={save}>Xuất JSON GCP</button>{error&&<p role="alert">{error}</p>}</details>;
}
