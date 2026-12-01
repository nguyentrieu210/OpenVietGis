import {useEffect,useState,type ReactNode} from "react";
import {Link,NavLink,Route,Routes,useLocation,useNavigate,useParams} from "react-router-dom";
import {Alert,Button,Card,Empty,Input,Select,Space,Spin,Tag,Descriptions} from "@openvietgis/ui-react/arco";
import {IconApps,IconArrowRight,IconBook,IconCompass,IconHome,IconSettings,IconUser,IconSafe,IconRefresh} from "@openvietgis/ui-react/arco-icons";
import {ApiError,listMyOrganizations,listProjects,getProject,listIdentityLinks,listOrganizationMembers,getEffectivePermissions,type CurrentUser,type MyOrganization,type Project,type IdentityLink,type OrganizationMembership} from "@openvietgis/client-sdk";
import {normalizeCommand} from "@openvietgis/ui-react/commands/discovery";
import type {Preferences} from "@openvietgis/ui-react/preferences/model";
import {apiClient} from "./api";
import {Brand} from "./Brand";
import {loginPath} from "./route-policy";
import {useSession} from "./session";
import "./pages.css";

type Load<T>={kind:"loading"|"ready"|"error";data:T;status?:number};
const failStatus=(e:unknown)=>e instanceof ApiError?e.status:0;
function useRead<T>(load:()=>Promise<T>,empty:T,dependencies:readonly unknown[]){
 const [rev,retry]=useState(0),scope=JSON.stringify([...dependencies,rev]);
 const [result,setResult]=useState<Load<T>&{scope:string}>({scope,kind:"loading",data:empty});
 useEffect(()=>{let alive=true;setResult({scope,kind:"loading",data:empty});load().then(data=>{if(alive)setResult({scope,kind:"ready",data});}).catch(e=>{if(alive)setResult({scope,kind:"error",data:empty,status:failStatus(e)});});return()=>{alive=false;};},[scope]);
 const scoped:Load<T>=result.scope===scope?result:{kind:"loading",data:empty};
 return {...scoped,retry:()=>retry(n=>n+1)};
}
const projectPath=(org:string,id:string)=>"/app/organizations/"+encodeURIComponent(org)+"/projects/"+encodeURIComponent(id);
const labels={home:"Tổng quan",projects:"Dự án",account:"Tài khoản",settings:"Cài đặt",admin:"Quản trị"};
function Title({kicker,title,description}:{kicker:string;title:string;description:string}){return <div className="lab-page-heading"><span className="landing-kicker">{kicker}</span><h1>{title}</h1><p>{description}</p></div>}
function ReadFailure({status,retry}:{status?:number;retry:()=>void}){const {refresh}=useSession();return <Alert type={status===403?"error":"warning"} title={status===403?"Không có quyền truy cập":status===404?"Không tìm thấy dữ liệu":"Không tải được dữ liệu"} content={<Space wrap><span>{status===403?"Máy chủ từ chối quyền đối với tài nguyên này.":status===404?"Tài nguyên không tồn tại hoặc không được phép hiển thị.":"Kiểm tra kết nối API và thử lại."}</span><Button size="small" onClick={()=>{if(status===401)void refresh();else retry();}}>Thử lại</Button></Space>}/>}
function Projects({account,orgs,overview=false}:{account:CurrentUser;orgs:Load<MyOrganization[]>&{retry:()=>void};overview?:boolean}){
 const [selected,setSelected]=useState(""),[query,setQuery]=useState("");
 const organizations=orgs.kind==="ready"?orgs.data.filter(o=>!o.status||o.status==="active"):[];
 const org=organizations.some(o=>o.id===selected)?selected:organizations[0]?.id??"";
 const projects=useRead(()=>org?listProjects(apiClient,org):Promise.resolve([] as Project[]),[] as Project[],[account.id,org]);
 const rows=projects.kind==="ready"?projects.data.filter(p=>p.organization_id===org&&p.status!=="deleted"&&normalizeCommand(p.name+" "+p.slug).includes(normalizeCommand(query))):[];
 return <>
 <Title kicker={overview?"WORKSPACE / OVERVIEW":"WORKSPACE / PROJECTS"} title={overview?"Xin chào, "+account.display_name:"Dự án của bạn"} description="Dữ liệu tổ chức và dự án được đọc từ API OpenVietGIS theo phiên đăng nhập và quyền hiện hành."/>
 {overview&&<div className="lab-summary-grid"><Card><span>Tổ chức có thể truy cập</span><strong>{orgs.kind==="ready"?organizations.length:"—"}</strong></Card><Card><span>Dự án trong tổ chức đang chọn</span><strong>{projects.kind==="ready"?projects.data.filter(p=>p.organization_id===org&&p.status!=="deleted").length:"—"}</strong></Card><Card><span>Phiên xác thực</span><strong className="lab-session-ok">Đã xác nhận</strong></Card></div>}
 {orgs.kind==="loading"?<Spin tip="Đang tải tổ chức…"/>:orgs.kind==="error"?<ReadFailure status={orgs.status} retry={orgs.retry}/>:!organizations.length?<Card><Empty description="Tài khoản chưa có tổ chức khả dụng"/><p className="lab-muted">Tham gia hoặc tạo tổ chức trong ứng dụng hiện hành. Frontend mới chưa tích hợp quy trình tạo tổ chức.</p></Card>:<>
 <div className="lab-filter-row"><Select aria-label="Chọn tổ chức" value={org} onChange={setSelected} options={organizations.map(o=>({label:o.name,value:o.id}))}/><Input value={query} allowClear onChange={setQuery} placeholder="Tìm dự án…" aria-label="Tìm dự án"/><Button icon={<IconRefresh/>} onClick={projects.retry}>Làm mới</Button></div>
 {projects.kind==="loading"?<Spin tip="Đang tải dự án…"/>:projects.kind==="error"?<ReadFailure status={projects.status} retry={projects.retry}/>:<div className="lab-card-grid">{rows.map(p=><Card key={p.id} className="lab-project-card"><IconCompass className="lab-project-icon"/><h2>{p.name}</h2><Tag color={p.status==="active"?"green":"gray"}>{p.status}</Tag><p className="lab-muted">{p.slug}</p><Button type="primary" href={projectPath(org,p.id)}>Mở dự án <IconArrowRight/></Button></Card>)}{!rows.length&&<Card><Empty description="Không có dự án phù hợp"/></Card>}</div>}
 </>}
 </>;
}
function ProjectPage({account}:{account:CurrentUser}){
 const params=useParams(),location=useLocation();
 const org=params.org??new URLSearchParams(location.search).get("organization")??"",id=params.project??params.id??"";
 const project=useRead(()=>org&&id?getProject(apiClient,org,id):Promise.resolve(null),null as Project|null,[account.id,org,id]);
 if(!org||!id)return <Alert type="warning" title="Thiếu phạm vi dự án" content={<><p>Cần định danh tổ chức và dự án. Không tự suy đoán tổ chức từ mã dự án.</p><Button href="/app/projects">Chọn dự án</Button></>}/>;
 if(project.kind==="loading")return <Spin tip="Đang xác minh quyền và dự án…"/>;
 if(project.kind==="error")return <ReadFailure status={project.status} retry={project.retry}/>;
 const p=project.data;
 if(!p||p.organization_id!==org||p.id!==id||p.status==="deleted")return <ReadFailure status={403} retry={project.retry}/>;
 return <><Title kicker="WORKSPACE / PROJECT" title={p.name} description="Đã đọc thông tin dự án thật từ API theo phạm vi tổ chức."/><Card><Descriptions column={1} data={[{label:"Mã dự án",value:p.id},{label:"Tổ chức",value:p.organization_id},{label:"Trạng thái",value:p.status},{label:"Slug",value:p.slug}]}/></Card><Alert type="info" title="Workbench mới chưa được nối với dự án này" content="Router và quyền truy cập đã có điểm tích hợp; chuyển đổi công cụ GIS/CAD, bản đồ dự án và chức năng lưu là phạm vi tiếp theo. Không mở bản đồ trống dưới danh nghĩa dự án thật."/><Button href="/app/projects">Về danh sách dự án</Button></>;
}
function Account({account}:{account:CurrentUser}){
 const links=useRead(()=>listIdentityLinks(apiClient),[] as IdentityLink[],[account.id]);
 return <><Title kicker="IDENTITY / ACCOUNT" title="Tài khoản" description="Thông tin xác nhận bởi phiên máy chủ."/><Card><Descriptions column={1} data={[{label:"Tên hiển thị",value:account.display_name},{label:"Email",value:account.email_snapshot??"Chưa có"},{label:"Mã tài khoản",value:account.id},{label:"Trạng thái",value:<Tag color="green">{account.status}</Tag>}]}/></Card><Card title="Danh tính đã liên kết">{links.kind==="loading"?<Spin/>:links.kind==="error"?<ReadFailure status={links.status} retry={links.retry}/>:links.data.length?links.data.map(l=><div key={l.id} className="lab-identity-row"><strong>{l.email_snapshot??l.issuer}</strong><Tag color={l.email_verified?"green":"gray"}>{l.email_verified?"Email đã xác minh":"Chưa xác minh email"}</Tag><small>{l.issuer}</small></div>):<Empty description="Không có liên kết danh tính"/>}</Card></>;
}
function Settings({preferences,onPreferences}:{preferences:Preferences;onPreferences:(p:Preferences)=>void}){
 return <><Title kicker="APPLICATION / SETTINGS" title="Cài đặt" description="Sử dụng cùng hệ thống preference và token Arco hiện có; không thay đổi dữ liệu dự án."/><Card className="lab-settings-card"><label>Giao diện<Select value={preferences.theme} onChange={v=>onPreferences({...preferences,theme:v})} options={[{value:"light",label:"Sáng"},{value:"dark",label:"Tối"},{value:"system",label:"Theo hệ thống"}]}/></label><label>Ngôn ngữ<Select value={preferences.locale} onChange={v=>onPreferences({...preferences,locale:v})} options={[{value:"vi",label:"Tiếng Việt"},{value:"en",label:"English"}]}/></label><label>Chuyển động<Select value={preferences.motion} onChange={v=>onPreferences({...preferences,motion:v})} options={[{value:"system",label:"Theo hệ thống"},{value:"reduce",label:"Giảm chuyển động"}]}/></label><Button onClick={()=>onPreferences({...preferences,theme:"light",locale:"vi",motion:"system"})}>Khôi phục tùy chọn giao diện</Button></Card></>;
}
function Admin({account,orgs}:{account:CurrentUser;orgs:Load<MyOrganization[]>&{retry:()=>void}}){
 const [selected,setSelected]=useState("");
 const eligible=orgs.kind==="ready"?orgs.data.filter(o=>(!o.status||o.status==="active")&&(o.role==="owner"||o.role==="admin")):[];
 const org=eligible.some(o=>o.id===selected)?selected:eligible[0]?.id??"";
 const members=useRead(async()=>{if(!org)return [] as OrganizationMembership[];await getEffectivePermissions(apiClient,org);return listOrganizationMembers(apiClient,org);},[] as OrganizationMembership[],[account.id,org]);
 return <><Title kicker="ORGANIZATION / ADMIN" title="Quản trị tổ chức" description="Chỉ hiển thị tổ chức có vai trò quản trị; API kiểm tra quyền thực tế trên từng yêu cầu."/>
 {orgs.kind==="loading"?<Spin/>:orgs.kind==="error"?<ReadFailure status={orgs.status} retry={orgs.retry}/>:!eligible.length?<Alert type="warning" content="Không có tổ chức mà bạn được phân vai trò Owner/Admin."/>:<><Select aria-label="Tổ chức quản trị" value={org} onChange={setSelected} options={eligible.map(o=>({value:o.id,label:o.name}))}/><Card title="Thành viên tổ chức">{members.kind==="loading"?<Spin/>:members.kind==="error"?<ReadFailure status={members.status} retry={members.retry}/>:members.data.length?<div className="lab-table-scroll"><table className="lab-table"><thead><tr><th>Mã người dùng</th><th>Vai trò</th><th>Trạng thái</th></tr></thead><tbody>{members.data.filter(m=>m.organization_id===org).map(m=><tr key={m.id}><td>{m.user_id}</td><td>{m.role}</td><td>{m.status}</td></tr>)}</tbody></table></div>:<Empty/>}</Card><p className="lab-muted">Màn quản trị đọc dữ liệu. Các thao tác thay đổi quyền/thành viên chưa được chuyển sang frontend mới.</p></>}
 </>;
}
export default function ProtectedPages(props:{preferences:Preferences;onPreferences:(p:Preferences)=>void}){
 const {state}=useSession();
 if(!state.account||state.status!=="active")return null;
 return <Dashboard key={state.account.id} account={state.account} {...props}/>;
}
function Dashboard({preferences,onPreferences,account}:{preferences:Preferences;onPreferences:(p:Preferences)=>void;account:CurrentUser}){
 const {signOut}=useSession(),navigate=useNavigate(),location=useLocation();
 const orgs=useRead(()=>listMyOrganizations(apiClient),[] as MyOrganization[],[account.id]);
 const [signing,setSigning]=useState(false),[signError,setSignError]=useState(false);
 const exit=async()=>{setSigning(true);setSignError(false);try{const logoutUrl=await signOut();if(logoutUrl){window.location.replace(logoutUrl);return;}navigate("/",{replace:true});}catch{setSignError(true);}finally{setSigning(false);}};
 return <div className="lab-dashboard">
  <header className="lab-dashboard-header"><Brand/><Tag>Frontend Lab</Tag><span className="lab-header-spacer"/><span className="lab-account-name">{account.display_name}</span><Button type="outline" loading={signing} onClick={()=>void exit()}>Đăng xuất</Button></header>
  <div className="lab-dashboard-body"><aside className="lab-dashboard-sidebar"><div className="lab-sidebar-label">WORKSPACE</div>{[[ "/app",labels.home,IconHome],["/app/projects",labels.projects,IconApps],["/app/account",labels.account,IconUser],["/app/settings",labels.settings,IconSettings],["/app/admin",labels.admin,IconSafe]] .map(([href,label,Icon])=>{const ItemIcon=Icon as typeof IconHome;return <NavLink key={String(href)} end to={String(href)}><ItemIcon/>{String(label)}</NavLink>})}<div className="lab-sidebar-label">OPENVIETGIS</div><Link to="/preview"><IconCompass/>Bản thử nghiệm UI</Link><Link to="/docs"><IconBook/>Tài liệu</Link></aside>
  <main className="lab-dashboard-content">{signError&&<Alert type="error" content="Không thể đăng xuất trên máy chủ. Hãy thử lại; chưa xác nhận phiên đã kết thúc."/>}<Routes>
    <Route index element={<Projects account={account} orgs={orgs} overview/>}/><Route path="projects" element={<Projects account={account} orgs={orgs}/>}/><Route path="projects/:id" element={<ProjectPage key={location.key} account={account}/>}/><Route path="organizations/:org/projects/:project/*" element={<ProjectPage key={location.key} account={account}/>}/>
    <Route path="account" element={<Account account={account}/>}/><Route path="settings" element={<Settings preferences={preferences} onPreferences={onPreferences}/>}/><Route path="admin" element={<Admin account={account} orgs={orgs}/>}/>
    <Route path="*" element={<><Empty description="Không tìm thấy chức năng"/><Button href="/app">Về tổng quan</Button></>}/>
  </Routes></main></div>
 </div>;
}
