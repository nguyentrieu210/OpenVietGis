import {useEffect,useMemo,useState} from "react";
import {asprsClass,classCounts,lineOfSight,measure,profile,profileCsv,type GeoPoint,type PointColorMode,type PointDisplay,type PointFilter,type ProfileRow,type Scene3dAnalysis,type Sight,type SketchLine} from "@openvietgis/spatial-workspace/point-analysis";
/** Shared Web/Desktop 3D survey tools: ASPRS legend and filters, 3D measurement, profile, line of sight, sun. */
type Tool="distance"|"area"|"profile"|"sight";
const metres=(v:number)=>v.toLocaleString("vi-VN",{maximumFractionDigits:3})+" m";
const bounds=(lo:string,hi:string,min:number,max:number):[number,number]|undefined=>lo.trim()||hi.trim()?[lo.trim()?Number(lo):min,hi.trim()?Number(hi):max]:undefined;
const localTime=(d:Date)=>new Date(d.getTime()-d.getTimezoneOffset()*60000).toISOString().slice(0,16);
const errorText=(e:unknown)=>e instanceof Error?e.message:String(e);
function ProfileChart({rows,length}:{rows:readonly ProfileRow[];length:number}){
 const W=360,H=160,L=4,B=18;let lo=Infinity,hi=-Infinity;for(const r of rows){lo=Math.min(lo,r.height);hi=Math.max(hi,r.height)}
 const span=hi>lo?hi-lo:1,step=Math.max(1,Math.ceil(rows.length/6000)),paths=new Map<number,string>();
 // Thin square marks grouped per class keep the SVG at one path per ASPRS class.
 for(let i=0;i<rows.length;i+=step){const r=rows[i]!,x=L+r.station/length*(W-2*L),y=4+(1-(r.height-lo)/span)*(H-B-8);paths.set(r.classification,(paths.get(r.classification)??"")+"M"+x.toFixed(1)+" "+y.toFixed(1)+"h2v2h-2z")}
 return <svg viewBox={`0 0 ${W} ${H}`} style={{width:"100%",maxWidth:W,background:"var(--ovg-ui-surface)"}} role="img" aria-label={`Mặt cắt ${rows.length} điểm, dài ${metres(length)}, cao độ ${lo.toFixed(2)} đến ${hi.toFixed(2)} m`}>
  <line x1={L} x2={W-L} y1={H-B} y2={H-B} style={{stroke:"var(--ovg-ui-line-strong)"}} strokeWidth={1}/>
  {[...paths].map(([code,d])=><path key={code} d={d} fill={asprsClass(code).color}/>)}
  <text x={L} y={H-4} fontSize={10} fill="currentColor">0 m</text><text x={W-L} y={H-4} fontSize={10} fill="currentColor" textAnchor="end">{metres(length)}</text>
  <text x={W-L} y={12} fontSize={10} fill="currentColor" textAnchor="end">{hi.toFixed(2)} m</text><text x={W-L} y={H-B-4} fontSize={10} fill="currentColor" textAnchor="end">{lo.toFixed(2)} m</text>
 </svg>;
}
export function PointCloudTools({analysis,hasPoints}:{analysis:Scene3dAnalysis;hasPoints:boolean}){
 const [display,setDisplay]=useState<PointDisplay>(()=>analysis.pointDisplay());
 const [counts,setCounts]=useState<[number,number][]>([]),[shown,setShown]=useState(0);
 const [zLo,setZLo]=useState(""),[zHi,setZHi]=useState(""),[iLo,setILo]=useState(""),[iHi,setIHi]=useState("");
 const [tool,setTool]=useState<Tool|null>(null),[picks,setPicks]=useState<GeoPoint[]>([]),[width,setWidth]=useState("2");
 const [observer,setObserver]=useState("1.7"),[target,setTarget]=useState("0"),[sight,setSight]=useState<Sight|null>(null);
 const [sunTime,setSunTime]=useState(()=>{const d=new Date();d.setHours(10,0,0,0);return localTime(d)}),[sunOn,setSunOn]=useState(false),[message,setMessage]=useState("");
 useEffect(()=>{
  const refresh=()=>{setCounts(classCounts(analysis.allPoints()));setShown(analysis.visiblePoints().length)};refresh();setDisplay(analysis.pointDisplay());setTool(null);setPicks([]);setSight(null);setSunOn(false);
  const stop=analysis.onPointsChange(refresh);
  return()=>{stop();analysis.pickPositions(null);analysis.showSketch([]);analysis.setSun(null)};
 },[analysis]);
 const limit=tool==="profile"||tool==="sight"?2:500,full=picks.length>=limit;
 useEffect(()=>{
  if(!tool||full){analysis.pickPositions(null);return}
  analysis.pickPositions(p=>setPicks(old=>old.length<limit?[...old,p]:old));
  return()=>analysis.pickPositions(null);
 },[analysis,tool,full,limit]);
 const ends=(a:GeoPoint,b:GeoPoint):[GeoPoint,GeoPoint]=>[{...a,height:a.height+Number(observer)},{...b,height:b.height+Number(target)}];
 useEffect(()=>{
  const lines:SketchLine[]=[];
  if(tool==="sight"&&sight&&picks.length===2){const [a,b]=ends(picks[0]!,picks[1]!),o=sight.obstruction;lines.push(...(o?[{points:[a,o],color:"#16a34a"},{points:[o,b],color:"#dc2626"}]:[{points:[a,b],color:sight.visible?"#16a34a":"#9ca3af"}]))}
  else if(tool&&picks.length)lines.push({points:picks,color:"#f59e0b",closed:tool==="area"&&picks.length>2});
  try{analysis.showSketch(lines)}catch(e){setMessage(errorText(e))}
 },[analysis,tool,picks,sight]);
 const measured=useMemo(()=>{try{return tool==="distance"&&picks.length>=2?measure(picks):tool==="area"&&picks.length>=3?measure(picks,true):null}catch(e){return errorText(e)}},[tool,picks]);
 const section=useMemo(()=>{if(tool!=="profile"||picks.length<2)return null;try{return profile(analysis.visiblePoints(),picks[0]!,picks[1]!,Number(width))}catch(e){return errorText(e)}},[analysis,tool,picks,width,shown,display]);
 const start=(next:Tool)=>{setTool(tool===next?null:next);setPicks([]);setSight(null);setMessage("")};
 const apply=(next:PointDisplay)=>{try{analysis.setPointDisplay(next);setDisplay(next);setMessage("")}catch{setMessage("Kiểu hiển thị hoặc khoảng lọc không hợp lệ.")}};
 const withFilter=(hidden:readonly number[])=>{
  const filter:PointFilter={},z=bounds(zLo,zHi,-12000,100000),i=bounds(iLo,iHi,0,65535);
  if(hidden.length)filter.hidden=hidden;if(z)filter.height=z;if(i)filter.intensity=i;
  apply({colorMode:display.colorMode,pixelSize:display.pixelSize,filter});
 };
 const hidden=display.filter?.hidden??[];
 const runSight=()=>{
  if(picks.length!==2)return;
  try{const [a,b]=ends(picks[0]!,picks[1]!);setSight(lineOfSight(a,b,(lon,lat)=>analysis.sampleHeight(lon,lat)));setMessage("")}catch(e){setSight(null);setMessage(errorText(e))}
 };
 const csv=typeof section==="object"&&section?profileCsv(section.rows):"";
 const download=()=>{const url=URL.createObjectURL(new Blob([csv],{type:"text/csv;charset=utf-8"})),a=document.createElement("a");a.href=url;a.download="mat-cat.csv";a.click();setTimeout(()=>URL.revokeObjectURL(url),1000)};
 const copy=async()=>{try{await navigator.clipboard.writeText(csv);setMessage("Đã sao chép CSV mặt cắt.")}catch{setMessage("Không sao chép được CSV; hãy dùng Tải CSV.")}};
 const toggleSun=(on:boolean)=>{try{analysis.setSun(on?new Date(sunTime):null);setSunOn(on);setMessage("")}catch{setMessage("Thời điểm không hợp lệ.")}};
 return <section className="ovg-pointcloud-tools" aria-label="Phân tích điểm và 3D">
  {hasPoints&&<details open><summary>Đám mây điểm · {shown.toLocaleString("vi-VN")} điểm hiển thị</summary>
   <label>Tô màu<select value={display.colorMode} onChange={e=>apply({...display,colorMode:e.target.value as PointColorMode})}><option value="classification">Phân loại ASPRS</option><option value="height">Cao độ</option><option value="intensity">Cường độ</option><option value="rgb">RGB từ tệp</option></select></label>
   <fieldset><legend>Lớp ASPRS (bỏ chọn để ẩn)</legend>
    {[...new Set([...counts.map(([code])=>code),...hidden])].sort((a,b)=>a-b).map(code=>{const c=asprsClass(code),n=counts.find(([k])=>k===code)?.[1]??0;return <label key={code}><input type="checkbox" checked={!hidden.includes(code)} onChange={e=>withFilter(e.target.checked?hidden.filter(k=>k!==code):[...hidden,code])}/><span aria-hidden="true" style={{display:"inline-block",width:10,height:10,borderRadius:2,background:c.color,marginInline:4}}/>{code} · {c.name} · {n.toLocaleString("vi-VN")}</label>})}
   </fieldset>
   <fieldset><legend>Lọc cao độ (m) và cường độ</legend>
    <label>Cao độ từ<input type="number" inputMode="decimal" value={zLo} onChange={e=>setZLo(e.target.value)}/></label><label>đến<input type="number" inputMode="decimal" value={zHi} onChange={e=>setZHi(e.target.value)}/></label>
    <label>Cường độ từ<input type="number" min={0} max={65535} value={iLo} onChange={e=>setILo(e.target.value)}/></label><label>đến<input type="number" min={0} max={65535} value={iHi} onChange={e=>setIHi(e.target.value)}/></label>
    <button type="button" onClick={()=>withFilter(hidden)}>Áp dụng lọc</button><button type="button" onClick={()=>{setZLo("");setZHi("");setILo("");setIHi("");apply({colorMode:display.colorMode,pixelSize:display.pixelSize})}}>Bỏ lọc</button>
   </fieldset>
  </details>}
  <details><summary>Đo 3D, mặt cắt, tầm nhìn</summary>
   <div role="group" aria-label="Công cụ chọn điểm">
    <button type="button" aria-pressed={tool==="distance"} onClick={()=>start("distance")}>Khoảng cách / tuyến</button>
    <button type="button" aria-pressed={tool==="area"} onClick={()=>start("area")}>Diện tích</button>
    {hasPoints&&<button type="button" aria-pressed={tool==="profile"} onClick={()=>start("profile")}>Mặt cắt</button>}
    <button type="button" aria-pressed={tool==="sight"} onClick={()=>start("sight")}>Tầm nhìn</button>
    {tool&&<button type="button" onClick={()=>{setPicks([]);setSight(null)}}>Chọn lại</button>}
   </div>
   {tool&&<small>{full?"Đã đủ điểm.":"Nhấp vào điểm, mô hình hoặc địa hình để chọn"+(limit===2?" điểm "+(picks.length?"B":"A"):" đỉnh")+"."} Đã chọn {picks.length}.</small>}
   {typeof measured==="string"&&<p role="alert">{measured}</p>}
   {measured&&typeof measured==="object"&&<dl>
    {measured.segments.length===1&&<><dt>Khoảng cách nghiêng</dt><dd>{metres(measured.slope)}</dd><dt>Khoảng cách ngang</dt><dd>{metres(measured.horizontal)}</dd><dt>Chênh cao ΔH</dt><dd>{metres(measured.dh)}</dd></>}
    {measured.segments.length>1&&measured.area===undefined&&<><dt>Chiều dài tuyến (nghiêng)</dt><dd>{metres(measured.slope)}</dd><dt>Chiều dài tuyến (ngang)</dt><dd>{metres(measured.horizontal)}</dd><dt>ΔH đầu–cuối</dt><dd>{metres(measured.dh)}</dd></>}
    {measured.area!==undefined&&<><dt>Diện tích ngang</dt><dd>{measured.area.toLocaleString("vi-VN",{maximumFractionDigits:2})} m²</dd><dt>Chu vi ngang</dt><dd>{metres(measured.perimeter??0)}</dd></>}
   </dl>}
   {tool==="profile"&&<><label>Bề rộng hành lang (m)<input type="number" min={0.1} max={1000} step={0.1} value={width} onChange={e=>setWidth(e.target.value)}/></label>
    {typeof section==="string"&&<p role="alert">{section}</p>}
    {section&&typeof section==="object"&&<>{section.rows.length?<ProfileChart rows={section.rows} length={section.length}/>:<p>Không có điểm hiển thị trong hành lang.</p>}<small>{section.rows.length.toLocaleString("vi-VN")} điểm · dài {metres(section.length)} · điểm đang hiển thị sau lọc.</small>
     <button type="button" disabled={!section.rows.length} onClick={download}>Tải CSV</button><button type="button" disabled={!section.rows.length} onClick={()=>void copy()}>Sao chép CSV</button></>}</>}
   {tool==="sight"&&<><label>Chiều cao người quan sát (m)<input type="number" min={0} max={500} step={0.1} value={observer} onChange={e=>{setObserver(e.target.value);setSight(null)}}/></label><label>Chiều cao mục tiêu (m)<input type="number" min={0} max={500} step={0.1} value={target} onChange={e=>{setTarget(e.target.value);setSight(null)}}/></label>
    <button type="button" disabled={picks.length!==2} onClick={runSight}>Kiểm tra tầm nhìn</button>
    {sight&&<p role="status">{sight.visible===null?"Không xác định được":sight.visible?"Nhìn thấy":"Bị che tại "+metres(sight.distance*(sight.fraction??0))+" từ A"} · {metres(sight.distance)} · {sight.samples} mẫu{sight.unknown?`, ${sight.unknown} mẫu không lấy được độ cao (cảnh chưa tải xong hoặc không hỗ trợ lấy mẫu độ cao)`:""}. Xét địa hình, mô hình và 3D Tiles đang tải; không xét đám mây điểm.</p>}</>}
  </details>
  <details><summary>Mặt trời và bóng đổ</summary>
   <label>Thời điểm (giờ máy)<input type="datetime-local" value={sunTime} onChange={e=>{setSunTime(e.target.value);if(sunOn&&e.target.value)try{analysis.setSun(new Date(e.target.value))}catch{setMessage("Thời điểm không hợp lệ.")}}}/></label>
   <button type="button" aria-pressed={sunOn} onClick={()=>toggleSun(!sunOn)}>{sunOn?"Tắt bóng đổ":"Bật bóng đổ"}</button>
   <small>Mô hình, địa hình DEM và 3D Tiles đổ bóng theo vị trí mặt trời; điểm không đổ bóng.</small>
  </details>
  <p role="status">{message}</p>
 </section>;
}
