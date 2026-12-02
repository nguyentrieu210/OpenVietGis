import React,{useEffect,useRef,useState,type FormEvent} from "react";
import {ApiError,startKanidmAuthentication,advanceKanidmAuthentication,cancelKanidmAuthentication,type ApiClient,type KanidmAuthReply,type KanidmAuthMethod,type KanidmAuthKind,type KanidmAuthChallenge} from "@openvietgis/client-sdk";

// First-party sign-in over the canonical `/auth/kanidm/*` contract. The server owns
// every challenge and the session cookie; secrets are never stored in the browser.
type Props={client:ApiClient;emailLogin:boolean;rememberSupported:boolean;onComplete:()=>Promise<boolean>};
type Screen=Extract<KanidmAuthReply,{phase:"choose"|"challenge"|"consent"}>|{phase:"username"};

const methodNames:Record<KanidmAuthMethod,string>={password:"Mật khẩu",passwordmfa:"Mật khẩu và mã OTP",passwordbackupcode:"Mật khẩu và mã dự phòng",passwordsecuritykey:"Mật khẩu và khóa bảo mật",passkey:"Passkey"};
const kindNames:Record<KanidmAuthKind,string>={password:"Mật khẩu",totp:"Mã OTP",backupcode:"Mã dự phòng",passkey:"Passkey",securitykey:"Khóa bảo mật"};
const scopeNames={openid:"Định danh tài khoản",email:"Email",profile:"Hồ sơ"};

const supportsWebAuthn=()=>typeof PublicKeyCredential!=="undefined"&&typeof PublicKeyCredential.parseRequestOptionsFromJSON==="function"&&!!navigator.credentials;
const usableMethod=(m:KanidmAuthMethod)=>supportsWebAuthn()||(m!=="passkey"&&m!=="passwordsecuritykey");
const isWebAuthn=(k:KanidmAuthKind)=>k==="passkey"||k==="securitykey";
const usableChallenge=(c:KanidmAuthChallenge)=>supportsWebAuthn()||!isWebAuthn(c.kind);

async function webAuthnAnswer(challenge:KanidmAuthChallenge,signal:AbortSignal):Promise<Record<string,unknown>>{
 if(!challenge.public_key||!supportsWebAuthn())throw Error("WEBAUTHN_UNAVAILABLE");
 const publicKey=PublicKeyCredential.parseRequestOptionsFromJSON(challenge.public_key as unknown as PublicKeyCredentialRequestOptionsJSON);
 const answer=await navigator.credentials.get({publicKey,signal});
 if(!(answer instanceof PublicKeyCredential)||typeof answer.toJSON!=="function")throw Error("WEBAUTHN_CANCELLED");
 return {...answer.toJSON()};
}

function failMessage(e:unknown){
 if(e instanceof ApiError){
  if(e.status===401)return "Không xác thực được tài khoản. Kiểm tra thông tin rồi thử lại.";
  if(e.status===409)return "Phiên xác thực đã hết hạn hoặc đang được xử lý. Hãy bắt đầu lại.";
  if(e.status===429)return "Bạn đã thực hiện quá nhiều yêu cầu. Hãy thử lại sau.";
  if(e.status>=500)return "Dịch vụ xác thực chưa sẵn sàng. Vui lòng thử lại.";
 }
 return "Không thể hoàn tất xác thực. Vui lòng thử lại.";
}

export function KanidmSignIn({client,emailLogin,rememberSupported,onComplete}:Props){
 const [screen,setScreen]=useState<Screen>({phase:"username"});
 const [username,setUsername]=useState(""),[secret,setSecret]=useState(""),[remember,setRemember]=useState(false);
 const [accountName,setAccountName]=useState(false);
 const emailMode=emailLogin&&!accountName;
 const [method,setMethod]=useState<KanidmAuthMethod>("password");
 const [kind,setKind]=useState<KanidmAuthKind>("password");
 const [busy,setBusy]=useState(false),[notice,setNotice]=useState("");
 const form=useRef<HTMLFormElement>(null),submitted=useRef(false),active=useRef(false),mounted=useRef(true),running=useRef(false),current=useRef<AbortController|null>(null);
 const challenges=screen.phase==="challenge"?screen.challenges.filter(usableChallenge):[];
 const challenge=challenges.find(c=>c.kind===kind);
 const webauthn=isWebAuthn(kind);
 useEffect(()=>{mounted.current=true;return()=>{mounted.current=false;current.current?.abort();if(active.current){active.current=false;void cancelKanidmAuthentication(client).catch(()=>{})}}},[client]);
 // Disabled controls drop focus; return it to the current step for keyboard and screen-reader users.
 useEffect(()=>{if(!busy&&submitted.current)form.current?.querySelector<HTMLElement>("input:not(:disabled),button[type=submit]:not(:disabled)")?.focus()},[screen.phase,busy]);
 const reset=()=>{setSecret("");setScreen({phase:"username"});active.current=false};
 const accept=async(reply:KanidmAuthReply)=>{
  setSecret("");
  if(reply.phase==="complete"){
   active.current=false;
   if(!await onComplete()&&mounted.current){reset();setNotice("Máy chủ chưa xác nhận được phiên đăng nhập.")}
  }else if(reply.phase==="cancelled"){
   reset();
  }else if(reply.phase==="choose"){
   const first=reply.methods.find(usableMethod);
   if(!first)throw Error("METHOD_UNAVAILABLE");
   setMethod(first);setScreen(reply);
  }else if(reply.phase==="challenge"){
   const first=reply.challenges.find(usableChallenge);
   if(!first)throw Error("CHALLENGE_UNAVAILABLE");
   setKind(first.kind);setScreen(reply);
  }else setScreen(reply);
 };
 const run=async(action:(signal:AbortSignal)=>Promise<KanidmAuthReply>)=>{
  if(running.current)return;
  running.current=true;submitted.current=true;setBusy(true);setNotice("");
  const controller=new AbortController();current.current=controller;
  try{
   const reply=await action(controller.signal);
   if(mounted.current&&!controller.signal.aborted)await accept(reply);
  }catch(e){
   if(!mounted.current||controller.signal.aborted)return;
   // Cancelling the device prompt neither authenticates nor advances the challenge.
   if(e instanceof DOMException&&e.name==="NotAllowedError")setNotice("Đã hủy xác thực bằng thiết bị. Bạn có thể thử lại hoặc bắt đầu lại.");
   else{
    if(active.current)await cancelKanidmAuthentication(client).catch(()=>{});
    if(mounted.current){reset();setNotice(failMessage(e))}
   }
  }finally{
   running.current=false;
   if(current.current===controller)current.current=null;
   if(mounted.current){setBusy(false);setSecret("")}
  }
 };
 const submit=(e:FormEvent<HTMLFormElement>)=>{
  e.preventDefault();
  if(running.current)return;
  const answer=secret;
  if(screen.phase==="username"){
   if(!username.trim()||!answer)return;
   setSecret("");active.current=true;
   void run(async signal=>{
    const start=await startKanidmAuthentication(client,{username:username.trim(),...(emailMode?{email_login:true}:{}),...(rememberSupported?{remember_me:remember}:{})},signal);
    const password=()=>advanceKanidmAuthentication(client,{step:"credential",kind:"password",value:answer},signal);
    if(start.phase==="challenge"&&start.challenges.some(c=>c.kind==="password"))return password();
    if(start.phase!=="choose")return start;
    const preferred=start.methods.find(m=>m==="password")??start.methods.find(m=>m==="passwordmfa"||m==="passwordbackupcode");
    if(!preferred)return start;
    const selected=await advanceKanidmAuthentication(client,{step:"select",method:preferred},signal);
    return selected.phase==="challenge"&&selected.challenges.some(c=>c.kind==="password")?password():selected;
   });
  }else if(screen.phase==="choose"){
   void run(signal=>advanceKanidmAuthentication(client,{step:"select",method},signal));
  }else if(screen.phase==="challenge"){
   if(!challenge||(!webauthn&&!answer))return;
   setSecret("");
   void run(async signal=>advanceKanidmAuthentication(client,{step:"credential",kind,value:webauthn?await webAuthnAnswer(challenge,signal):answer},signal));
  }else{
   void run(signal=>advanceKanidmAuthentication(client,{step:"consent",allow:true},signal));
  }
 };
 const cancel=async()=>{
  if(running.current)return;
  running.current=true;setBusy(true);setNotice("");
  try{await cancelKanidmAuthentication(client)}
  catch(e){if(mounted.current)setNotice(failMessage(e))}
  finally{running.current=false;if(mounted.current){reset();setBusy(false)}}
 };
 return <form className="auth-native-form" ref={form} onSubmit={submit} aria-busy={busy}>
  {screen.phase==="username"&&<>
   <label>{emailMode?"Email":"Tài khoản đã cấp"}<input name="username" type={emailMode?"email":"text"} autoComplete="username" autoCapitalize="none" spellCheck={false} value={username} onChange={e=>setUsername(e.target.value)} maxLength={256} disabled={busy} required/></label>
   <label>Mật khẩu<input name="password" type="password" autoComplete="current-password" value={secret} onChange={e=>setSecret(e.target.value)} maxLength={4096} disabled={busy} required/></label>
   {rememberSupported&&<label className="auth-native-check"><input type="checkbox" checked={remember} onChange={e=>setRemember(e.target.checked)} disabled={busy}/>Ghi nhớ đăng nhập</label>}
   {emailLogin&&<button type="button" className="auth-native-link" disabled={busy} onClick={()=>{setAccountName(v=>!v);setUsername("");setSecret("");setNotice("")}}>{accountName?"Dùng địa chỉ email":"Tài khoản cũ chưa liên kết email?"}</button>}
   <p className="auth-native-hint">Quên mật khẩu? Liên hệ quản trị viên tài khoản.</p>
  </>}
  {screen.phase==="choose"&&<fieldset disabled={busy}><legend>Chọn phương thức xác thực</legend>
   {screen.methods.filter(usableMethod).map(m=><label key={m} className="auth-native-check"><input type="radio" name="method" checked={method===m} onChange={()=>setMethod(m)}/>{methodNames[m]}</label>)}
  </fieldset>}
  {screen.phase==="challenge"&&<>
   {challenges.length>1&&<fieldset disabled={busy}><legend>Cách xác thực</legend>
    {challenges.map(c=><label key={c.kind} className="auth-native-check"><input type="radio" name="kind" checked={kind===c.kind} onChange={()=>{setKind(c.kind);setSecret("")}}/>{kindNames[c.kind]}</label>)}
   </fieldset>}
   {webauthn?<p>Sử dụng Passkey hoặc khóa bảo mật của bạn để xác thực.</p>:
    <label>{kindNames[kind]}<input key={kind} name={kind==="password"?"password":"verification-code"} type={kind==="password"?"password":"text"} autoComplete={kind==="password"?"current-password":kind==="totp"?"one-time-code":"off"} inputMode={kind==="totp"?"numeric":"text"} value={secret} onChange={e=>setSecret(e.target.value)} maxLength={kind==="password"?4096:kind==="totp"?8:128} disabled={busy} required/></label>}
  </>}
  {screen.phase==="consent"&&<p>Cho phép OpenVietGIS nhận thông tin cần thiết để đăng nhập: {screen.scopes.map(s=>scopeNames[s]).join(" · ")}</p>}
  {notice&&<p className="auth-native-error" role="alert">{notice}</p>}
  <button type="submit" className="auth-native-submit" disabled={busy}>{busy?"Đang xác thực…":screen.phase==="username"?"Đăng nhập":screen.phase==="consent"?"Cho phép và đăng nhập":screen.phase==="choose"?"Tiếp tục":webauthn?"Dùng "+kindNames[kind]:"Xác thực"}</button>
  {screen.phase!=="username"&&<button type="button" className="auth-native-link" disabled={busy} onClick={()=>void cancel()}>Bắt đầu lại</button>}
 </form>
}
