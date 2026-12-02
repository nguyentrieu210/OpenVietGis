import React,{useEffect,useRef,useState} from "react";
import {getCurrentUser,signInMode,type IdentityProviderSummary} from "@openvietgis/client-sdk";
import {Brand} from "./Brand";
import {KanidmSignIn} from "./KanidmSignIn";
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

export function AuthComplete(){
 const [status,setStatus]=useState("Đang hoàn tất đăng nhập…");
 useEffect(()=>{const passwordResult=new URLSearchParams(location.search).get("password_result");if(passwordResult){if(window.parent!==window){window.parent.postMessage({type:"ovg:password-result",result:passwordResult},window.location.origin);setStatus("Đã hoàn tất yêu cầu đổi mật khẩu.")}else window.location.replace(appPath+"?password_result="+encodeURIComponent(passwordResult));return}let active=true;getCurrentUser(client).then(()=>{if(!active)return;setStatus("Đăng nhập thành công");if(window.parent!==window)window.parent.postMessage({type:"ovg:auth-complete"},window.location.origin);else if(window.opener)try{window.opener.postMessage({type:"ovg:auth-complete"},window.location.origin)}catch{};if(window.parent===window){window.location.replace(appPath)}}).catch(()=>{if(active)setStatus("Không thể xác nhận phiên. Vui lòng thử lại.")});return()=>{active=false}},[]);
 return <main className="auth-complete"><Brand/><p>{status}</p><a href={appPath} target="_top">Mở không gian làm việc →</a></main>
}

export function Landing({providers,error,invitation,authenticated,onAuth,onWorkspace,onDismissInvitation}:{providers:IdentityProviderSummary[];error:string;invitation:boolean;authenticated:boolean;onAuth:()=>Promise<boolean>;onWorkspace:()=>void;onDismissInvitation:()=>void}){
 // Rauthy is the target identity provider (SPEC 085 C5): lead with it whenever the server lists it.
 const native=providers.find(p=>signInMode(p)==="native"),primary=providers.find(p=>p.id==="rauthy")??native??providers[0],signIn=primary&&signInMode(primary);
 const redirects=providers.filter(p=>signInMode(p)!=="native").sort((a,b)=>Number(b===primary)-Number(a===primary));
 const providerLinks=(items:IdentityProviderSummary[])=>items.map(p=><p key={p.id}><a href={loginUrl(p.id)} target="_top">Đăng nhập với {p.display_name}</a>{p.existing_accounts_only&&" (chỉ tài khoản đã liên kết)"}</p>);
 const [mode,setMode]=useState<Mode|null>(null),[notice,setNotice]=useState(()=>new URLSearchParams(location.search).has("auth_cancelled")?"Đã hủy đăng nhập. Bạn có thể thử lại.":""),[copyNotice,setCopyNotice]=useState(""),[frameHeight,setFrameHeight]=useState(456);
 const dialog=useRef<HTMLDialogElement>(null),donateDialog=useRef<HTMLDialogElement>(null),frame=useRef<HTMLIFrameElement>(null),requested=useRef(false),pending=useRef(false),lastTrigger=useRef<HTMLElement|null>(null);
 const showDonate=()=>{setCopyNotice("");donateDialog.current?.showModal()};
 const copyAccount=async()=>{try{await navigator.clipboard.writeText("1058884065355");setCopyNotice("Đã sao chép số tài khoản.")}catch{setCopyNotice("Hãy chọn và sao chép số tài khoản bên dưới.")}};
 const open=(next:Mode)=>{if(authenticated){onWorkspace();return}if(primary&&providers.length===1&&signIn==="redirect"&&next==="login"){window.location.assign(loginUrl(primary.id));return}lastTrigger.current=document.activeElement as HTMLElement;requested.current=false;setNotice("");setFrameHeight(next==="register"?620:456);setMode(next)};
 const close=()=>{setMode(null);setNotice("");lastTrigger.current?.focus()};
 useEffect(()=>{if(invitation&&!authenticated){requested.current=false;setMode("login")}},[invitation,authenticated]);
 useEffect(()=>{if(mode){if(!dialog.current?.open)dialog.current?.showModal()}else if(dialog.current?.open)dialog.current.close()},[mode]);
 useEffect(()=>{if(!mode)return;let active=true;
  const check=async()=>{if(pending.current)return;pending.current=true;try{if(await onAuth()&&active)close()}finally{pending.current=false}};
  const receive=(event:MessageEvent)=>{if(event.origin!==location.origin||event.source!==frame.current?.contentWindow)return;if(event.data?.type==="ovg:auth-complete")void check();if(event.data?.type==="ovg:auth-height"&&typeof event.data.height==="number"&&Number.isFinite(event.data.height))setFrameHeight(Math.max(300,Math.min(1100,event.data.height)));if(event.data?.type==="ovg:social-start")setNotice("Đang chuyển đến nhà cung cấp xác thực. Sau khi xác thực, bạn sẽ trở lại OpenVietGIS.")};
  window.addEventListener("message",receive);return()=>{active=false;window.removeEventListener("message",receive)}
 },[mode,onAuth]);
 const nativeComplete=async()=>{client.setCsrfToken(undefined);const confirmed=await onAuth();if(confirmed)close();return confirmed};
 const loaded=()=>{if(!mode||!frame.current)return;try{const doc=frame.current.contentDocument;if(!doc)return;if(mode==="register"&&!requested.current){const register=doc.querySelector<HTMLAnchorElement>("#kc-registration a");if(register&&new URL(register.href).origin===location.origin){requested.current=true;register.click()}}}catch{/* External identity providers must use their own top-level page. */}};
 return <><PublicSite onOpen={()=>open("login")} onRegister={authenticated?undefined:()=>open("register")} onDonate={showDonate} notice={invitation?<div className="landing-invite"><b>Bạn có lời mời tham gia tổ chức.</b><button onClick={()=>open("login")}>Tiếp tục lời mời →</button><button onClick={onDismissInvitation}>Bỏ qua</button></div>:null}/>
 <div className="landing-page pub-dialogs"><dialog className="qgis-donate-modal" ref={donateDialog} onClick={e=>{if(e.target===donateDialog.current)donateDialog.current.close()}} aria-labelledby="donate-title"><div className="qgis-donate-modal-content"><button type="button" className="qgis-donate-close" onClick={()=>donateDialog.current?.close()} aria-label="Đóng cửa sổ ủng hộ">✕</button><span className="qgis-donate-eyebrow">ỦNG HỘ DỰ ÁN MÃ NGUỒN MỞ</span><h2 id="donate-title">Cảm ơn bạn đã đồng hành với OpenVietGIS!</h2><p>Sự ủng hộ tự nguyện của bạn giúp dự án tiếp tục phát triển và phục vụ cộng đồng.</p><div className="qgis-donate-qr"><img src={(import.meta.env.PROD?"/brand/donate-qr.png":import.meta.env.BASE_URL+"brand/donate-qr.png")} width="350" height="350" alt="Mã VietQR do tác giả OpenVietGIS cung cấp, dùng để ủng hộ dự án" loading="lazy"/></div><div className="qgis-bank-name">VietinBank <span>·</span> VietQR / Napas 247</div><div className="qgis-donate-holder">NGUYEN TRONG TRIEU</div><div className="qgis-account-row"><strong>1058884065355</strong><button onClick={copyAccount}>Sao chép</button></div><p className="qgis-donate-status" aria-live="polite">{copyNotice||"Quét QR bằng ứng dụng ngân hàng để tự nhập thông tin chuyển khoản."}</p><a className="qgis-donate-save" href={(import.meta.env.PROD?"/brand/donate-qr.png":import.meta.env.BASE_URL+"brand/donate-qr.png")} download="openvietgis-donate-qr.png">Lưu ảnh QR ↧</a></div></dialog>
 <dialog className="landing-auth" ref={dialog} onCancel={e=>{e.preventDefault();close()}} onClose={()=>setMode(null)} onClick={e=>{if(e.target===dialog.current)close()}} aria-label="Tài khoản OpenVietGIS"><div className="auth-dialog-inner"><div className="auth-dialog-top"><Brand/><button aria-label="Đóng" className="auth-close" onClick={close}>✕</button></div>{mode&&primary?<>{invitation&&<div className="auth-invite-banner"><strong>Bạn được mời tham gia dự án</strong><span>Đăng nhập hoặc đăng ký bằng đúng email nhận lời mời để tiếp tục.</span></div>}{signIn==="framed"?<><iframe key={mode} ref={frame} title={mode==="register"?"Đăng ký OpenVietGIS":"Đăng nhập OpenVietGIS"} src={loginUrl(primary.id)} onLoad={loaded} style={{height:frameHeight}}/>{redirects.length>1&&<div className="auth-dialog-notice">{providerLinks(redirects.filter(p=>p!==primary))}</div>}</>:<>{native&&mode==="login"&&<KanidmSignIn client={client} emailLogin={native.email_login===true} rememberSupported={native.remember_session===true} onComplete={nativeComplete}/>}{(!native||mode==="register"||redirects.length>0)&&<div className="auth-dialog-notice"><p>{mode==="register"?(primary===native?"Tài khoản "+primary.display_name+" cần được cấp hoặc kích hoạt trước.":"Tài khoản được tạo tại trang của nhà cung cấp danh tính."):native?"Hoặc dùng nhà cung cấp khác.":"Đăng nhập và khôi phục tài khoản tại trang của nhà cung cấp danh tính."}</p>{providerLinks(redirects)}{native&&mode==="register"&&<p><button type="button" className="auth-native-link" onClick={()=>setMode("login")}>Đã được cấp tài khoản? Đăng nhập</button></p>}</div>}</>}{notice&&<p className="auth-dialog-notice" role="status">{notice}</p>}</>:<p className="auth-dialog-notice" role="status">{error||"Đang kết nối dịch vụ xác thực…"}</p>}</div></dialog>
 {error&&!mode&&<div className="landing-error" role="alert">{error}</div>}

 </div></>
}