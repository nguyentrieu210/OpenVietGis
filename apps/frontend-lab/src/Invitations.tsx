import {useRef,useState} from "react";
import {Alert,Button,Card,Empty,Input,Popconfirm,Select,Spin,Tag} from "@openvietgis/ui-react/arco";
import {emailInvitation,listProjects,loadCsrfToken,revokeInvitation,type EmailInvitationCreate,type MyOrganization,type Project} from "@openvietgis/client-sdk";
import {apiClient} from "./api";
import {failStatus,ReadFailure,useRead} from "./read";
import {useSession} from "./session";

type Role=NonNullable<EmailInvitationCreate["organization_role"]>;
type Access="viewer"|"contributor"|"editor"|"manager";
type Row={id:string;email:string;organization_role:string;project_id:string|null;resource_role:string|null;status:string;expires_at:string;created_at:string};
const labels:Record<string,string>={guest:"Khách",member:"Thành viên",admin:"Quản trị viên",owner:"Chủ sở hữu",viewer:"Xem dữ liệu",contributor:"Đóng góp",editor:"Biên tập",manager:"Quản lý",pending:"Chờ tham gia",accepted:"Đã tham gia",revoked:"Đã thu hồi",expired:"Hết hạn"};
const options=(values:readonly string[])=>values.map(value=>({value,label:labels[value]??value}));

/** Email invitations of one organization. Mount with the organization as key so a draft never changes scope. */
export function Invitations({account,org}:{account:string;org:MyOrganization}){
 const {refresh}=useSession();
 const rows=useRead(()=>apiClient.request<Row[]>("/organizations/"+encodeURIComponent(org.id)+"/invitations"),[] as Row[],[account,org.id]);
 const projects=useRead(()=>listProjects(apiClient,org.id),[] as Project[],[account,org.id]);
 const active=projects.data.filter(p=>p.organization_id===org.id&&p.status==="active");
 const [email,setEmail]=useState(""),[role,setRole]=useState<Role>("guest"),[project,setProject]=useState(""),[access,setAccess]=useState<Access>("viewer");
 const [busy,setBusy]=useState(false),[notice,setNotice]=useState<{type:"success"|"error";text:string}|null>(null),flight=useRef(false);
 const recipient=email.trim().toLowerCase();
 const duplicate=rows.data.some(r=>r.status==="pending"&&r.email===recipient);
 const valid=recipient.length<=254&&/^[^\s@]+@[^\s@]+$/.test(recipient);
 const act=async(work:()=>Promise<void>,failure:(status:number)=>string)=>{
  if(flight.current)return;
  flight.current=true;setBusy(true);setNotice(null);
  try{await loadCsrfToken(apiClient);await work();}
  catch(e){const status=failStatus(e);if(status===401)void refresh();setNotice({type:"error",text:failure(status)});}
  // The list is re-read even after a failure: the server may have recorded the change.
  finally{flight.current=false;setBusy(false);rows.retry();}
 };
 const send=()=>{if(!valid||duplicate)return;void act(async()=>{
  const result=await emailInvitation(apiClient,org.id,{email:recipient,organization_role:role,resource_grant:project?{scope_kind:"project",project_id:project,role:access}:null});
  if(result.delivery==="accepted_by_provider"){setEmail("");setNotice({type:"success",text:"Đã gửi lời mời tới "+recipient+". Chờ người nhận tham gia."});}
  else setNotice({type:"error",text:result.delivery==="rejected"?"Dịch vụ email từ chối gửi. Hãy thu hồi lời mời rồi mời lại.":"Chưa xác định được trạng thái gửi. Kiểm tra hộp thư trước khi mời lại."});
 },status=>status===403?"Bạn không có quyền mời thành viên.":status===503?"Dịch vụ email chưa cấu hình.":"Không thể xác nhận yêu cầu gửi.");};
 const revoke=(row:Row)=>act(async()=>{await revokeInvitation(apiClient,org.id,row.id);setNotice({type:"success",text:"Đã thu hồi lời mời."});},()=>"Không thể thu hồi. Lời mời có thể đã được sử dụng.");
 return <Card title="Mời thành viên"><div className="lab-layer-data">
  <p className="lab-muted">Lời mời qua email có hiệu lực 48 giờ.</p>
  <div className="lab-filter-row">
   <Input type="email" aria-label="Email người nhận" placeholder="ten@congty.vn" maxLength={254} value={email} disabled={busy} onChange={setEmail} onPressEnter={send}/>
   <Select aria-label="Vai trò tổ chức" value={role} disabled={busy} onChange={setRole} options={options(org.role==="owner"?["guest","member","admin"]:["guest","member"])}/>
   <Select aria-label="Dự án" value={project||"organization"} disabled={busy} loading={projects.kind==="loading"} onChange={(value:string)=>setProject(value==="organization"?"":value)} options={[{value:"organization",label:"Chỉ tổ chức"},...active.map(p=>({value:p.id,label:p.name}))]}/>
   {project&&<Select aria-label="Quyền dự án" value={access} disabled={busy} onChange={setAccess} options={options(["viewer","contributor","editor","manager"])}/>}
   <Button type="primary" loading={busy} disabled={!valid||duplicate} onClick={send}>Gửi lời mời</Button>
  </div>
  {projects.kind==="error"&&<ReadFailure status={projects.status} retry={projects.retry}/>}
  {duplicate&&<p className="lab-muted">Email này đã có lời mời đang chờ. Thu hồi lời mời cũ nếu cần gửi lại.</p>}
  {notice&&<Alert type={notice.type} content={notice.text}/>}
  {rows.kind==="loading"?<Spin/>:rows.kind==="error"?<ReadFailure status={rows.status} retry={rows.retry}/>:!rows.data.length?<Empty description="Chưa có lời mời"/>:<div className="lab-table-scroll"><table className="lab-table"><thead><tr><th>Email</th><th>Quyền</th><th>Trạng thái</th><th>Thao tác</th></tr></thead><tbody>{rows.data.map(r=><tr key={r.id}><td>{r.email}</td><td>{labels[r.organization_role]??r.organization_role}{r.project_id?" · "+(active.find(p=>p.id===r.project_id)?.name??"Dự án")+" · "+(labels[r.resource_role??""]??""):""}</td><td><Tag color={r.status==="pending"?"arcoblue":r.status==="accepted"?"green":"gray"}>{labels[r.status]??r.status}</Tag></td><td>{r.status==="pending"&&<Popconfirm title={"Thu hồi lời mời của "+r.email+"?"} okText="Thu hồi" cancelText="Hủy" onOk={()=>revoke(r)}><Button size="small" status="danger" disabled={busy}>Thu hồi</Button></Popconfirm>}</td></tr>)}</tbody></table></div>}
 </div></Card>;
}
