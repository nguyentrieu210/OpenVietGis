import {useEffect,useRef,useState} from "react";
import type {Feature} from "geojson";
import {nativeWebGpuAvailable,renderNativeQueryPage,type NativeCamera} from "./renderNativeMapPreview";
export default function NativeMapPreview({features,camera}:{features:readonly Feature[];camera:()=>NativeCamera|null}){
 const canvas=useRef<HTMLCanvasElement>(null),job=useRef<AbortController|null>(null);
 const [busy,setBusy]=useState(false),[error,setError]=useState(""),[ready,setReady]=useState(false);
 useEffect(()=>{job.current?.abort();job.current=null;setReady(false);setBusy(false);setError("");return()=>job.current?.abort()},[features]);
 if(import.meta.env.VITE_OVG_NATIVE_WEBGPU!=="1"||!features.length)return null;
 const run=async()=>{if(busy||!nativeWebGpuAvailable())return;const view=camera();if(!view)return;const ctrl=new AbortController();job.current=ctrl;setBusy(true);setError("");setReady(false);
  try{const frame=await renderNativeQueryPage(features,view,ctrl.signal);if(job.current===ctrl&&!ctrl.signal.aborted){canvas.current?.getContext("2d")?.putImageData(frame,0,0);setReady(true)}}
  catch(e){if(job.current===ctrl&&!ctrl.signal.aborted)setError(String(e))}
  finally{if(job.current===ctrl){job.current=null;setBusy(false)}}
 };
 return <details><summary>MapLibre Native / WebGPU</summary><p>Khung xem chỉ đọc của trang kết quả truy vấn hiện tại, không thay dữ liệu hay bản nháp.</p>
 <button disabled={busy||!nativeWebGpuAvailable()} onClick={()=>void run()}>Render bằng WebGPU</button>
 {!nativeWebGpuAvailable()&&<p>Host cần WebGPU và cross-origin isolation.</p>}
 {busy&&<button onClick={()=>{job.current?.abort();job.current=null;setBusy(false)}}>Hủy render</button>}
 <canvas ref={canvas} width={800} height={600} hidden={!ready} style={{width:"100%"}} aria-label="MapLibre Native WebGPU preview"/>
 {error&&<p role="status">{error}</p>}</details>
}
