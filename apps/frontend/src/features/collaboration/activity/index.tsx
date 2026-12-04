import {useCallback,useContext,useEffect,useMemo,useState} from "react";
import {GeometryEditorVisible} from "../../gis/context";
import {Button} from "@openvietgis/ui-react/arco";
import {CommentPins} from "./CommentPins";
import type {WorkbenchFeatureContext} from "../../../feature-panels";
import {access,projectPath,type Scope,type T} from "./client";
import {useRead} from "./data";
import {Discussion,Tasks,Notifications} from "./Discussion";
import {OrgRooms} from "./OrgRooms";
import {ConflictCheck,Leases,Presence} from "./Inspection";
import type {Member} from "./rules";
import "./activity.css";

export function Collaboration(context:WorkbenchFeatureContext) {
  return <Gate key={JSON.stringify([context.accountId,context.project.organization_id,context.project.id])} {...context}/>;
}

function Gate(context:WorkbenchFeatureContext) {
  const {accountId,project,client,lang}=context;
  const t=useCallback<T>((vi,en)=>lang==="vi"?vi:en,[lang]);
  const scope=useMemo<Scope>(()=>({accountId,client,project}),[accountId,client,project]);
  const [attempt,check]=useState(0);
  const [gate,setGate]=useState<{read:boolean;edit:boolean}|null>(null);
  const deny=useCallback(()=>setGate({read:false,edit:false}),[]);
  useEffect(()=>{
    const ac=new AbortController();
    let generation=0;
    const verify=async()=>{
      const run=++generation;
      try {
        const permission=await access(scope,ac.signal);
        if(!ac.signal.aborted && run===generation)setGate(permission);
      } catch {if(!ac.signal.aborted && run===generation)deny();}
    };
    void verify();
    window.addEventListener("focus",verify);
    return ()=>{ac.abort();window.removeEventListener("focus",verify);};
  },[scope,attempt,deny]);
  if(!gate?.read) return <section className="ovg-team-activity"><p role="status">{gate ?
    t("Chưa xác minh được quyền cộng tác cho tài khoản và dự án này.","Collaboration access could not be verified for this account and project.") :
    t("Đang xác minh quyền…","Checking access…")}</p>
    {gate && <Button size="mini" onClick={()=>{setGate(null);check(a=>a+1);}}>{t("Kiểm tra lại","Check again")}</Button>}</section>;
  return <Activity context={context} scope={scope} edit={gate.edit} t={t} deny={deny}/>;
}

type Tab = "chat"|"org"|"comments"|"tasks"|"inbox"|"presence"|"locks";
function Activity({context,scope,edit,t,deny}:{context:WorkbenchFeatureContext;scope:Scope;edit:boolean;t:T;deny:()=>void}) {
  const mapPanelVisible=useContext(GeometryEditorVisible);
  const [tab,setTab]=useState<Tab>("chat");
  const [visited,setVisited]=useState<ReadonlySet<Tab>>(()=>new Set<Tab>(["chat"]));
  const [tick,setTick]=useState(0),[live,setLive]=useState(false);
  const refresh=useCallback(()=>setTick(n=>n+1),[]);
  const tools={scope,edit,tick,t,deny,refresh};
  const base=projectPath(scope)+"/collaboration";
  const members=useRead("members",signal=>scope.client.request<{items:Member[]}>(base+"/members",{signal}),tools);
  useEffect(()=>{
    let stopped=false,timeout:ReturnType<typeof setTimeout>|undefined;
    const stream=new EventSource(scope.client.url(base+"/events"),{withCredentials:true});
    const invalidate=()=>{if(!stopped && timeout===undefined)timeout=setTimeout(()=>{timeout=undefined;refresh();},200);};
    stream.addEventListener("ready",()=>{if(!stopped){setLive(true);invalidate();}});
    stream.addEventListener("change",invalidate);
    stream.addEventListener("lock_change",invalidate);
    stream.addEventListener("spatial_change",invalidate);
    stream.addEventListener("revoked",()=>{if(!stopped){stream.close();deny();}});
    const offline=()=>{if(!stopped){setLive(false);invalidate();}};
    stream.addEventListener("unavailable",offline);
    stream.onerror=offline;
    return ()=>{stopped=true;stream.close();clearTimeout(timeout);};
  },[scope.client,base,refresh,deny]);
  const choices:Record<Tab,string>={chat:t("Trao đổi","Chat"),org:t("Phòng tổ chức","Org rooms"),comments:t("Bình luận","Comments"),tasks:t("Công việc","Tasks"),
    inbox:t("Thông báo","Inbox"),presence:t("Trực tuyến","Presence"),locks:t("Khóa & xung đột","Leases & conflicts")};
  const layer=context.layers.find(l=>l.id===context.activeLayerId && l.lifecycle==="active" &&
    l.organization_id===scope.project.organization_id && l.project_id===scope.project.id && l.source_id===l.source.id &&
    l.source.organization_id===scope.project.organization_id && l.source.project_id===scope.project.id &&
    l.capabilities.some(c=>c.name==="feature_read" && c.available && c.actor_authorized));
  const target=layer && context.selectedFeatureId ? {source_id:layer.source_id,feature_id:context.selectedFeatureId}:null;
  const people=members?.value?.items ?? [];
  return <section className="ovg-team-activity" aria-label={t("Cộng tác dự án","Project collaboration")}>
    <div className="activity-row"><span role="status">{live?t("Đang nhận cập nhật","Live updates"):t("Chưa kết nối luồng cập nhật","Live updates disconnected")}</span>
      <Button size="mini" onClick={refresh}>{t("Làm mới","Refresh")}</Button></div>
    <nav aria-label={t("Nội dung cộng tác","Collaboration views")}>{(Object.keys(choices) as Tab[]).map(id=>
      <Button key={id} size="mini" type={id===tab?"primary":"secondary"} aria-pressed={id===tab}
        onClick={()=>{setTab(id);setVisited(v=>new Set([...v,id]));}}>{choices[id]}</Button>)}</nav>
    {members?.error && <p role="alert">{members.error}</p>}
    <div hidden={tab!=="chat"}><Discussion tools={tools} members={people} target={null} feature={false}/></div>
    {visited.has("org") && <div hidden={tab!=="org"}><OrgRooms tools={tools}/></div>}
    {visited.has("comments") && <div hidden={tab!=="comments"}>{tab==="comments" && mapPanelVisible && <CommentPins tools={tools}/>}
      <Discussion tools={tools} members={people} target={target} feature/></div>}
    {visited.has("tasks") && <div hidden={tab!=="tasks"}><Tasks tools={tools} members={people} target={target} visible={tab==="tasks" && mapPanelVisible}/></div>}
    {tab==="inbox" && <Notifications tools={tools}/>}
    {tab==="presence" && mapPanelVisible && <Presence tools={tools}/>}
    {tab==="locks" && <><Leases tools={tools}/>
      {edit && layer && target && layer.capabilities.some(c=>c.name==="edit" && c.available && c.actor_authorized) &&
        layer.source.kind!=="reference_fixture" && layer.source.lifecycle==="active" && layer.source.validation_state==="ready" ?
        <ConflictCheck key={JSON.stringify(target)} tools={tools} layer={layer} feature={target.feature_id}/> :
        <p>{t("Chọn đối tượng trên một lớp có quyền sửa để so sánh phiên bản.","Select a feature in an editable layer to compare revisions.")}</p>}</>}
  </section>;
}
