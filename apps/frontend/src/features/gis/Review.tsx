import {useEffect, useRef, useState} from "react";
import {getFeatureVersions, type FeatureVersion} from "../../../../../packages/client-sdk/src/collaboration-lifecycle";
import {listChangesets, type Changeset} from "../../../../../packages/client-sdk/src/platform";
import {projectApiPath} from "../../../../../packages/client-sdk/src/http";
import {loadCsrfToken} from "../../project-data";
import {EditHistoryDetails} from "../../../../web-next/src/editing/EditHistoryDetails";
import {topologyReadable, verifyTopology, type TopologyPopulation} from "../../../../web-next/src/editing/topology-review";
import type {WorkbenchLayer} from "../../WorkbenchLayerTree";
import {useGis, canRead, errorText, pinKey} from "./context";

export function History() {
  const {entries, activeLayerId, access, selectedFeatureId} = useGis();
  const entry=entries.get(activeLayerId ?? "");
  return entry && access.full && canRead(entry) ? <SourceHistory key={JSON.stringify([pinKey(entry),selectedFeatureId])} entry={entry}/>
    : <p>Chọn lớp và kiểm tra quyền đọc toàn dự án để xem lịch sử.</p>;
}
function SourceHistory({entry}: {entry: WorkbenchLayer}) {
  const {client, project:{organization_id:org,id:pid},selectedFeatureId}=useGis();
  const [items,setItems]=useState<Changeset[] | null>(null);
  const [version,setVersion]=useState<FeatureVersion | null>(null);
  const [error,setError]=useState("");
  useEffect(()=>{
    let live=true;
    const layer=entry.layer;
    setItems(null);setVersion(null);setError("");
    listChangesets(client,org,pid,layer.source_id,{limit:50}).then(r=>{
      if(r.items.some(c=>c.source_id!==layer.source_id))throw Error("Sai nguồn changeset.");
      if(live)setItems(r.items);
    }).catch(e=>{if(live)setError(errorText(e));});
    if(selectedFeatureId)loadCsrfToken(client).then(token=>getFeatureVersions(client,org,pid,layer.source_id,token,[selectedFeatureId]))
      .then(r=>{
        if(r.source_id!==layer.source_id || r.content_revision!==layer.source.content_revision || r.schema_revision!==layer.source.schema_revision
          || r.items.length!==1 || r.items[0].feature_id!==selectedFeatureId)throw Error("Revision đối tượng đã đổi.");
        if(live)setVersion(r.items[0]);
      }).catch(e=>{if(live)setError(errorText(e));});
    return ()=>{live=false;};
  },[client,org,pid,entry.layer,selectedFeatureId]);
  return <><strong>{entry.layer.name}</strong>
    {version && <p>FID {version.feature_id} · {version.feature_revision ?? "Revision nguồn ban đầu"} · {version.last_op}</p>}
    {error && <p role="alert">{error}</p>}
    {items && <EditHistoryDetails items={items} client={client} org={org} pid={pid} sourceId={entry.layer.source_id}/>}</>;
}

export function Topology() {
  const {entries,activeLayerId,access}=useGis();
  const entry=entries.get(activeLayerId??"");
  return entry && access.full && topologyReadable(entry.layer) ? <Checks key={pinKey(entry)} entry={entry}/>
    : <p>Kiểm tra topology cần lớp EPSG:4326 sẵn sàng và quyền đọc toàn dự án.</p>;
}
function Checks({entry}:{entry:WorkbenchLayer}) {
  const {client,project:{organization_id:org,id:pid},pick,layers}=useGis();
  const {layer}=entry;
  const [check,setCheck]=useState("invalid");
  const [referenceId,setReferenceId]=useState("");
  const boundary=check==="outside" || check==="gap";
  const candidates=layers.filter(l=>l.source_id!==layer.source_id && topologyReadable(l) && l.source.schema.geometry_family==="Polygon" &&
    l.source.feature_count!==null && l.source.feature_count>0 && l.source.feature_count<=5000);
  const reference=boundary ? candidates.find(l=>l.id===referenceId) : undefined;
  const [result,setResult]=useState<TopologyPopulation | null>(null);
  const [error,setError]=useState("");
  const [busy,setBusy]=useState(false);
  const inflight=useRef<AbortController | null>(null);
  useEffect(()=>{
    setResult(null);setBusy(false);
    return ()=>{inflight.current?.abort();inflight.current=null;};
  },[reference?.id,reference?.source.content_revision,reference?.source.schema_revision]);
  async function run() {
    if(inflight.current || (boundary && !reference))return;
    const abort=new AbortController();
    inflight.current=abort;
    setError("");setResult(null);setBusy(true);
    try {
      await loadCsrfToken(client);
      const pin=(l:typeof layer)=>({layer_id:l.id,content_revision:l.source.content_revision,schema_revision:l.source.schema_revision,feature_ids:[]});
      const r=await client.request<TopologyPopulation>(projectApiPath(org,pid)+"/pro/topology",{method:"POST",signal:abort.signal,
        body:JSON.stringify({check,primary:pin(layer),...(reference && {secondary:pin(reference)})})});
      if(!abort.signal.aborted)setResult(verifyTopology(r,layer,reference));
    }catch(e){if(!abort.signal.aborted)setError(errorText(e));}finally{if(inflight.current===abort){inflight.current=null;setBusy(false);}}
  }
  return <><strong>{layer.name}</strong><label>Kiểm tra<select disabled={busy} value={check} onChange={e=>{setCheck(e.target.value);setResult(null);}}>
    <option value="invalid">Hình học không hợp lệ</option><option value="duplicate">Hình học trùng</option>
    {layer.source.schema.geometry_family==="Polygon" && <option value="overlap">Vùng chồng lấn</option>}
    {layer.source.schema.geometry_family==="LineString" && <option value="dangling">Đầu tuyến chưa nối</option>}
    <option value="outside">Ngoài ranh tham chiếu</option>{layer.source.schema.geometry_family==="Polygon" && <option value="gap">Khe hở trong ranh</option>}</select></label>
    {boundary && <label>Ranh tham chiếu<select disabled={busy} value={reference?.id ?? ""} onChange={e=>setReferenceId(e.target.value)}>
      <option value="">Chọn lớp vùng</option>{candidates.map(l=><option key={l.id} value={l.id}>{l.name}</option>)}</select></label>}
    <button disabled={busy || (boundary && !reference)} onClick={()=>void run()}>Kiểm tra lớp</button>
    {busy && <button onClick={()=>inflight.current?.abort()}>Dừng chờ kết quả</button>}
    {error && <p role="alert">{error}</p>}{result && <><p>{result.scanned_count}/{result.requested_count} đã quét · {result.items.length} kết quả · {result.complete?"Đầy đủ":"Một phần"}</p>
      <ul>{result.items.map((item,i)=>{
        const issue=item as {feature_id?:string;reason?:string;other?:string};
        return <li key={i}><button disabled={!issue.feature_id} onClick={()=>{if(issue.feature_id)pick(layer.id,issue.feature_id);}}>{issue.feature_id ?? "—"}</button> {issue.reason} {issue.other}</li>;
      })}</ul></>}</>;
}
