import {useEffect,useRef,useState} from "react";
import {localPlugins,type LocalPluginManifest} from "./transport";
export default function LocalPluginPanel({handle,revision,expanded=false}:{handle:string;revision:string;expanded?:boolean}){
 const [manifest,setManifest]=useState<LocalPluginManifest>(),[output,setOutput]=useState(""),[busy,setBusy]=useState(false),[status,setStatus]=useState("");
 const generation=useRef(0);
 useEffect(()=>{const id=++generation.current;setManifest(undefined);setOutput("");setBusy(false);
  void localPlugins.manifest(handle).then(v=>{if(generation.current===id)setManifest(v)}).catch(e=>{if(generation.current===id)setOutput(String(e))});
  void localPlugins.status().then(v=>{if(generation.current===id)setStatus(v.managed||v.cloud?"Kết nối đã được kích hoạt":"Managed/Cloud chưa được nghiệm thu · không tự chuyển sang standalone")}).catch(()=>{if(generation.current===id)setStatus("Không xác minh được trạng thái kết nối")});
  return()=>{generation.current++}
 },[handle,revision]);
 const run=async(id:string)=>{
  if(!manifest||busy||!window.confirm("Cho phép plugin đọc cấu trúc dự án hiện tại? Không gửi dữ liệu ra mạng."))return;
  const g=generation.current;setBusy(true);setOutput("");
  try{const r=await localPlugins.run(handle,revision,manifest.extension_key,manifest.version,id,true);if(generation.current===g&&r.revision===revision)setOutput(JSON.stringify(r.data,null,2))}
  catch(e){if(generation.current===g)setOutput(String(e))}finally{if(generation.current===g)setBusy(false)}
 };
 return <details open={expanded||undefined}><summary>Plugin offline / Kết nối</summary><p>{status}</p>
 {manifest&&<><strong>{manifest.display_name} · {manifest.version}</strong><p>{manifest.description}</p>
 {manifest.commands.map(c=><button key={c.id} disabled={busy} onClick={()=>void run(c.id)}>{c.label}</button>)}</>}
 <pre role="status">{output}</pre><p>Plugin tích hợp sẵn, chỉ đọc. Chưa kích hoạt marketplace hoặc plugin bên thứ ba.</p></details>
}
