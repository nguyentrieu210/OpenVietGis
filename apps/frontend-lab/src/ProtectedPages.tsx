import {lazy,Suspense,useState} from "react";
import {Link,NavLink,Route,Routes,useNavigate,useParams} from "react-router-dom";
import {Alert,Button,Card,Empty,Input,Select,Spin,Tag} from "@openvietgis/ui-react/arco";
import {IconApps,IconArrowRight,IconBook,IconCompass,IconHome,IconSettings,IconUser,IconSafe,IconRefresh} from "@openvietgis/ui-react/arco-icons";
import {createOrganization,createProject,listMyOrganizations,listProjects,listOrganizationMembers,getEffectivePermissions,type CurrentUser,type MyOrganization,type Project} from "@openvietgis/client-sdk";
import {normalizeCommand} from "@openvietgis/ui-react/commands/discovery";
import {defaults,type Preferences} from "@openvietgis/ui-react/preferences/model";
import {apiClient} from "../../frontend/src/platform/web";
import {Brand} from "./Brand";
import {useSession} from "./session";
import {CreateDialog} from "./CreateDialog";
import {ReadFailure,useRead,type Load} from "./read";
import "./pages.css";

const NativeStyles=lazy(()=>import("./NativeStyles"));
const TeamAccess=lazy(()=>import("../../web-next/src/collaboration/TeamAccess").then(m=>({default:m.TeamAccess})));
const projectPath=(org:string,id:string)=>"/app/organizations/"+encodeURIComponent(org)+"/projects/"+encodeURIComponent(id)+"/spatial";
const labels={home:"Tổng quan",projects:"Dự án",account:"Tài khoản",settings:"Cài đặt",admin:"Quản trị"};
function Title({kicker,title,description}:{kicker:string;title:string;description:string}){return <div className="lab-page-heading"><span className="landing-kicker">{kicker}</span><h1>{title}</h1><p>{description}</p></div>}
function Projects({account,orgs,overview=false}:{account:CurrentUser;orgs:Load<MyOrganization[]>&{retry:()=>void};overview?:boolean}){
 const [selected,setSelected]=useState(""),[query,setQuery]=useState(""),[creating,setCreating]=useState<""|"org"|"project">("");
 const navigate=useNavigate(), {org:requestedOrg}=useParams();
 const organizations=orgs.kind==="ready"?orgs.data.filter(o=>!o.status||o.status==="active"):[];
 const org=requestedOrg?(organizations.some(o=>o.id===requestedOrg)?requestedOrg:""):(organizations.some(o=>o.id===selected)?selected:organizations[0]?.id??"");
 const projects=useRead(()=>org?listProjects(apiClient,org):Promise.resolve([] as Project[]),[] as Project[],[account.id,org]);
 const rows=projects.kind==="ready"?projects.data.filter(p=>p.organization_id===org&&p.status!=="deleted"&&normalizeCommand(p.name+" "+p.slug).includes(normalizeCommand(query))):[];
 if(requestedOrg&&orgs.kind==="ready"&&!org)return <ReadFailure status={403} retry={orgs.retry}/>;
 return <>
 <Title kicker={overview?"WORKSPACE / OVERVIEW":"WORKSPACE / PROJECTS"} title={overview?"Xin chào, "+account.display_name:"Dự án của bạn"} description="Dữ liệu tổ chức và dự án được đọc từ API OpenVietGIS theo phiên đăng nhập và quyền hiện hành."/>
 {overview&&<div className="lab-summary-grid"><Card><span>Tổ chức có thể truy cập</span><strong>{orgs.kind==="ready"?organizations.length:"—"}</strong></Card><Card><span>Dự án trong tổ chức đang chọn</span><strong>{projects.kind==="ready"?projects.data.filter(p=>p.organization_id===org&&p.status!=="deleted").length:"—"}</strong></Card><Card><span>Phiên xác thực</span><strong className="lab-session-ok">Đã xác nhận</strong></Card></div>}
 {orgs.kind==="loading"?<Spin tip="Đang tải tổ chức…"/>:orgs.kind==="error"?<ReadFailure status={orgs.status} retry={orgs.retry}/>:!organizations.length?<Card><Empty description="Tài khoản chưa có tổ chức khả dụng"/><Button type="primary" onClick={()=>setCreating("org")}>Tạo tổ chức</Button></Card>:<>
 <div className="lab-filter-row"><Select aria-label="Chọn tổ chức" value={org} onChange={id=>{setSelected(id);if(requestedOrg)navigate("/app/organizations/"+encodeURIComponent(id)+"/projects");}} options={organizations.map(o=>({label:o.name,value:o.id}))}/><Input value={query} allowClear onChange={setQuery} placeholder="Tìm dự án…" aria-label="Tìm dự án"/><Button icon={<IconRefresh/>} onClick={projects.retry}>Làm mới</Button><Button type="primary" onClick={()=>setCreating("project")}>Tạo dự án</Button><Button onClick={()=>setCreating("org")}>Tạo tổ chức</Button></div>
 {projects.kind==="loading"?<Spin tip="Đang tải dự án…"/>:projects.kind==="error"?<ReadFailure status={projects.status} retry={projects.retry}/>:<div className="lab-card-grid">{rows.map(p=><Card key={p.id} className="lab-project-card"><IconCompass className="lab-project-icon"/><h2>{p.name}</h2><Tag color={p.status==="active"?"green":"gray"}>{p.status}</Tag><p className="lab-muted">{p.slug}</p><Button type="primary" href={projectPath(org,p.id)}>Mở dự án <IconArrowRight/></Button></Card>)}{!rows.length&&<Card><Empty description="Không có dự án phù hợp"/></Card>}</div>}
 </>}
 {creating==="org"&&<CreateDialog title="Tạo tổ chức" close={()=>setCreating("")} create={async input=>{const created=await createOrganization(apiClient,input);setCreating("");setSelected(created.organization.id);orgs.retry();}}/>}
 {creating==="project"&&org&&<CreateDialog title="Tạo dự án" close={()=>setCreating("")} create={async input=>{const created=await createProject(apiClient,org,input);setCreating("");navigate(projectPath(org,created.id));}}/>}
 </>;
}
function Settings({preferences,onPreferences}:{preferences:Preferences;onPreferences:(p:Preferences)=>void}){
 const fields=[
   {key:"theme",label:"Giao diện",values:[["light","Sáng"],["dark","Tối"],["system","Theo hệ thống"]]},
   {key:"density",label:"Mật độ",values:[["compact","Gọn"],["comfortable","Thoáng"],["touch","Cảm ứng"]]},
   {key:"locale",label:"Ngôn ngữ",values:[["vi","Tiếng Việt"],["en","English"]]},
   {key:"motion",label:"Chuyển động",values:[["system","Theo hệ thống"],["reduce","Giảm chuyển động"]]},
   {key:"contrast",label:"Tương phản",values:[["normal","Chuẩn"],["high","Cao"]]}
 ] as const;
 return <><h1>Cài đặt giao diện</h1><Card className="lab-settings-card">{fields.map(({key,label,values})=><label key={key}>{label}
   <Select aria-label={label} value={preferences[key]} onChange={v=>onPreferences({...preferences,[key]:v})} options={values.map(([value,label])=>({value,label}))}/>
 </label>)}<Button onClick={()=>onPreferences({...defaults,theme:"light"})}>Khôi phục mặc định</Button></Card></>;
}
function Admin({account,orgs}:{account:CurrentUser;orgs:Load<MyOrganization[]>&{retry:()=>void}}){
 const {expire}=useSession();
 const [selected,setSelected]=useState("");
 const eligible=orgs.kind==="ready"?orgs.data.filter(o=>(!o.status||o.status==="active")&&(o.role==="owner"||o.role==="admin")):[];
 const org=eligible.find(o=>o.id===selected)??eligible[0];
 const detail=useRead(async()=>{
   if(!org)return null;
   await getEffectivePermissions(apiClient,org.id);
   const [members,projects]=await Promise.all([listOrganizationMembers(apiClient,org.id),listProjects(apiClient,org.id)]);
   return {members:members.filter(m=>m.organization_id===org.id),projects:projects.filter(p=>p.organization_id===org.id&&p.status==="active")};
 },null,[account.id,org?.id]);
 if(orgs.kind==="loading")return <Spin tip="Đang tải tổ chức…"/>;
 if(orgs.kind==="error")return <ReadFailure status={orgs.status} retry={orgs.retry}/>;
 return <><h1>Quản trị tổ chức</h1>{!org?<Alert type="warning" content="Bạn chưa có quyền quản trị tổ chức nào."/>:<>
   <Select aria-label="Tổ chức quản trị" value={org.id} onChange={setSelected} options={eligible.map(o=>({value:o.id,label:o.name}))}/>
   {detail.kind==="error"?<ReadFailure status={detail.status} retry={detail.retry}/>:detail.kind==="ready"&&detail.data?
   <Suspense fallback={<Spin/>}><NativeStyles/><TeamAccess key={org.id} client={apiClient} user={account} org={org} projects={detail.data.projects}
     projectId="" members={detail.data.members} onAuthError={expire} reloadMembers={detail.retry}/></Suspense>:<Spin/>}</>}</>;
}
function Organizations({orgs}:{orgs:Load<MyOrganization[]>&{retry:()=>void}}){
 const [creating,setCreating]=useState(false);
 return <><h1>Tổ chức</h1><div><Button type="primary" onClick={()=>setCreating(true)}>Tạo tổ chức</Button></div>
   {orgs.kind==="loading"?<Spin/>:orgs.kind==="error"?<ReadFailure status={orgs.status} retry={orgs.retry}/>:<div className="lab-card-grid">
    {orgs.data.filter(o=>!o.status||o.status==="active").map(o=><Card key={o.id}><h2>{o.name}</h2><p>{o.slug}</p><Button href={"/app/organizations/"+encodeURIComponent(o.id)+"/projects"}>Xem dự án</Button></Card>)}
    {!orgs.data.some(o=>!o.status||o.status==="active")&&<Empty description="Bạn chưa tham gia tổ chức nào"/>}
   </div>}
   {creating&&<CreateDialog title="Tạo tổ chức" close={()=>setCreating(false)} create={async input=>{await createOrganization(apiClient,input);setCreating(false);orgs.retry();}}/>}</>;
}
export default function ProtectedPages(props:{preferences:Preferences;onPreferences:(p:Preferences)=>void}){
 const {state}=useSession();
 if(!state.account||state.status!=="active")return null;
 return <Dashboard key={state.account.id} account={state.account} {...props}/>;
}
function Dashboard({preferences,onPreferences,account}:{preferences:Preferences;onPreferences:(p:Preferences)=>void;account:CurrentUser}){
 const {signOut}=useSession(),navigate=useNavigate();
 const orgs=useRead(()=>listMyOrganizations(apiClient),[] as MyOrganization[],[account.id]);
 const [signing,setSigning]=useState(false),[signError,setSignError]=useState(false);
 const exit=async()=>{setSigning(true);setSignError(false);try{const logoutUrl=await signOut();if(logoutUrl){window.location.replace(logoutUrl);return;}navigate("/",{replace:true});}catch{setSignError(true);}finally{setSigning(false);}};
 return <div className="lab-dashboard">
  <header className="lab-dashboard-header"><Brand/><span className="lab-header-spacer"/><span className="lab-account-name">{account.display_name}</span><Button type="outline" loading={signing} onClick={()=>void exit()}>Đăng xuất</Button></header>
  <div className="lab-dashboard-body"><aside className="lab-dashboard-sidebar"><div className="lab-sidebar-label">Không gian làm việc</div>{[[ "/app/home",labels.home,IconHome],["/app/organizations","Tổ chức",IconCompass],["/app/projects",labels.projects,IconApps],["/app/account",labels.account,IconUser],["/app/settings",labels.settings,IconSettings],["/app/admin",labels.admin,IconSafe]] .map(([href,label,Icon])=>{const ItemIcon=Icon as typeof IconHome;return <NavLink key={String(href)} end to={String(href)}><ItemIcon/>{String(label)}</NavLink>})}<div className="lab-sidebar-label">OPENVIETGIS</div><Link to="/app"><IconCompass/>Workbench</Link><Link to="/docs"><IconBook/>Tài liệu</Link></aside>
  <main className="lab-dashboard-content">{signError&&<Alert type="error" content="Không thể đăng xuất trên máy chủ. Hãy thử lại; chưa xác nhận phiên đã kết thúc."/>}<Routes>
    <Route path="home" element={<Projects account={account} orgs={orgs} overview/>}/><Route path="projects" element={<Projects account={account} orgs={orgs}/>}/><Route path="organizations" element={<Organizations orgs={orgs}/>}/><Route path="organizations/:org/projects" element={<Projects account={account} orgs={orgs}/>}/>
    <Route path="settings" element={<Settings preferences={preferences} onPreferences={onPreferences}/>}/><Route path="admin" element={<Admin account={account} orgs={orgs}/>}/>
    <Route path="*" element={<><Empty description="Không tìm thấy chức năng"/><Button href="/app">Về tổng quan</Button></>}/>
  </Routes></main></div>
 </div>;
}
