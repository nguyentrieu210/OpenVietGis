// The verified old GIS workbench owns every authenticated normal workspace.
// New public landing/auth pages are loaded on a document boundary, so their
// session hook and CSS never compete with this existing protected router.
import {createContext,lazy,Suspense,useContext,useEffect} from "react";
import {createBrowserRouter,RouterProvider,Routes,Route,Navigate,useLocation,useMatch} from "react-router-dom";
import {Alert,Button,Spin,Space} from "@openvietgis/ui-react/arco";
import {SessionProvider,useSession} from "./session";
import {readWorkspace,handoffReturn} from "../../frontend/src/workspace-route";
import type {Preferences} from "@openvietgis/ui-react/preferences/model";

const UnifiedWorkspace=lazy(()=>import("./UnifiedWorkspace"));
const ProtectedPages=lazy(()=>import("./ProtectedPages"));
const loading=<main className="lab-loading" role="status"><Spin tip="OpenVietGIS"/></main>;

function PublicReturn({path}:{path:string}){
 useEffect(()=>{window.location.replace(path);},[path]);return loading;
}

type WorkspacePreferences={preferences:Preferences;onPreferences:(p:Preferences)=>void};
const Prefs=createContext<WorkspacePreferences|null>(null);
function LegacyRoute(){
 const {preferences,onPreferences}=useContext(Prefs)!;
 const {state,refresh}=useSession(),location=useLocation();
 const orgCatalog=useMatch("/app/organizations/:org/projects");
 const fullPath=location.pathname+location.search;
 const dashboard=!!orgCatalog||["/app/home","/app/projects","/app/organizations","/app/settings","/app/admin"].includes(location.pathname.replace(/\/$/,""));
 const workspace=readWorkspace(location.pathname);
 useEffect(()=>{if(state.status==="idle")void refresh();},[state.status,refresh]);
 if(!workspace)return <PublicReturn path={location.pathname==="/login"||location.pathname==="/register"?fullPath:"/"}/>;
 if(state.status==="idle"||state.status==="checking")return loading;
 if(state.status==="anonymous")return <PublicReturn path={"/login?next="+encodeURIComponent(handoffReturn(fullPath)??workspace.path)}/>;
 if(state.status!=="active"||!state.account)return <main className="lab-loading"><section>
  <h1>{state.status==="disabled"?"Tài khoản không có quyền truy cập":"Chưa kết nối dịch vụ"}</h1>
  <Alert type="warning" content="Không xác nhận được phiên đăng nhập. Dữ liệu dự án vẫn được khóa."/>
  <Space wrap><Button type="primary" onClick={()=>void refresh()}>Thử lại</Button><Button href={"/login?next="+encodeURIComponent(workspace.path)}>Đăng nhập</Button><Button href="/">Trang chủ</Button></Space>
 </section></main>;
 return <div className="ovg-arco-theme" data-router-owner="legacy-restore"><Suspense fallback={loading}>
  <Routes>
   <Route path="/workbench" element={<Navigate replace to="/app"/>}/>
   <Route path="/app/*" element={dashboard?<ProtectedPages preferences={preferences} onPreferences={onPreferences}/>:<UnifiedWorkspace/>}/>
   <Route path="*" element={<PublicReturn path="/"/>}/>
  </Routes>
 </Suspense></div>;
}

const router=createBrowserRouter([{path:"*",element:<SessionProvider><LegacyRoute/></SessionProvider>}]);
export default function LegacyWorkspace(props:WorkspacePreferences){
 return <Prefs.Provider value={props}><RouterProvider router={router}/></Prefs.Provider>;
}
