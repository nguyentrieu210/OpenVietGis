import {useEffect,useRef,useState} from "react";
import {getPluginV2Runtime,invokePluginV2,listMarketplaceV2} from "../../../../../packages/client-sdk/src/external-plugins";
import {listExtensionManifests,listProjectActivations} from "../../../../../packages/client-sdk/src/platform";
import {loadCsrfToken} from "../../project-data";
import {parseEtlReview,type EtlReview as Review} from "../../../../web-next/src/plugins/plugin-etl-import";
import {PluginEtlImport} from "../../../../web-next/src/plugins/PluginEtlImport";
import {readRights,type Context} from "./access";
import {etlInput,etlRuntimePin,matchEtlInstallations,type EtlInstallation} from "./etl-authority";

const sample=JSON.stringify({operation:"etl_transform",source_crs:3857,
  mapping:[{source:"qty",target:"quantity",kind:"integer",nullable:false}],
  features:[{id:"point_a",point:[111319.49079327357,0],attributes:{qty:3}}]},null,2);

export function EtlReview({context,installations}:{context:Context;installations:EtlInstallation[]}) {
  const [chosen,setChosen]=useState("");
  const selection=installations.find(i=>i.release===chosen);
  if(!installations.length)return null;
  return <details><summary>ETL · chuyển đổi và duyệt dữ liệu điểm</summary>
    <label>Plugin đã kích hoạt<select value={selection?.release ?? ""} onChange={e=>setChosen(e.target.value)}>
      <option value="">Chọn plugin</option>{installations.map(i=><option key={i.release} value={i.release}>{i.key} · {i.version}</option>)}</select></label>
    {selection && <EtlSession key={JSON.stringify(selection)} context={context} installation={selection}/>}
  </details>;
}

function EtlSession({context:c,installation:i}:{context:Context;installation:EtlInstallation}) {
  const {client,project}=c,{organization_id:org,id:pid}=project;
  const [raw,setRaw]=useState(sample),[busy,setBusy]=useState(false),[error,setError]=useState("");
  const [result,setResult]=useState<{review:Review;identity:string;receipt:string}|null>(null);
  const [accepted,setAccepted]=useState(false);
  const lifetime=useRef<AbortController|null>(null),inFlight=useRef(false);
  useEffect(()=>{
    const ctrl=new AbortController();lifetime.current=ctrl;
    return ()=>{ctrl.abort();lifetime.current=null;};
  },[]);
  async function verify(signal:AbortSignal,write:boolean) {
    const [rights,catalog,manifests,active]=await Promise.all([readRights(c),listMarketplaceV2(client,"web","1.0.0",signal),
      listExtensionManifests(client,org),listProjectActivations(client,org,pid)]);
    signal.throwIfAborted();
    const installed=matchEtlInstallations(catalog,manifests.items,active.items).find(x=>x.release===i.release && x.manifest===i.manifest &&
      x.activation===i.activation && x.revision===i.revision && x.key===i.key && x.version===i.version);
    if(!rights?.has("project.read") || (write && (project.status!=="active" || !rights.has("project.edit"))) || !installed)
      throw Error("Phiên, quyền dự án hoặc bản phát hành ETL đã thay đổi.");
    const runtime=await getPluginV2Runtime(client,org,pid,i.manifest,signal), pin=etlRuntimePin(runtime,installed);
    signal.throwIfAborted();
    if(!pin)throw Error("Runtime Web chưa cấp quyền cho action ETL của bản phát hành này.");
    return {runtime,...pin};
  }
  async function preview() {
    const signal=lifetime.current?.signal;
    if(!signal || inFlight.current)return;
    inFlight.current=true;setBusy(true);setResult(null);setAccepted(false);setError("");
    try{
      const request=etlInput(raw);
      const pin=await verify(signal,false);
      await loadCsrfToken(client);signal.throwIfAborted();
      const receipt=await invokePluginV2(client,org,pid,pin.runtime,pin.action,{request},crypto.randomUUID(),signal);
      signal.throwIfAborted();
      const review=parseEtlReview(receipt.output);
      if(!review || receipt.command_id!=="gis_professional_preview" ||
        !/^[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/i.test(receipt.receipt_id))throw Error("Kết quả hoặc biên nhận ETL không hợp lệ.");
      if((await verify(signal,false)).identity!==pin.identity)throw Error("Quyền hoặc phiên bản runtime đã đổi trong lúc xem trước.");
      setResult({review,identity:pin.identity,receipt:receipt.receipt_id});
    }catch(e){if(!signal.aborted)setError(e instanceof Error?e.message:String(e));}
    finally{inFlight.current=false;if(!signal.aborted)setBusy(false);}
  }
  async function authorize() {
    const signal=lifetime.current?.signal;
    return !!signal && !!result && accepted && (await verify(signal,true)).identity===result.identity;
  }
  return <><label>Yêu cầu chuyển đổi JSON<textarea value={raw} rows={8} maxLength={4096} disabled={busy || !!result}
    onChange={e=>setRaw(e.target.value)}/></label>
    <button disabled={busy || !raw.trim() || !!result} onClick={()=>void preview()}>Gửi yêu cầu và xem trước ETL</button>
    {error && <p role="alert">{error}</p>}
    {result && <><p>Biên nhận {result.receipt} · {result.review.count} điểm · EPSG:4326</p>
      <details><summary>Xem thuộc tính và tọa độ đã chuyển đổi</summary><pre>{result.review.geojson}</pre></details>
      {!accepted && <><button onClick={()=>setResult(null)}>Sửa yêu cầu</button>
        <button onClick={()=>setAccepted(true)}>Đã duyệt kết quả · mở quy trình nhập Core</button></>}
      {accepted && <PluginEtlImport client={client} org={org} project={pid} review={result.review} authorize={authorize}
        disabled={project.status!=="active"}/>}</>}
  </>;
}
