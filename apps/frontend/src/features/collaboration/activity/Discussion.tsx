import {useEffect,useMemo,useRef,useState} from "react";
import {syncTaskPins,taskPinData,TASK_PIN_LAYER,TASK_PIN_SOURCE} from "../../../../../web-next/src/collaboration/gpu-task-pins";
import {useGis,canRead} from "../../gis/context";
import {Button} from "@openvietgis/ui-react/arco";
import {RoomDraftStore} from "../../../../../web-next/src/collaboration/chat-draft-store";
import {projectPath} from "./client";
import {useRead,useWrite,type Tools} from "./data";
import {messagesFor,taskTransition,type Member,type Message,type Task,type TaskStatus} from "./rules";
import {postProjectMessage} from "./requests";

type Target = {source_id:string;feature_id:string};
type SectionProps = {tools:Tools;members:Member[]};

function WriteFeedback({write,tools,readable}:{write:ReturnType<typeof useWrite>;tools:Tools;readable:boolean}) {
  return <>{write.error && <p role="alert">{write.error}</p>}
    {write.unknown && <Button size="mini" disabled={!readable} onClick={write.acknowledge}>
      {tools.t("Xác nhận kết quả khớp trên máy chủ","Confirm matching server result")}
    </Button>}</>;
}

export function Discussion({tools,members,target,feature}:{tools:Tools;members:Member[];target:Target|null;feature:boolean}) {
  const {scope:{accountId,client},t} = tools;
  const [peer,setPeer] = useState("");
  const [drafts] = useState(() => new RoomDraftStore<{body:string;mentions:string[]}>(() => ({body:"",mentions:[]})));
  const [,changed] = useState(0);
  const write = useWrite(tools);
  const [matches,setMatches]=useState<((m:Message)=>boolean)|null>(null);
  const channel = feature ? (target ? JSON.stringify(target) : "") : peer || "project";
  const base = projectPath(tools.scope)+"/collaboration";
  const path = feature ? "/comments" : "/messages";
  const query = feature && target ? "?"+new URLSearchParams(target) : peer ? "?peer="+encodeURIComponent(peer) : "";
  const available = channel !== "" && (feature || !peer || members.some(m => m.id === peer));
  const rows = useRead(channel+":"+available, async signal => {
    if (!available) return [];
    const {items} = await client.request<{items:Message[]}>(base+path+query,{signal});
    return feature ? items.filter(m => m.source_id === target?.source_id && m.feature_id === target?.feature_id)
      : messagesFor(items,accountId,peer);
  },tools);
  const draft = drafts.get(channel);
  const text = draft.body;
  return <>
    {feature ? <p>{t("Đối tượng","Feature")} · <code>{target?.feature_id ?? t("Chọn đối tượng trên bản đồ","Select a map feature")}</code></p> :
      <label>{t("Cuộc trò chuyện","Conversation")}<select value={peer} disabled={write.busy || write.unknown} onChange={e=>setPeer(e.target.value)}>
        <option value="">{t("Nhóm dự án","Project team")}</option>
        {members.filter(m=>m.id!==accountId).map(m=><option key={m.id} value={m.id}>{m.display_name}</option>)}
      </select></label>}
    {available && <>{rows?.error ? <p role="alert">{rows.error}</p> : <ul aria-live="polite">
      {rows?.value?.map(m=><li key={m.id}><strong>{m.author_name}</strong> <time dateTime={m.created_at}>{new Date(m.created_at).toLocaleString()}</time><p>{m.body}</p></li>)}
    </ul>}
    {!rows?.error && !rows?.value?.length && <p role="status">{rows ? t("Chưa có tin nhắn.","No messages yet.") : t("Đang tải…","Loading…")}</p>}
    {tools.edit && <form onSubmit={e=>{
      e.preventDefault();
      if (!text.trim() || !rows?.value || (feature && !target)) return;
      const known=new Set(rows.value.map(m=>m.id));
      setMatches(()=> (m:Message)=>!known.has(m.id) && m.author_id===accountId && m.body===text.trim() &&
        (feature ? m.source_id===target?.source_id && m.feature_id===target?.feature_id : m.recipient_id===(peer||null)));
      const body = feature && target ? {...target,body:text.trim(),mention_ids:draft.mentions.filter(id=>members.some(m=>m.id===id))} :
        {body:text.trim(),...(peer ? {recipient_id:peer} : {})};
      void write.submit(signal=>postProjectMessage(client,base,accountId,body,signal),()=>{drafts.remove(channel);changed(v=>v+1);});
    }}>
      <label>{feature ? t("Bình luận","Comment") : t("Tin nhắn","Message")}<textarea rows={2} maxLength={4000}
        value={text} disabled={write.busy || write.unknown} onChange={e=>{drafts.update(channel,d=>({...d,body:e.target.value}));changed(v=>v+1);}}/></label>
      {feature && <details><summary>{t("Nhắc thành viên","Mention members")} ({draft.mentions.length}/20)</summary>
        {members.filter(m=>m.id!==accountId).map(m=><label key={m.id}><input type="checkbox" checked={draft.mentions.includes(m.id)}
          disabled={write.busy || write.unknown || (draft.mentions.length>=20 && !draft.mentions.includes(m.id))} onChange={e=>{
            drafts.update(channel,d=>({...d,mentions:e.target.checked ? [...d.mentions,m.id] : d.mentions.filter(id=>id!==m.id)}));changed(v=>v+1);
          }}/>{m.display_name}</label>)}</details>}
      <Button size="mini" type="primary" htmlType="submit" disabled={write.busy || write.unknown || !text.trim() || !rows?.value}>{t("Gửi","Send")}</Button>
    </form>}</>}
    <WriteFeedback write={write} tools={tools} readable={Boolean(available && matches && rows?.value?.some(matches) && rows.tick===tools.tick)}/>
  </>;
}

export function Tasks({tools,members,target,visible}:SectionProps & {target:Target|null;visible:boolean}) {
  const gis=useGis(), map=gis.surface.current;
  const [showPins,setShowPins]=useState(false);
  const list=useRef<HTMLUListElement>(null);
  const {t,scope:{client,accountId}}=tools;
  const [mine,setMine]=useState(false);
  const [title,setTitle]=useState(""),[assignee,setAssignee]=useState(accountId),[due,setDue]=useState("");
  const [priority,setPriority]=useState("normal");
  const [anchor,setAnchor]=useState<Target|null>(null);
  const [changes,setChanges]=useState<Record<string,{status:TaskStatus;revision:number}>>({});
  const write=useWrite(tools);
  const [matches,setMatches]=useState<((row:Task)=>boolean)|null>(null);
  const base=projectPath(tools.scope)+"/collaboration/tasks";
  const rows=useRead(String(mine),signal=>client.request<{items:Task[]}>(base+(mine?"?mine=true":""),{signal}),tools);
  const pins=useMemo(()=>{
    const readable=new Set([...gis.entries.values()].filter(canRead).map(entry=>entry.layer.source_id));
    return taskPinData((rows?.value?.items ?? []).filter(task=>!task.source_id || readable.has(task.source_id)));
  },[rows?.value,gis.entries]);
  const pinById=useMemo(()=>new Map(pins.features.map(pin=>[pin.id,pin])),[pins]);
  const enabled=showPins && visible && gis.access.full && !gis.editDraft && !gis.editBusy;
  useEffect(()=>{
    if(!map || !enabled)return;
    const draw=()=>syncTaskPins(map,pins);
    if(map.isStyleLoaded())draw();else map.once("idle",draw);
    return ()=>{map.off("idle",draw);};
  },[map,enabled,pins]);
  useEffect(()=>{
    if(!map || !enabled)return;
    const focusTask=(event:{point:{x:number;y:number}})=>{
      if(!map.getLayer(TASK_PIN_LAYER) || document.body.dataset.ovgSpacePan)return;
      const hit=map.queryRenderedFeatures([event.point.x,event.point.y],{layers:[TASK_PIN_LAYER]})[0];
      const id=hit?.properties?.taskId;
      if(typeof id==="string")Array.from(list.current?.children ?? []).find(el=>el instanceof HTMLElement && el.dataset.task===id)
        ?.querySelector<HTMLButtonElement>("[data-task-location]")?.focus();
    };
    map.on("click",focusTask);
    return ()=>{map.off("click",focusTask);if(!map.getStyle())return;
      for(const id of [TASK_PIN_SOURCE+"-symbol",TASK_PIN_LAYER])if(map.getLayer(id))map.removeLayer(id);
      if(map.getSource(TASK_PIN_SOURCE))map.removeSource(TASK_PIN_SOURCE);};
  },[map,enabled]);
  const statuses: Record<TaskStatus,string> = {todo:t("Cần làm","To do"),in_progress:t("Đang làm","In progress"),done:t("Hoàn thành","Done")};
  const eligible=members.some(m=>m.id===assignee);
  return <>
    <label><input type="checkbox" checked={mine} disabled={write.busy || write.unknown} onChange={e=>setMine(e.target.checked)}/>{t("Chỉ việc giao cho tôi","Assigned to me")}</label>
    {gis.access.full && <label><input type="checkbox" checked={showPins} disabled={!map || !!gis.editDraft || gis.editBusy}
      onChange={e=>setShowPins(e.target.checked)}/>{t("Hiện ghim công việc trên bản đồ","Show task pins on map")}</label>}
    {rows?.error && <p role="alert">{rows.error}</p>}
    {!rows && <p role="status">{t("Đang tải…","Loading…")}</p>}
    {rows?.value?.items.length === 0 && <p>{t("Chưa có công việc.","No tasks.")}</p>}
    <ul ref={list}>{rows?.value?.items.map(task=>{
      const draft=changes[task.id];
      const status=draft?.status ?? task.status;
      const next=taskTransition(task,accountId,status,draft?.revision);
      const pin=enabled && pinById.get(task.id);
      return <li key={task.id} data-task={task.id}><strong>{task.title}</strong> · {task.assignee_name}
        {pin && <Button size="mini" data-task-location="true" onClick={()=>{
          if(map?.getCanvas().checkVisibility())map.easeTo({center:[pin.geometry.coordinates[0]!,pin.geometry.coordinates[1]!],duration:350});
        }}>{t("Đến vị trí công việc","Go to task location")}</Button>}
        <p>{statuses[task.status]} · {task.priority}{task.due_date && " · "+task.due_date} · r{task.revision}</p>
        {tools.edit && (task.assignee_id===accountId || task.creator_id===accountId) && <div className="activity-row">
          <select aria-label={t("Trạng thái","Status")+" · "+task.title} value={status} disabled={write.busy || write.unknown}
            onChange={e=>setChanges({...changes,[task.id]:{status:e.target.value as TaskStatus,revision:task.revision}})}>
            {Object.entries(statuses).map(([id,label])=><option key={id} value={id}>{label}</option>)}
          </select>
          {draft && draft.revision!==task.revision && <Button size="mini" disabled={write.busy || write.unknown}
            onClick={()=>setChanges({...changes,[task.id]:{status,revision:task.revision}})}>
            {t("Xác nhận phiên bản mới","Confirm new version")} · r{task.revision}
          </Button>}
          <Button size="mini" disabled={write.busy || write.unknown || !next} onClick={()=>{if(!next)return;
            setMatches(()=> (row:Task)=>row.id===task.id && row.status===next.status && row.revision===next.revision+1);
            void write.submit(async signal=>{
            const receipt=await client.request<Task>(base+"/"+encodeURIComponent(task.id),{method:"PATCH",body:JSON.stringify(next),signal});
            if(receipt.id!==task.id || receipt.revision!==task.revision+1 || receipt.status!==next.status) throw new Error("Unexpected task revision");
          },()=>setChanges(old=>{const result={...old};delete result[task.id];return result;}));}}>{t("Lưu","Save")}</Button>
        </div>}
      </li>;
    })}</ul>
    {tools.edit && <details><summary>{t("Giao việc","Assign a task")}</summary>
      <form onSubmit={e=>{
        e.preventDefault();
        if(!eligible || !title.trim() || !rows?.value) return;
        const input={title:title.trim(),assignee_id:assignee,due_date:due || null,priority,...anchor};
        const known=new Set(rows.value.items.map(task=>task.id));
        setMatches(()=> (row:Task)=>!known.has(row.id) && row.creator_id===accountId && row.title===input.title &&
          row.assignee_id===assignee && row.priority===priority && row.due_date===input.due_date &&
          (row.source_id??null)===(anchor?.source_id??null) && (row.feature_id??null)===(anchor?.feature_id??null));
        if(mine && assignee!==accountId)setMine(false);
        void write.submit(async signal=>{
          const receipt=await client.request<Task>(base,{method:"POST",body:JSON.stringify(input),signal});
          if(!receipt.id || receipt.creator_id!==accountId || receipt.assignee_id!==assignee || receipt.title!==input.title) throw new Error("Unexpected assignment receipt");
        },()=>{setTitle("");setDue("");setPriority("normal");setAnchor(null);});
      }}><fieldset disabled={write.busy || write.unknown}>
        <label>{t("Tiêu đề","Title")}<input required maxLength={200} value={title} onChange={e=>setTitle(e.target.value)}/></label>
        <label>{t("Người nhận","Assignee")}<select required value={eligible ? assignee : ""} onChange={e=>setAssignee(e.target.value)}>
          <option value="">{t("Chọn thành viên","Select member")}</option>{members.map(m=><option key={m.id} value={m.id}>{m.display_name}</option>)}
        </select></label>
        <label>{t("Hạn hoàn thành","Due date")}<input type="date" value={due} onChange={e=>setDue(e.target.value)}/></label>
        {(target || anchor) && <label><input type="checkbox" checked={Boolean(anchor)}
          onChange={e=>setAnchor(e.target.checked?target:null)}/>{t("Gắn với đối tượng","Attach feature")} · <code>{(anchor??target)?.feature_id}</code></label>}
        <label>{t("Ưu tiên","Priority")}<select value={priority} onChange={e=>setPriority(e.target.value)}>
          <option value="low">{t("Thấp","Low")}</option><option value="normal">{t("Bình thường","Normal")}</option><option value="high">{t("Cao","High")}</option>
        </select></label>
        <Button size="mini" type="primary" htmlType="submit" disabled={write.unknown || !eligible || !title.trim() || !rows?.value}>{t("Giao việc","Assign task")}</Button>
      </fieldset></form></details>}
    <WriteFeedback write={write} tools={tools} readable={Boolean(matches && rows?.value?.items.some(matches) && rows.tick===tools.tick)}/>
  </>;
}

type Notice = {id:string;kind:"task"|"mention";title:string;creator_name:string;created_at:string;read_at:string|null};

export function Notifications({tools}:{tools:Tools}) {
  const {scope:{client},t}=tools;
  const base=projectPath(tools.scope)+"/collaboration";
  const rows=useRead("inbox",signal=>client.request<{items:Notice[];unread:number}>(base+"/notifications",{signal}),tools);
  const write=useWrite(tools);
  const [submitted,setSubmitted]=useState("");
  return <>
    {rows?.error && <p role="alert">{rows.error}</p>}
    {!rows?.error && <p role="status">{!rows?.value?t("Đang tải…","Loading…"):rows.value.unread+" "+t("chưa đọc","unread")}</p>}
    <ul>{rows?.value?.items.map(n=><li key={n.kind+":"+n.id}><strong>{n.title}</strong>
      <p>{n.creator_name} · {n.kind==="mention"?t("Nhắc đến bạn","Mentioned you"):t("Giao việc","Assigned task")}</p>
      <time dateTime={n.created_at}>{new Date(n.created_at).toLocaleString()}</time>{" "}
      {tools.edit && !n.read_at && <Button size="mini" disabled={write.busy || write.unknown}
        onClick={()=>{setSubmitted(n.kind+":"+n.id);void write.submit(async signal=>{
          const route=n.kind==="mention"?"/mentions/":"/notifications/";
          const receipt=await client.request<{read:boolean}>(base+route+encodeURIComponent(n.id)+"/read",{method:"POST",signal});
          if(receipt.read!==true)throw new Error("Unexpected read receipt");
        });}}>{t("Đánh dấu đã đọc","Mark as read")}</Button>}</li>)}</ul>
    <WriteFeedback write={write} tools={tools} readable={Boolean(rows?.value?.items.some(n=>n.kind+":"+n.id===submitted && n.read_at) && rows.tick===tools.tick)}/>
  </>;
}
