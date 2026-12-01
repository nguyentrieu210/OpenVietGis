import {useEffect,useMemo,useRef,useState,type KeyboardEvent as ReactKeyboardEvent} from "react";
import {Button,Dropdown,Empty,Input,Menu,Modal,Trigger} from "@openvietgis/ui-react/arco";
import {IconApps,IconArrowRight,IconBook,IconCamera,IconClose,IconCode,IconCompass,IconDesktop,IconDown,IconDownload,IconGithub,IconHeart,IconLaunch,IconMenu,IconMobile,IconMoon,IconPublic,IconRobot,IconSearch,IconSun,IconTool,IconBranch,IconSafe} from "@openvietgis/ui-react/arco-icons";
import {searchCommands} from "@openvietgis/ui-react/commands/discovery";
import type {Preferences} from "@openvietgis/ui-react/preferences/model";
import {content,repository} from "../../web-next/src/public-site/release";
import {Brand} from "./Brand";
import {publicCutover,isProtectedPath,loginPath} from "./route-policy";
import {useNavigate,useLocation} from "react-router-dom";
import "./header.css";

const doc=(path:string)=>repository+"/blob/main/"+path;
type Lang=Preferences["locale"];
type Copy=Record<Lang,string>;
type Accent="arcoblue"|"cyan"|"purple"|"orange"|"green"|"magenta"|"blue";
type Entry={id:string;title:Copy;description:Copy;group:Copy;icon:typeof IconApps;accent:Accent;href?:string;action?:"workspace"|"donate";keywords?:string};
type Group={id:string;title:Copy;description:Copy;entries:Entry[]};
const c=(vi:string,en:string):Copy=>({vi,en});
const product=c("Sản phẩm","Products"),developers=c("Phát triển","Developers"),ecosystem=c("Hệ sinh thái","Ecosystem"),platform=c("Nền tảng","Platforms");
const visual={
  gis:{icon:IconCompass,accent:"arcoblue"},cad:{icon:IconTool,accent:"cyan"},"3d":{icon:IconApps,accent:"purple"},
  photo:{icon:IconCamera,accent:"orange"},field:{icon:IconMobile,accent:"green"},ai:{icon:IconRobot,accent:"magenta"},
  plugins:{icon:IconCode,accent:"blue"}
} as const;
export function featurePresentation(id:string){return visual[id as keyof typeof visual]??{icon:IconApps,accent:"arcoblue" as const};}
const capabilities:Entry[]=content.capabilities.map(v=>({id:"feature-"+v.id,title:v.title,description:v.summary,group:product,...featurePresentation(v.id),href:"/features#feature-"+v.id,keywords:v.platforms.join(" ")}));
const platforms:Entry[]=[
 {id:"webgis",title:c("WebGIS","WebGIS"),description:c("Mở bản đồ trên trình duyệt","Open maps in your browser"),group:platform,icon:IconPublic,accent:"arcoblue",href:"/app",keywords:"web login đăng nhập"},
 {id:"studio",title:c("Desktop Studio","Desktop Studio"),description:c("GIS, CAD và công cụ native","GIS, CAD and native tools"),group:platform,icon:IconDesktop,accent:"purple",href:"/download",keywords:"windows linux macos"},
 {id:"mobile",title:c("Mobile Survey","Mobile Survey"),description:c("Khảo sát và dữ liệu hiện trường","Field survey and data"),group:platform,icon:IconMobile,accent:"cyan",href:"/download",keywords:"android ios flutter gps gnss"},
 {id:"lab",title:c("Frontend Lab","Frontend Lab"),description:c("Thử giao diện mới · Preview","Try the new interface · Preview"),group:platform,icon:IconApps,accent:"arcoblue",action:"workspace",keywords:"workbench local giao diện"},
 {id:"downloads",title:c("Tải xuống","Downloads"),description:c("Kiểm tra bộ cài và phiên bản","Browse installers and releases"),group:platform,icon:IconDownload,accent:"green",href:"/download",keywords:"download installer setup"}
];
const developerEntries:Entry[]=[
 {id:"docs",title:c("Tài liệu","Documentation"),description:c("Hướng dẫn sử dụng và phát triển","User and developer guides"),group:developers,icon:IconBook,accent:"arcoblue",href:"/docs"},
 {id:"quickstart",title:c("Bắt đầu nhanh","Quickstart"),description:c("Khởi chạy và phát triển dự án","Start and develop the project"),group:developers,icon:IconCode,accent:"cyan",href:doc("docs/QUICKSTART.md")},
 {id:"sdk",title:c("Plugin SDK","Plugin SDK"),description:c("Xây dựng tiện ích mở rộng","Build extension modules"),group:developers,icon:IconApps,accent:"purple",href:doc("docs/partner-plugin-sdk.md")},
 {id:"api",title:c("API / MCP","API / MCP"),description:c("Kết nối hệ thống và công cụ","Integrate systems and tools"),group:developers,icon:IconTool,accent:"green",href:doc("docs/developer-integrations.md")},
 {id:"architecture",title:c("Kiến trúc","Architecture"),description:c("Một Core, nhiều nền tảng","One core, multiple platforms"),group:developers,icon:IconBranch,accent:"blue",href:"/docs"},
 {id:"source",title:c("Mã nguồn GitHub","GitHub source"),description:c("Khám phá mã nguồn mở","Explore the open source"),group:developers,icon:IconGithub,accent:"arcoblue",href:repository}
];
const ecosystemEntries:Entry[]=[
 {id:"market",title:c("Chợ ứng dụng","Plugin Marketplace"),description:c("Khám phá các plugin GIS","Explore GIS extensions"),group:ecosystem,icon:IconApps,accent:"purple",href:"/plugins"},
 {id:"house",title:c("Quản lý và đánh số nhà","House Numbering"),description:c("Plugin nghiệp vụ chính thức","Official domain plugin"),group:ecosystem,icon:IconCompass,accent:"cyan",href:"/plugins",keywords:"số nhà địa chỉ"},
 {id:"gallery",title:c("Giao diện thực tế","Product gallery"),description:c("Ảnh chụp GIS Studio thật","Actual GIS Studio screenshots"),group:ecosystem,icon:IconCamera,accent:"arcoblue",href:"/#workflow"},
 {id:"community",title:c("Cộng đồng","Community"),description:c("Cùng xây dựng OpenVietGIS","Build OpenVietGIS together"),group:ecosystem,icon:IconPublic,accent:"green",href:"/community"},
 {id:"feedback",title:c("Báo lỗi và đề xuất","Issues and feedback"),description:c("Gửi phản hồi trên GitHub","Share feedback on GitHub"),group:ecosystem,icon:IconSafe,accent:"orange",href:repository+"/issues"},
 {id:"donate",title:c("Ủng hộ dự án","Support the project"),description:c("Đóng góp tự nguyện","Voluntary donations"),group:ecosystem,icon:IconHeart,accent:"magenta",action:"donate"}
];
const groups:Group[]=[
 {id:"apps",title:c("Ứng dụng OpenVietGIS","OpenVietGIS apps"),description:c("Một sản phẩm, nhiều nền tảng","One product, multiple platforms"),entries:platforms},
 {id:"product",title:product,description:c("Công cụ địa không gian chuyên nghiệp","Professional spatial tools"),entries:capabilities},
 {id:"develop",title:developers,description:c("Tài liệu, SDK và tích hợp","Documentation, SDKs and integrations"),entries:developerEntries},
 {id:"ecosystem",title:ecosystem,description:c("Mở rộng cùng cộng đồng","Extend with the community"),entries:ecosystemEntries}
];
const entries=groups.flatMap(g=>g.entries);
const shortcuts=["lab","webgis","downloads","docs","market","gallery","feature-gis"];
type Props={preferences:Preferences;onPreferences:(p:Preferences)=>void;onOpenWorkspace:()=>void;onDonate:()=>void;modalBusy:boolean;authenticated?:boolean};
export default function LandingHeader({preferences,onPreferences,onOpenWorkspace,onDonate,modalBusy,authenticated=false}:Props){
 const navigate=useNavigate(),location=useLocation();
 const lang=preferences.locale,t=(vi:string,en:string)=>lang==="vi"?vi:en;
 const [open,setOpen]=useState<string|null>(null),[search,setSearch]=useState(false),[query,setQuery]=useState(""),[active,setActive]=useState(0),[mobile,setMobile]=useState(false);
 const searchTrigger=useRef<HTMLElement|null>(null),lastTrigger=useRef<HTMLElement|null>(null),restoreSearchFocus=useRef(true);
 const [hoverCapable,setHoverCapable]=useState(()=>window.matchMedia("(hover: hover) and (pointer: fine)").matches);
 const [systemReduced,setSystemReduced]=useState(()=>window.matchMedia("(prefers-reduced-motion: reduce)").matches);
 useEffect(()=>{
   const hover=window.matchMedia("(hover: hover) and (pointer: fine)");
   const motion=window.matchMedia("(prefers-reduced-motion: reduce)");
   const sync=()=>{setHoverCapable(hover.matches);setSystemReduced(motion.matches);};
   hover.addEventListener("change",sync);motion.addEventListener("change",sync);
   return()=>{hover.removeEventListener("change",sync);motion.removeEventListener("change",sync);};
 },[]);
 const reduced=preferences.motion==="reduce"||systemReduced;
 const isMac=/Mac|iPhone|iPad/i.test(navigator.platform);
 const results=useMemo(()=>query.trim()?searchCommands(entries.map(entry=>({entry,alias:entry.id,label:entry.title[lang],group:entry.group[lang],hint:entry.title.vi+" "+entry.title.en+" "+entry.description.vi+" "+entry.description.en+" "+(entry.keywords??"")})),query,{},12).map(result=>result.entry):shortcuts.flatMap(id=>entries.filter(e=>e.id===id)),[query,lang]);
 function openSearch(){
   searchTrigger.current=document.activeElement instanceof HTMLElement&&document.activeElement!==document.body?document.activeElement:document.querySelector<HTMLElement>(".ovg-header-search");
   restoreSearchFocus.current=true;
   setOpen(null);setMobile(false);setQuery("");setActive(0);setSearch(true);
 }
 function closeSearch(restore=true){restoreSearchFocus.current=restore;setSearch(false);}
 function restoreFocus(){if(restoreSearchFocus.current&&searchTrigger.current?.isConnected)searchTrigger.current.focus();}
 function activate(entry:Entry){
   setOpen(null);setMobile(false);closeSearch(false);
   if(entry.action==="workspace"){onOpenWorkspace();return;}
   if(entry.action==="donate"){onDonate();return;}
   if(entry.href?.startsWith("/")&&!entry.href.startsWith("//")){if(publicCutover&&isProtectedPath(entry.href)){if(authenticated)window.location.assign(entry.href);else navigate(loginPath(entry.href));}else navigate(entry.href);}
   else if(entry.href)window.location.assign(entry.href);
 }
 useEffect(()=>{
   const key=(event:KeyboardEvent)=>{
     if(event.isComposing||event.repeat)return;
     if((event.ctrlKey||event.metaKey)&&!event.altKey&&!event.shiftKey&&event.key.toLowerCase()==="k"){
       if(modalBusy)return;
       event.preventDefault();if(!search)openSearch();else document.getElementById("ovg-public-search-input")?.focus();return;
     }
     if(event.key==="Escape"&&search){event.preventDefault();event.stopPropagation();closeSearch();return;}
     if(event.key==="Escape"&&!search&&!modalBusy&&(open||mobile)){
       event.preventDefault();event.stopPropagation();setOpen(null);setMobile(false);lastTrigger.current?.focus();
     }
   };
   window.addEventListener("keydown",key,true);
   return()=>window.removeEventListener("keydown",key,true);
 },[open,mobile,search,modalBusy]);
 useEffect(()=>{if(modalBusy){setOpen(null);setMobile(false);}},[modalBusy]);
 function searchKeys(event:ReactKeyboardEvent<HTMLInputElement>){
    if(event.nativeEvent.isComposing)return;
    if(event.key==="ArrowDown"||event.key==="ArrowUp"){
      event.preventDefault();setActive(i=>results.length?(i+(event.key==="ArrowDown"?1:-1)+results.length)%results.length:0);
    }else if(event.key==="Enter"&&results[active]){event.preventDefault();activate(results[active]);}
 }
 useEffect(()=>{if(search)document.getElementById("ovg-search-result-"+active)?.scrollIntoView({block:"nearest"});},[active,search]);
 function menuKeys(event:ReactKeyboardEvent<HTMLDivElement>){
   const buttons=Array.from(event.currentTarget.querySelectorAll<HTMLButtonElement>(".ovg-mega-item"));
   const index=buttons.indexOf(document.activeElement as HTMLButtonElement);
   if(index<0||!buttons.length)return;
   const columns=getComputedStyle(event.currentTarget).gridTemplateColumns.split(" ").length;
   const delta:Record<string,number>={ArrowLeft:-1,ArrowRight:1,ArrowUp:-columns,ArrowDown:columns};
   if(!(event.key in delta)&&event.key!=="Home"&&event.key!=="End")return;
   event.preventDefault();
   const next=event.key==="Home"?0:event.key==="End"?buttons.length-1:(index+delta[event.key]+buttons.length)%buttons.length;
   buttons[next]?.focus();
 }
 function renderGroup(group:Group,switcher=false){
   const expanded=open===group.id;
   return <Trigger key={group.id} trigger={hoverCapable?["hover","click"]:"click"} position={switcher?"bl":"br"} popupAlign={{bottom:10}} autoFitPosition
     boundaryDistance={{left:12,bottom:12}} popupVisible={expanded}
     onVisibleChange={value=>{if(value&&(search||modalBusy))return;setOpen(prev=>value?group.id:prev===group.id?null:prev);}}
     mouseEnterDelay={0} mouseLeaveDelay={240} popupHoverStay mouseLeaveToClose
     clickToClose={!hoverCapable} clickOutsideToClose
     onClickOutside={()=>setOpen(prev=>prev===group.id?null:prev)} escToClose
     className="ovg-mega-popup" classNames="ovg-mega-motion" duration={reduced?0:{enter:300,exit:200,appear:300}}
     popup={()=> <div className={"ovg-mega-panel"+(switcher?" ovg-app-panel":"")} id={"ovg-menu-"+group.id} role="region" aria-label={group.title[lang]}>
       <div className="ovg-mega-heading"><strong>{group.title[lang]}</strong><span>{group.description[lang]}</span></div>
       <div className="ovg-mega-grid" onKeyDown={menuKeys}>{group.entries.map((entry,i)=><button key={entry.id} type="button" className="ovg-mega-item ovg-accent"
        data-accent={entry.accent} style={{"--entry-index":i} as React.CSSProperties} onClick={()=>activate(entry)}>
         <span className="ovg-entry-icon"><entry.icon/></span><span className="ovg-entry-copy"><strong>{entry.title[lang]}</strong><small>{entry.description[lang]}</small></span><IconArrowRight className="ovg-entry-arrow"/>
       </button>)}</div>
     </div>}>
      <Button type="text" className={switcher?"ovg-app-switcher":"ovg-nav-trigger"} aria-label={group.title[lang]} aria-expanded={expanded} aria-controls={"ovg-menu-"+group.id}
       onMouseEnter={e=>{if(hoverCapable)lastTrigger.current=e.currentTarget;}}
       onFocus={()=>{lastTrigger.current=document.activeElement instanceof HTMLElement?document.activeElement:null;}}
       onKeyDown={e=>{if(e.key==="ArrowDown"){e.preventDefault();setOpen(group.id);setTimeout(()=>document.querySelector<HTMLButtonElement>("#ovg-menu-"+group.id+" .ovg-mega-item")?.focus(),reduced?0:80);}}}
       icon={switcher?<IconApps/>:undefined}>{!switcher&&<>{group.title[lang]} <IconDown className="ovg-nav-chevron"/></>}</Button>
   </Trigger>;
 }
 useEffect(()=>{setOpen(null);setMobile(false);setSearch(false);},[location.pathname,location.search]);
 const nav=groups.slice(1);
 return <header className="landing-header ovg-header">
   <div className="landing-container landing-nav">
    <div className="ovg-header-brand">{renderGroup(groups[0],true)}<i className="ovg-header-divider"/><Brand/></div>
    <Button className="ovg-header-search" type="secondary" icon={<IconSearch/>} onClick={openSearch} aria-label={t("Tìm kiếm Ctrl K","Search Ctrl K")} aria-keyshortcuts="Control+K Meta+K">
      <span className="ovg-search-label">{t("Tìm kiếm","Search")}</span><span className="ovg-keycaps"><kbd>{isMac?"⌘":"Ctrl"}</kbd><kbd>K</kbd></span>
    </Button>
    <nav className="landing-main-nav" aria-label={t("Điều hướng chính","Main navigation")}>
      {nav.map(g=>renderGroup(g))}
      <Button className="ovg-nav-trigger ovg-download-nav" type="text" href="/download">{t("Tải xuống","Downloads")}</Button>
    </nav>
    <div className="landing-actions">
     <Button className="landing-github-button" type="text" href={repository} icon={<IconGithub/>} aria-label="GitHub"/>
     <Button className="landing-donate-button" type="text" icon={<IconHeart/>} onClick={onDonate} aria-label={t("Ủng hộ OpenVietGIS","Support OpenVietGIS")}>{t("Ủng hộ","Donate")}</Button>
     <Dropdown trigger="click" position="br" droplist={<Menu selectedKeys={[preferences.theme]} onClickMenuItem={key=>{if(key==="light"||key==="dark"||key==="system")onPreferences({...preferences,theme:key});}}><Menu.Item key="light">{t("Giao diện sáng","Light")}</Menu.Item><Menu.Item key="dark">{t("Giao diện tối","Dark")}</Menu.Item><Menu.Item key="system">{t("Theo hệ thống","System")}</Menu.Item></Menu>}>
      <Button type="text" icon={preferences.theme==="dark"?<IconMoon/>:<IconSun/>} aria-label={t("Chọn giao diện sáng tối","Choose color theme")}/>
     </Dropdown>
     <Button type="text" className="landing-language" aria-label={t("Chuyển sang tiếng Anh","Switch to Vietnamese")} onClick={()=>onPreferences({...preferences,locale:lang==="vi"?"en":"vi"})}>{lang==="vi"?"EN":"VI"}</Button>
     {!authenticated&&<Button className="landing-register" type="text" href="/register">{t("Đăng ký","Register")}</Button>}
     <Button className="landing-sign-in" type="primary" href={authenticated?"/app":"/login"} aria-label={authenticated?t("Mở không gian làm việc","Open workspace"):t("Đăng nhập","Sign in")}>{authenticated?t("Mở ứng dụng","Open app"):t("Đăng nhập","Sign in")}</Button>
     <Button className="landing-menu-toggle" type="text" icon={mobile?<IconClose/>:<IconMenu/>} aria-label={t("Menu điều hướng","Navigation menu")} aria-expanded={mobile} aria-controls="landing-mobile-nav"
      onClick={()=>{lastTrigger.current=document.activeElement instanceof HTMLElement?document.activeElement:null;setOpen(null);setMobile(v=>!v);}}/>
    </div>
   </div>
   {mobile&&<nav id="landing-mobile-nav" className="landing-mobile-nav" aria-label={t("Điều hướng di động","Mobile navigation")}>
     {[[ "/features",t("Sản phẩm","Products")],["/#workflow",t("Giao diện","Workspace")],["/download",t("Tải xuống","Downloads")],["/docs",t("Phát triển","Developers")],["/plugins","Plugin Marketplace"],["/community",t("Cộng đồng","Community")],["/changelog","Changelog"]].map(([href,label])=><a key={href} href={href} onClick={()=>setMobile(false)}>{label}</a>)}
     <a href={repository}>GitHub <IconLaunch/></a>
     <Button type="text" icon={<IconHeart/>} onClick={()=>{setMobile(false);onDonate();}}>{t("Ủng hộ dự án","Support the project")}</Button>
     <Button type="text" onClick={()=>onPreferences({...preferences,locale:lang==="vi"?"en":"vi"})}>{t("English","Tiếng Việt")}</Button>
     {!authenticated&&<Button type="text" href="/register">{t("Đăng ký","Register")}</Button>}<Button type="primary" href={authenticated?"/app":"/login"}>{authenticated?t("Mở ứng dụng","Open app"):t("Đăng nhập WebGIS","Sign in to WebGIS")}</Button>
   </nav>}
   <Modal visible={search} title={t("Tìm kiếm OpenVietGIS","Search OpenVietGIS")} footer={null} closable={false} focusLock escToExit autoFocus={false} alignCenter={false} maskClosable
    className="ovg-public-search-modal" wrapClassName="ovg-public-search-wrap" style={{width:640,maxWidth:"calc(100vw - 24px)",top:"12vh"}} onCancel={()=>closeSearch()}
    afterOpen={()=>{if(search)document.getElementById("ovg-public-search-input")?.focus();}} afterClose={restoreFocus}>
      <div className="ovg-search-top"><Input id="ovg-public-search-input" size="large" prefix={<IconSearch/>} allowClear autoComplete="off" placeholder={t("Tìm sản phẩm, tính năng, tài liệu…","Search products, features, docs…")}
        value={query} onChange={value=>{setQuery(value);setActive(0);}} onKeyDown={searchKeys} aria-label={t("Tìm kiếm OpenVietGIS","Search OpenVietGIS")}
        role="combobox" aria-autocomplete="list" aria-expanded={true} aria-controls="ovg-search-results" aria-activedescendant={results[active]?"ovg-search-result-"+active:undefined}/>
        <Button type="secondary" size="small" onClick={()=>closeSearch()} aria-label={t("Đóng tìm kiếm","Close search")}>Esc</Button>
      </div>
      <div className="ovg-search-caption" aria-live="polite">{query.trim()?t("Kết quả tìm kiếm","Search results")+" · "+results.length:t("Truy cập nhanh","Quick access")}</div>
      <div id="ovg-search-results" className="ovg-search-results" role="listbox" aria-label={t("Kết quả tìm kiếm","Search results")}>
       {results.length?results.map((entry,i)=><button key={entry.id} id={"ovg-search-result-"+i} type="button" role="option" aria-selected={active===i} tabIndex={-1} data-accent={entry.accent} className="ovg-search-result ovg-accent" onMouseMove={()=>setActive(i)} onClick={()=>activate(entry)}>
         <span className="ovg-entry-icon"><entry.icon/></span><span className="ovg-entry-copy"><strong>{entry.title[lang]}</strong><small>{entry.description[lang]}</small></span><span className="ovg-result-group">{entry.group[lang]}</span><IconArrowRight className="ovg-entry-arrow"/>
       </button>):<Empty description={t("Không tìm thấy kết quả","No results found")}/>}
      </div>
      <div className="ovg-search-footer"><span><kbd>↑</kbd><kbd>↓</kbd> {t("Di chuyển","Navigate")}</span><span><kbd>Enter</kbd> {t("Mở","Open")}</span><span><kbd>Esc</kbd> {t("Đóng","Close")}</span></div>
   </Modal>
 </header>;
}