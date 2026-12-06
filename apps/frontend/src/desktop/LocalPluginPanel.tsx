import {useEffect,useRef,useState} from "react";
import {PluginCatalog} from "@openvietgis/ui-react/workbench/extension-catalog";
import {Actions,Button} from "@openvietgis/ui-react/compat";
import {localPlugins,type LocalPluginManifest} from "../platform/desktop";
import {uiConfirm} from "../ui-dialog";

type Props={handle?:string;revision?:string;expanded?:boolean;onPick:()=>void};
type Result={plugin:string;label:string;revision:string;data:unknown};

function InspectionResult({result}:{result:Result}) {
  const data=result.data;
  if(!data||typeof data!=="object"||!("layers" in data))return <p role="alert">Không đọc được kết quả kiểm tra dự án.</p>;
  return <section aria-label={result.label} className="ovg-plugin-result">
    <h4>{result.label}</h4><small>Phiên bản dữ liệu {result.revision}</small>
    {typeof data.layers==="number"&&"relations" in data&&"typed_layers" in data?
      <dl><dt>Lớp dữ liệu</dt><dd>{data.layers}</dd><dt>Quan hệ</dt><dd>{String(data.relations)}</dd>
        <dt>Lớp có khai báo trường</dt><dd>{String(data.typed_layers)}</dd></dl>:
      Array.isArray(data.layers)&&data.layers.length?
        <table><thead><tr><th>Tên lớp</th><th>Số trường đã khai báo</th></tr></thead>
          <tbody>{data.layers.map(layer=><tr key={layer.id}><td>{layer.name}</td><td>{layer.typed?layer.fields:"Chưa khai báo"}</td></tr>)}</tbody></table>:
        <p>Dự án chưa có lớp dữ liệu.</p>}
  </section>;
}

export default function LocalPluginPanel({handle,revision,expanded=false,onPick}:Props){
  const [catalog,setCatalog]=useState<LocalPluginManifest[]>();
  const [catalogError,setCatalogError]=useState(""),[attempt,setAttempt]=useState(0);
  const [result,setResult]=useState<Result>(),[error,setError]=useState(""),[busy,setBusy]=useState(false);
  const generation=useRef(0),running=useRef(false);
  useEffect(()=>{
    let current=true;
    setCatalogError("");
    void localPlugins.catalog().then(items=>{if(current)setCatalog(items)})
      .catch(reason=>{if(current)setCatalogError(String(reason))});
    return ()=>{current=false};
  },[attempt]);
  useEffect(()=>{
    generation.current++;running.current=false;setBusy(false);setResult(undefined);setError("");
    return ()=>{generation.current++};
  },[handle,revision]);
  async function run(manifest:LocalPluginManifest,command:LocalPluginManifest["commands"][number]){
    if(!handle||revision===undefined||running.current)return;
    if(!(await uiConfirm("Cho phép "+manifest.display_name+" đọc cấu trúc dự án hiện tại?")))return;
    const current=generation.current;
    running.current=true;setBusy(true);setError("");setResult(undefined);
    try{
      const response=await localPlugins.run(handle,revision,manifest.extension_key,manifest.version,command.id,true);
      if(current===generation.current){
        if(response.revision!==revision)throw Error("Phiên bản dữ liệu đã thay đổi. Hãy đọc lại dự án.");
        setResult({plugin:manifest.extension_key,label:command.label,revision,data:response.data});
      }
    }catch(reason){if(current===generation.current)setError(String(reason))}
    finally{if(current===generation.current){running.current=false;setBusy(false)}}
  }
  const content=<>
    <p>Danh mục trên máy · Chạy ngoại tuyến</p>
    {catalogError?<div role="alert">Không tải được danh mục. {catalogError} <Button onClick={()=>setAttempt(v=>v+1)}>Thử lại</Button></div>:
      !catalog?<p role="status">Đang tải danh mục…</p>:
      <PluginCatalog installed={catalog} sourceLabel="Đi kèm Studio" isActive={()=>true} status={()=> "Đã cài"} actions={manifest=>{
        return <>{handle?<Actions>{manifest.commands.map(cmd=><Button key={cmd.id} disabled={busy} onClick={()=>void run(manifest,cmd)}>{cmd.label}</Button>)}</Actions>:
          <Button onClick={onPick}>Mở dự án để chạy lệnh</Button>}
          {result?.plugin===manifest.extension_key&&<InspectionResult result={result}/>}</>;
      }}/>}
    {error&&<p role="alert">{error}</p>}
  </>;
  return expanded?<section aria-label="Chợ ứng dụng">{content}</section>:<details><summary>Plugin offline / Kết nối</summary>{content}</details>;
}
