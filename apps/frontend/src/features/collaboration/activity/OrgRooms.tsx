import {useCallback,useEffect,useState} from "react";
import {Button} from "@openvietgis/ui-react/arco";
import {RoomDraftStore} from "../../../../../web-next/src/collaboration/chat-draft-store";
import {useRead,useWrite,type Tools} from "./data";

type Room={id:string;name:string;kind:"org"|"group"|"direct";member_count:number;unread:number};
type RoomMessage={id:string;author_id:string;author_name:string;body:string;created_at:string;attachments:{id:string}[]};

export function OrgRooms({tools}:{tools:Tools}) {
  const {scope:{client,project,accountId},t}=tools;
  const [roomId,setRoomId]=useState("");
  const [epoch,change]=useState(0),[revoked,setRevoked]=useState(false);
  const [drafts]=useState(()=>new RoomDraftStore<string>(()=>""));
  const [,render]=useState(0);
  const refresh=useCallback(()=>change(n=>n+1),[]);
  const deny=useCallback(()=>{drafts.clear();setRoomId("");setRevoked(true);},[drafts]);
  const orgTools={...tools,tick:epoch,refresh,deny,edit:!revoked};
  const base="/organizations/"+encodeURIComponent(project.organization_id)+"/chat";
  const rooms=useRead(String(revoked),async signal=>{
    if(revoked)return [];
    return (await client.request<{items:Room[]}>(base+"/rooms",{signal})).items;
  },orgTools);
  useEffect(()=>{
    if(rooms?.value)drafts.retain(new Set(rooms.value.map(r=>r.id)));
  },[rooms,drafts]);
  const room=rooms?.value?.find(r=>r.id===roomId);
  const roomPath=base+"/rooms/"+encodeURIComponent(roomId);
  const messages=useRead(room?.id ?? "",async signal=>room ?
    (await client.request<{items:RoomMessage[]}>(roomPath+"/messages?limit=50",{signal})).items : [],orgTools);
  useEffect(()=>{
    if(revoked)return;
    const stream=new EventSource(client.url(base+"/events"),{withCredentials:true});
    let timer:ReturnType<typeof setTimeout>|undefined;
    const queue=()=>{if(timer===undefined)timer=setTimeout(()=>{timer=undefined;refresh();},250);};
    stream.addEventListener("ready",queue);
    stream.addEventListener("chat",queue);
    stream.addEventListener("contacts",queue);
    stream.addEventListener("revoked",()=>{stream.close();deny();});
    stream.onerror=queue;
    return ()=>{stream.close();clearTimeout(timer);};
  },[client,base,revoked,deny,refresh]);
  const write=useWrite(orgTools,false,async signal=>{
    if(!room)return false;
    const fresh=await client.request<{items:Room[]}>(base+"/rooms",{signal});
    return fresh.items.some(r=>r.id===room.id);
  });
  const [matches,setMatches]=useState<((m:RoomMessage)=>boolean)|null>(null);
  const draft=drafts.get(roomId);
  if(revoked)return <p role="alert">{t("Quyền vào phòng đã thay đổi.","Room access has changed.")}{" "}
    <Button size="mini" onClick={()=>setRevoked(false)}>{t("Tải lại các phòng","Reload rooms")}</Button></p>;
  return <>
    <div className="activity-row"><label>{t("Phòng tổ chức","Organization room")}<select value={room?.id ?? ""}
      disabled={write.busy || write.unknown} onChange={e=>setRoomId(e.target.value)}>
      <option value="">{t("Chọn phòng","Select room")}</option>{rooms?.value?.map(r=>
        <option key={r.id} value={r.id}>{r.name}{r.unread ? " · "+r.unread : ""}</option>)}
    </select></label><Button size="mini" onClick={refresh}>{t("Tải các phòng","Refresh rooms")}</Button></div>
    {rooms?.error && <p role="alert">{rooms.error}</p>}
    {room && <><p>{room.member_count} {t("thành viên","members")}</p>
      {messages?.error && <p role="alert">{messages.error}</p>}
      {!messages && <p>{t("Đang tải…","Loading…")}</p>}
      <ul aria-live="polite">{messages?.value?.map(m=><li key={m.id}><strong>{m.author_name}</strong>{" "}
        <time dateTime={m.created_at}>{new Date(m.created_at).toLocaleString()}</time><p>{m.body}</p>
        {m.attachments?.length>0 && <small>{m.attachments.length} {t("tệp đính kèm","attachments")}</small>}</li>)}</ul>
      {messages?.value?.length===0 && <p>{t("Chưa có tin nhắn.","No messages yet.")}</p>}
      <form onSubmit={e=>{
        e.preventDefault();
        if(!draft.trim() || !messages?.value)return;
        const known=new Set(messages.value.map(m=>m.id));
        setMatches(()=> (m:RoomMessage)=>!known.has(m.id) && m.author_id===accountId && m.body===draft.trim());
        void write.submit(async signal=>{
          const receipt=await client.request<RoomMessage>(roomPath+"/messages",{method:"POST",signal,body:JSON.stringify({body:draft.trim()})});
          if(!receipt.id || receipt.author_id!==accountId || receipt.body!==draft.trim())throw new Error("Unexpected room receipt");
        },()=>{drafts.remove(roomId);render(n=>n+1);});
      }}><label>{t("Tin nhắn phòng","Room message")}<textarea rows={2} maxLength={4000} disabled={write.busy || write.unknown} value={draft}
        onChange={e=>{drafts.update(roomId,()=>e.target.value);render(n=>n+1);}}/></label>
        <Button size="mini" type="primary" htmlType="submit" disabled={!draft.trim() || !messages?.value || write.busy || write.unknown}>{t("Gửi","Send")}</Button>
      </form></>}
    {write.error && <p role="alert">{write.error}</p>}
    {write.unknown && <Button size="mini" disabled={!matches || !messages?.value?.some(matches) || messages.tick!==epoch || !room} onClick={write.acknowledge}>
      {t("Xác nhận tin nhắn khớp trong phòng","Confirm matching room message")}
    </Button>}
  </>;
}
