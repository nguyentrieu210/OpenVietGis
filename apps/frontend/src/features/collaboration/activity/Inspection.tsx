import {useEffect,useRef,useState} from "react";
import {PRESENCE_SOURCE,syncPointLabels,removePointLabels} from "../../../../../web-next/src/collaboration/gpu-collaboration";
import {useGis} from "../../gis/context";
import {Button} from "@openvietgis/ui-react/arco";
import {listFeatureLeases} from "../../../../../../packages/client-sdk/src/collaboration-lifecycle";
import {listChangesets} from "../../../../../../packages/client-sdk/src/platform";
import type {SpatialLayer} from "../../../project-data";
import {requireActor} from "../session";
import {projectPath} from "./client";
import {useRead,useWrite,type Tools} from "./data";
import {activeLeases,presenceRoster,type OnlinePeer} from "./rules";

export function Presence({tools}:{tools:Tools}) {
  const gis=useGis(),map=gis.surface.current;
  const connection=useRef<WebSocket|null>(null);
  const {scope,t,deny}=tools;
  const [enabled,setEnabled]=useState(false),[peers,setPeers]=useState<OnlinePeer[]>([]);
  const [state,setState]=useState<"connecting"|"connected"|"closed">("closed");
  const url=scope.client.url(projectPath(scope)+"/collaboration/presence");
  useEffect(()=>{
    if(!enabled) return;
    const ac=new AbortController();
    let socket:WebSocket|undefined;
    setState("connecting");setPeers([]);
    void (async()=>{
      await requireActor(scope.client,scope.accountId,ac.signal);
      ac.signal.throwIfAborted();
      const endpoint=new URL(url,location.origin);
      if(endpoint.origin!==location.origin || !["http:","https:"].includes(endpoint.protocol)) throw new Error("Invalid presence origin");
      endpoint.protocol=endpoint.protocol==="https:" ? "wss:" : "ws:";
      socket=new WebSocket(endpoint);
      connection.current=socket;
      socket.onmessage=event=>{
        if(ac.signal.aborted) return;
        try {
          const packet=JSON.parse(event.data);
          const users=presenceRoster(packet);
          if(!users || !packet.users.some((p:{id:string;actor:string})=>p.id===packet.self_id && p.actor===scope.accountId)) {
            socket?.close();deny();return;
          }
          setPeers(users);setState("connected");
        } catch {socket?.close();}
      };
      socket.onclose=event=>{
        if(ac.signal.aborted) return;
        setState("closed");setPeers([]);setEnabled(false);
        if(event.code===1008) deny();
      };
    })().catch(()=>{if(!ac.signal.aborted){setEnabled(false);setState("closed");deny();}});
    return ()=>{ac.abort();connection.current=null;socket?.close();};
  },[enabled,scope.client,scope.accountId,url,deny]);
  useEffect(()=>{
    if(!map || !gis.access.full || !enabled || !peers.length)return;
    const draw=()=>syncPointLabels(map,PRESENCE_SOURCE,peers.flatMap(p=>!p.self && p.cursor ?
      [{id:p.id,point:p.cursor,color:p.color!,label:p.name}] : []));
    if(map.isStyleLoaded())draw();else map.once("idle",draw);
    return ()=>{map.off("idle",draw);};
  },[map,peers,gis.access.full,enabled]);
  useEffect(()=>{
    if(!map)return;
    if(!enabled || !gis.access.full || !peers.length)removePointLabels(map,PRESENCE_SOURCE);
    return ()=>{removePointLabels(map,PRESENCE_SOURCE);};
  },[map,enabled,gis.access.full,!!peers.length]);
  return <>
    <Button size="mini" aria-pressed={enabled} onClick={()=>{setPeers([]);setEnabled(!enabled);}}>
      {enabled?t("Rời danh sách trực tuyến","Leave presence"):t("Tham gia danh sách trực tuyến","Join presence")}
    </Button>
    {enabled && <p role="status">{state==="connected"?t("Đang trực tuyến","Connected"):t("Đang kết nối…","Connecting…")}</p>}
    {state==="connected" && gis.access.full && <Button size="mini" disabled={!map || !!gis.editDraft || gis.editBusy} onClick={()=>{
      const ws=connection.current;
      if(!map || !map.getCanvas().checkVisibility() || ws?.readyState!==WebSocket.OPEN)return;
      const p=map.getCenter().wrap();
      ws.send(JSON.stringify({view:[p.lng,p.lat,map.getZoom(),map.getBearing(),map.getPitch()]}));
    }}>{t("Chia sẻ góc nhìn hiện tại","Share current view")}</Button>}
    {enabled && <ul>{peers.map(p=><li key={p.id}>{p.name}{p.self && t(" (bạn)"," (you)")}
      {!p.self && p.camera && gis.access.full && <Button size="mini" disabled={!map || !!gis.editDraft || gis.editBusy}
        onClick={()=>{if(map?.getCanvas().checkVisibility() && p.camera)map.easeTo({...p.camera,duration:350});}}>
        {t("Đến góc nhìn","Go to view")}</Button>}</li>)}</ul>}
  </>;
}

export function Leases({tools}:{tools:Tools}) {
  const {scope:{client,project},t}=tools;
  const rows=useRead("leases",()=>listFeatureLeases(client,project.organization_id,project.id),tools);
  const [now,setNow]=useState(Date.now);
  const leases=activeLeases(rows?.value?.items ?? [],Math.max(now,Date.now()));
  const first=Math.min(...leases.map(l=>Date.parse(l.expires_at)));
  useEffect(()=>{
    if(!Number.isFinite(first)) return;
    const timeout=setTimeout(()=>setNow(Date.now()),Math.max(1,first-Date.now()+5));
    return ()=>clearTimeout(timeout);
  },[first]);
  return <><h4>{t("Khóa biên tập đang hiệu lực","Active edit leases")}</h4>
    {rows?.error ? <p role="alert">{rows.error}</p> : !rows ? <p>{t("Đang tải…","Loading…")}</p> :
      !leases.length ? <p>{t("Không có khóa đang hiệu lực.","No active leases.")}</p> :
        <ul>{leases.map(l=><li key={JSON.stringify([l.source_id,l.feature_id])}>
          <strong>{l.actor_name}</strong> · <code>{l.feature_id}</code>
          <p>{t("Nguồn","Source")} · <code>{l.source_id}</code></p>
          <time dateTime={l.expires_at}>{t("Hết hạn","Expires")} · {new Date(l.expires_at).toLocaleTimeString()}</time>
        </li>)}</ul>}
  </>;
}

type Report = {current_content_revision:string;conflict_count:number;conflicts:{feature_id:string;op_type:string;reason:string}[];
  reapplicable_operations:{feature_id:string;op_type:string}[]; policy:string};

/** Analyze one proposed edit against a real, selected historical pin. This endpoint never applies an edit. */
export function ConflictCheck({tools,layer,feature}:{tools:Tools;layer:SpatialLayer;feature:string}) {
  const {t,scope:{client,project}}=tools;
  const history=useRead(layer.source_id,()=>listChangesets(client,project.organization_id,project.id,layer.source_id,{limit:50}),tools);
  const revisions=[...new Set((history?.value?.items ?? []).filter(row=>row.source_id===layer.source_id)
    .flatMap(row=>[row.base_content_revision,row.resulting_content_revision]))];
  const [base,setBase]=useState(""),[report,setReport]=useState<Report|null>(null);
  const [op,setOp]=useState("update");
  const write=useWrite(tools,true);
  return <><h4>{t("Kiểm tra xung đột theo đối tượng","Check feature conflicts")}</h4>
    <p>{layer.name} · <code>{feature}</code></p>
    {history?.error && <p role="alert">{history.error}</p>}
    <label>{t("Phiên bản gốc để so sánh","Base revision to compare")}<select value={base} disabled={write.busy} onChange={e=>{setBase(e.target.value);setReport(null);}}>
      <option value="">{t("Chọn phiên bản","Choose revision")}</option>{revisions.map(r=><option key={r} value={r}>{r}</option>)}
    </select></label>
    <label>{t("Thao tác dự kiến","Proposed operation")}<select value={op} disabled={write.busy} onChange={e=>{setOp(e.target.value);setReport(null);}}>
      <option value="update">{t("Sửa","Update")}</option><option value="delete">{t("Xóa","Delete")}</option>
    </select></label>
    <Button size="mini" disabled={!revisions.includes(base) || write.busy || !tools.edit}
      onClick={()=>{setReport(null);void write.submit(async signal=>{
        const result=await client.request<Report>(projectPath(tools.scope)+"/sources/"+encodeURIComponent(layer.source_id)+"/conflict-rebase",{
          method:"POST",signal,body:JSON.stringify({base_content_revision:base,draft_operations:[{feature_id:feature,op_type:op}]})
        });
        if(result.policy!=="explicit_refresh_and_reapply" || !result.current_content_revision ||
           !Array.isArray(result.conflicts) || !Array.isArray(result.reapplicable_operations) ||
           result.conflict_count!==result.conflicts.length || result.conflicts.length+result.reapplicable_operations.length!==1 ||
           [...result.conflicts,...result.reapplicable_operations].some(row=>row.feature_id!==feature || row.op_type!==op)) throw new Error("Invalid conflict report");
        if(!signal.aborted)setReport(result);
      });}}>{t("So sánh","Compare")}</Button>
    {write.error && <p role="alert">{write.error}</p>}
    {report && <div role="status"><p>{t("Phiên bản khi so sánh","Compared with revision")} · <code>{report.current_content_revision}</code></p>
      {report.conflicts.length?report.conflicts.map(item=><p key={item.feature_id}>{t("Xung đột","Conflict")} · {item.reason}</p>):
        <p>{t("Máy chủ cho phép áp dụng lại thao tác ở phiên bản này.","The server marked this operation reapplicable at this revision.")}</p>}</div>}
  </>;
}
