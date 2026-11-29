import React,{useEffect,useRef,useState} from "react";
import {getCurrentUser} from "@openvietgis/client-sdk";
import {Brand} from "./Brand";
import {PublicSite} from "./public-site/PublicSite";
import "./landing.css";
import "./qgis-landing.css";
import "./qgis-donate-inline.css";
import "./qgis-home-fidelity.css";
import "./qgis-motion.css";
import "./qgis-founders.css";
import "./qgis-poster-hero.css";

import {apiClient as client} from "./workbenches/app/api";
// The dev preview (/devui/) keeps its own path so a reload stays on the preview build.
import {workspaceEntryPath} from "./route-compat";
export const appPath=workspaceEntryPath(location.pathname);
const authReturnPath=()=>appPath+(appPath.includes("?")?"&":"?")+"auth_complete=1";
const loginUrl=(provider:string)=>"/api/v1/auth/login/"+encodeURIComponent(provider)+"?return_to="+encodeURIComponent(authReturnPath())+"&prompt=login";
type Mode="login"|"register";

type MapLayer="boundary"|"road"|"point";
function MapPreview(){
 const [layers,setLayers]=useState<Record<MapLayer,boolean>>({boundary:true,road:true,point:true});
 const [selected,setSelected]=useState(true);
 const toggle=(layer:MapLayer)=>setLayers(v=>({...v,[layer]:!v[layer]}));
 const entries:[MapLayer,string,string][]=[["boundary","Ranh giới","#5ce0c5"],["road","Tuyến đường","#f7c86d"],["point","Điểm dữ liệu","#62aaff"]];
 const points=Array.from({length:77},(_,i)=>{const x=214+(i*73%315),y=68+(i*47%254);return{x,y}});
 return <div className="map-showcase">
 <div className="showcase-halo" aria-hidden="true"/>
 <div className="showcase-window">
  <div className="showcase-header"><div className="showcase-brand"><img src={import.meta.env.PROD?"/brand/ovg-mark.png":import.meta.env.BASE_URL+"brand/ovg-mark.png"} alt="" width="28" height="28"/><span><b>OpenVietGIS</b><small>Workspace</small></span></div><span className="showcase-project"><i/> Dự án không gian</span><span className="showcase-avatar">OV</span></div>
  <div className="showcase-body">
   <aside className="showcase-sidebar"><div className="showcase-aside-title"><span>LỚP DỮ LIỆU</span><b>＋</b></div><div className="showcase-group"><span>⌄</span> Dữ liệu khảo sát</div>{entries.map(([layer,label,color])=><button className={"showcase-layer "+(!layers[layer]?"off":"")} key={layer} aria-pressed={layers[layer]} aria-label={"Hiển thị "+label} onClick={()=>toggle(layer)}><span className="showcase-check">{layers[layer]?"✓":""}</span><i style={{background:color}}/>{label}</button>)}<div className="showcase-basemap"><span>◉</span><span>Bản đồ nền<small>WGS 84</small></span></div><span className="showcase-aside-footer">Bấm layer để trải nghiệm</span></aside>
   <div className="showcase-map">
    <svg className="showcase-svg" viewBox="0 0 600 430" preserveAspectRatio="xMidYMid slice" role="img" aria-label="Bản đồ minh họa với ranh giới, đường giao thông và điểm khảo sát">
     <defs><pattern id="overview-grid" width="27" height="27" patternUnits="userSpaceOnUse"><path d="M0 27V0H27" fill="none" stroke="#29444c" strokeWidth=".55"/></pattern><pattern id="overview-parcels" width="42" height="27" patternUnits="userSpaceOnUse" patternTransform="rotate(-18)"><rect x="3" y="3" width="15" height="21" rx="1" fill="#29434a" stroke="#41606a" strokeWidth=".45"/><rect x="21" y="3" width="18" height="21" rx="1" fill="#273f47" stroke="#41606a" strokeWidth=".45"/></pattern><linearGradient id="mapfade" x1="0" x2="1" y1="0" y2="1"><stop offset="0" stopColor="#182d39"/><stop offset="1" stopColor="#1b363d"/></linearGradient><clipPath id="city-clip"><path d="M0 0H600V430H0Z"/></clipPath></defs>
     <rect width="600" height="430" fill="url(#mapfade)"/><rect width="600" height="430" fill="url(#overview-grid)"/>
     <g clipPath="url(#city-clip)" opacity=".9"><path d="M0 0H470L560 80 540 198 600 320V430H90L0 313Z" fill="url(#overview-parcels)"/><path d="M0 75C107 32 181 47 230 86S277 166 353 166 490 56 650 92" stroke="#102b38" strokeWidth="55" fill="none"/><path d="M0 75C107 32 181 47 230 86S277 166 353 166 490 56 650 92" stroke="#27546a" strokeWidth="40" fill="none"/><path d="M0 305C100 340 167 285 205 286S265 343 306 455" stroke="#19333e" strokeWidth="18" fill="none"/><path d="M0 305C100 340 167 285 205 286S265 343 306 455" stroke="#274c5b" strokeWidth="11" fill="none"/>
      <g fill="none" stroke="#4c5f60" strokeWidth="5"><path d="M65 0L119 102 181 151 252 236 319 327 340 430"/><path d="M0 210L117 153 226 191 319 230 480 196 600 218"/><path d="M0 365L161 312 226 191 300 94 322 0"/><path d="M381 0L423 107 401 226 475 329 586 430"/><path d="M0 115L117 153 186 121 300 94 423 107 600 145"/><path d="M0 260L105 243 239 276 388 311 600 296"/><path d="M160 0L181 151 105 243 110 430"/><path d="M600 55L512 125 480 196 475 329 600 374"/></g>
      <g fill="none" stroke="#70827c" strokeWidth="1.5" opacity=".65"><path d="M30 0L77 108 133 225 196 320 230 430"/><path d="M0 175L145 112 249 131 351 218 438 271 600 260"/><path d="M260 0L259 105 298 181 367 254 402 430"/><path d="M0 392L154 374 270 349 426 373 600 349"/></g></g>
     {layers.boundary&&<g data-swarm-layer="boundary" stroke="#5ce0c5" strokeWidth="2" strokeLinejoin="round"><path d="M172 90L260 60 327 104 315 171 239 207 181 165Z" fill="#5ce0c523"/><path d="M327 104L423 94 502 146 479 224 388 254 315 171Z" fill="#53b2d92c" stroke="#6fb8e8"/><path d="M239 207L315 171 388 254 352 336 240 344 187 274Z" fill="#36bba52e"/><path d="M388 254L479 224 533 288 508 357 423 380 352 336Z" fill="#d6b76a2b" stroke="#dbb96c"/><path d="M172 90L260 60 327 104 423 94 502 146 479 224 533 288 508 357 423 380 352 336 240 344 187 274 181 165Z" fill="none" stroke="#71edca" strokeWidth="3"/></g>}
     {layers.road&&<g data-swarm-layer="road" fill="none" strokeLinecap="round" strokeLinejoin="round"><path d="M136 155L237 209 315 171 424 110 502 145" stroke="#e8ba62" strokeWidth="4.5"/><path d="M237 209L254 277 353 333 423 380" stroke="#e8ba62" strokeWidth="4"/><path d="M315 171L388 254 479 224" stroke="#f7c86d" strokeWidth="3.4" strokeDasharray="5 5"/></g>}
     {layers.point&&<g data-swarm-layer="point" fill="#67b6ff" stroke="#193e53" strokeWidth="1.1">{points.filter(p=>p.x<515&&p.y>78&&p.y<330).map((p,i)=><circle key={i} cx={p.x} cy={p.y} r={i%7===0?4.1:2.6} opacity={.68+i%3*.13}/>)}</g>}
     {layers.point&&<g onClick={()=>setSelected(v=>!v)} role="button" tabIndex={0} aria-label="Chọn điểm minh họa" onKeyDown={e=>{if(e.key==="Enter"||e.key===" "){e.preventDefault();setSelected(v=>!v)}}} className="showcase-select-point"><circle cx="315" cy="171" r="16" fill="#f5d47828" stroke="#f5d478" strokeWidth="1.5"/><circle cx="315" cy="171" r="6.5" fill="#f5d478" stroke="#142b37" strokeWidth="2.5"/></g>}
     <g transform="translate(35 387)" fill="#bdcdd0" fontSize="10"><text y="-7">0</text><text x="67" y="-7">100 m</text><path d="M0 0H80M0 -3V3M40 -3V3M80 -3V3" stroke="#c2cfd2" strokeWidth="1.5" fill="none"/></g>
    </svg>
    <div className="showcase-map-toolbar" aria-hidden="true"><span>⌕</span><span>⊕</span><span>▱</span></div><span className="showcase-coord">N <b>↑</b> · EPSG:4326</span>
    {selected&&layers.point&&<div className="showcase-inspector"><div><span className="showcase-inspector-dot"/><b>Đối tượng đã chọn</b></div><p>Điểm khảo sát minh họa</p><span>Hình học <strong>Point</strong></span></div>}
   </div>
  </div>
  <div className="showcase-status"><span><i/> {Object.values(layers).filter(Boolean).length} lớp hiển thị</span><span>Minh họa tương tác · Không chứa dữ liệu thật</span></div>
 </div>
 <div className="showcase-float"><span><svg viewBox="0 0 24 24"><path d="M12 3 3 7.5 12 12l9-4.5L12 3ZM3 12l9 4.5 9-4.5M3 16.5l9 4.5 9-4.5"/></svg></span><div><b>Làm việc theo layer</b><small>Bật, tắt và chọn trực tiếp</small></div></div>
 </div>;
}

export function AuthComplete(){
 const [status,setStatus]=useState("Đang hoàn tất đăng nhập…");
 useEffect(()=>{const passwordResult=new URLSearchParams(location.search).get("password_result");if(passwordResult){if(window.parent!==window){window.parent.postMessage({type:"ovg:password-result",result:passwordResult},window.location.origin);setStatus("Đã hoàn tất yêu cầu đổi mật khẩu.")}else window.location.replace(appPath+"?password_result="+encodeURIComponent(passwordResult));return}let active=true;getCurrentUser(client).then(()=>{if(!active)return;setStatus("Đăng nhập thành công");if(window.parent!==window)window.parent.postMessage({type:"ovg:auth-complete"},window.location.origin);else if(window.opener)try{window.opener.postMessage({type:"ovg:auth-complete"},window.location.origin)}catch{};if(window.parent===window){window.location.replace(appPath)}}).catch(()=>{if(active)setStatus("Không thể xác nhận phiên. Vui lòng thử lại.")});return()=>{active=false}},[]);
 return <main className="auth-complete"><Brand/><p>{status}</p><a href={appPath} target="_top">Mở không gian làm việc →</a></main>
}

export function Landing({provider,error,invitation,authenticated,onAuth,onWorkspace,onDismissInvitation}:{provider?:string;error:string;invitation:boolean;authenticated:boolean;onAuth:()=>Promise<boolean>;onWorkspace:()=>void;onDismissInvitation:()=>void}){
 const [mode,setMode]=useState<Mode|null>(null),[notice,setNotice]=useState(()=>new URLSearchParams(location.search).has("auth_cancelled")?"Đã hủy đăng nhập. Bạn có thể thử lại.":""),[copyNotice,setCopyNotice]=useState(""),[frameHeight,setFrameHeight]=useState(456);
 const dialog=useRef<HTMLDialogElement>(null),donateDialog=useRef<HTMLDialogElement>(null),frame=useRef<HTMLIFrameElement>(null),requested=useRef(false),pending=useRef(false),lastTrigger=useRef<HTMLElement|null>(null);
 const showDonate=()=>{setCopyNotice("");donateDialog.current?.showModal()};
 const copyAccount=async()=>{try{await navigator.clipboard.writeText("1058884065355");setCopyNotice("Đã sao chép số tài khoản.")}catch{setCopyNotice("Hãy chọn và sao chép số tài khoản bên dưới.")}};
 const open=(next:Mode)=>{if(authenticated){onWorkspace();return}lastTrigger.current=document.activeElement as HTMLElement;requested.current=false;setNotice("");setFrameHeight(next==="register"?620:456);setMode(next)};
 const close=()=>{setMode(null);setNotice("");lastTrigger.current?.focus()};
 useEffect(()=>{if(invitation&&!authenticated){requested.current=false;setMode("login")}},[invitation,authenticated]);
 useEffect(()=>{if(mode){if(!dialog.current?.open)dialog.current?.showModal()}else if(dialog.current?.open)dialog.current.close()},[mode]);
 useEffect(()=>{if(!mode)return;let active=true;
  const check=async()=>{if(pending.current)return;pending.current=true;try{if(await onAuth()&&active)close()}finally{pending.current=false}};
  const receive=(event:MessageEvent)=>{if(event.origin!==location.origin||event.source!==frame.current?.contentWindow)return;if(event.data?.type==="ovg:auth-complete")void check();if(event.data?.type==="ovg:auth-height"&&typeof event.data.height==="number"&&Number.isFinite(event.data.height))setFrameHeight(Math.max(300,Math.min(1100,event.data.height)));if(event.data?.type==="ovg:social-start")setNotice("Đang chuyển đến nhà cung cấp xác thực. Sau khi xác thực, bạn sẽ trở lại OpenVietGIS.")};
  window.addEventListener("message",receive);return()=>{active=false;window.removeEventListener("message",receive)}
 },[mode,onAuth]);
 const loaded=()=>{if(!mode||!frame.current)return;try{const doc=frame.current.contentDocument;if(!doc)return;if(mode==="register"&&!requested.current){const register=doc.querySelector<HTMLAnchorElement>("#kc-registration a");if(register&&new URL(register.href).origin===location.origin){requested.current=true;register.click()}}}catch{/* External identity providers must use their own top-level page. */}};
 return <><PublicSite onOpen={()=>open("login")} onRegister={authenticated?undefined:()=>open("register")} onDonate={showDonate} preview={<div className="landing-page pub-preview"><MapPreview/></div>} notice={invitation?<div className="landing-invite"><b>Bạn có lời mời tham gia tổ chức.</b><button onClick={()=>open("login")}>Tiếp tục lời mời →</button><button onClick={onDismissInvitation}>Bỏ qua</button></div>:null}/>
 <div className="landing-page pub-dialogs"><dialog className="qgis-donate-modal" ref={donateDialog} onClick={e=>{if(e.target===donateDialog.current)donateDialog.current.close()}} aria-labelledby="donate-title"><div className="qgis-donate-modal-content"><button type="button" className="qgis-donate-close" onClick={()=>donateDialog.current?.close()} aria-label="Đóng cửa sổ ủng hộ">✕</button><span className="qgis-donate-eyebrow">ỦNG HỘ DỰ ÁN MÃ NGUỒN MỞ</span><h2 id="donate-title">Cảm ơn bạn đã đồng hành với OpenVietGIS!</h2><p>Sự ủng hộ tự nguyện của bạn giúp dự án tiếp tục phát triển và phục vụ cộng đồng.</p><div className="qgis-donate-qr"><img src={(import.meta.env.PROD?"/brand/donate-qr.png":import.meta.env.BASE_URL+"brand/donate-qr.png")} width="350" height="350" alt="Mã VietQR do tác giả OpenVietGIS cung cấp, dùng để ủng hộ dự án" loading="lazy"/></div><div className="qgis-bank-name">VietinBank <span>·</span> VietQR / Napas 247</div><div className="qgis-donate-holder">NGUYEN TRONG TRIEU</div><div className="qgis-account-row"><strong>1058884065355</strong><button onClick={copyAccount}>Sao chép</button></div><p className="qgis-donate-status" aria-live="polite">{copyNotice||"Quét QR bằng ứng dụng ngân hàng để tự nhập thông tin chuyển khoản."}</p><a className="qgis-donate-save" href={(import.meta.env.PROD?"/brand/donate-qr.png":import.meta.env.BASE_URL+"brand/donate-qr.png")} download="openvietgis-donate-qr.png">Lưu ảnh QR ↧</a></div></dialog>
 <dialog className="landing-auth" ref={dialog} onCancel={e=>{e.preventDefault();close()}} onClose={()=>setMode(null)} onClick={e=>{if(e.target===dialog.current)close()}} aria-label="Tài khoản OpenVietGIS"><div className="auth-dialog-inner"><div className="auth-dialog-top"><Brand/><button aria-label="Đóng" className="auth-close" onClick={close}>✕</button></div>{mode&&provider?<>{invitation&&<div className="auth-invite-banner"><strong>Bạn được mời tham gia dự án</strong><span>Đăng nhập hoặc đăng ký bằng đúng email nhận lời mời để tiếp tục.</span></div>}<iframe key={mode} ref={frame} title={mode==="register"?"Đăng ký OpenVietGIS":"Đăng nhập OpenVietGIS"} src={loginUrl(provider)} onLoad={loaded} style={{height:frameHeight}}/>{notice&&<p className="auth-dialog-notice" role="status">{notice}</p>}</>:<p className="auth-dialog-notice" role="status">{error||"Đang kết nối dịch vụ xác thực…"}</p>}</div></dialog>
 {error&&!mode&&<div className="landing-error" role="alert">{error}</div>}

 </div></>
}