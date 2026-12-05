import {useEffect,useRef,useState} from "react";
import type {Map as MapLibreMap} from "maplibre-gl";
import {FrameProbe} from "./frameProbe";
import type {RenderScheduler} from "./resourceScheduler";
export default function FrameProbePanel({map,scheduler}:{map:MapLibreMap;scheduler:RenderScheduler}){
 const cleanup=useRef<(()=>void)|undefined>(undefined);
 const [running,setRunning]=useState(false),[result,setResult]=useState("");
 useEffect(()=>()=>{cleanup.current?.();cleanup.current=undefined},[map]);
 const start=()=>{
  cleanup.current?.();const probe=new FrameProbe(),before=scheduler.stats();setRunning(true);setResult("");
  let timer:ReturnType<typeof setTimeout>|undefined;let stopped=false;
  const draw=()=>probe.push(performance.now(),map.isMoving(),!document.hidden);
  const reset=()=>probe.push(performance.now(),false,false);
  const detach=()=>{if(stopped)return;stopped=true;map.off("render",draw);map.off("moveend",reset);document.removeEventListener("visibilitychange",reset);if(timer!==undefined)clearTimeout(timer)};
  const finish=()=>{
   detach();cleanup.current=undefined;setRunning(false);const metrics=probe.report(),after=scheduler.stats();
   setResult(JSON.stringify({scope:"Kho cục bộ · khoảng cách sự kiện render khi camera di chuyển; không phải GPU FPS",viewport:[map.getCanvas().width,map.getCanvas().height],...metrics,cacheBytes:after.bytes,cacheEntries:after.entries,completedReads:after.completed-before.completed,cancelledReads:after.cancelled-before.cancelled,cacheHits:after.hits-before.hits},null,2));
  };
  cleanup.current=detach;map.on("render",draw);map.on("moveend",reset);document.addEventListener("visibilitychange",reset);timer=setTimeout(finish,10000);
 };
 return <details><summary>Đo hiệu năng khung nhìn</summary><p>Đo 10 giây trên máy đang chạy; kéo hoặc zoom bản đồ trong lúc đo. Cần ít nhất 30 khoảng render liên tiếp khi di chuyển. Không gửi dữ liệu ra mạng.</p><button disabled={running} onClick={start}>{running?"Đang đo — hãy di chuyển bản đồ":"Bắt đầu đo 10 giây"}</button>{running&&<button onClick={()=>{cleanup.current?.();cleanup.current=undefined;setRunning(false);setResult("Đã hủy")}}>Hủy</button>}<pre role="status">{result}</pre></details>
}
