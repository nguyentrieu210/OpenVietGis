import {useEffect,useRef,useState,type FormEvent} from "react";
import {Alert,Button,Checkbox,Input,Radio,Space} from "@openvietgis/ui-react/arco";
import {ApiError,startKanidmAuthentication,advanceKanidmAuthentication,cancelKanidmAuthentication,type KanidmAuthReply,type KanidmAuthMethod,type KanidmAuthKind,type KanidmAuthChallenge} from "@openvietgis/client-sdk";
import {apiClient} from "./api";

type Props={
 lang:"vi"|"en";
 disabled:boolean;
 onActiveChange:(active:boolean)=>void;
 onComplete:()=>Promise<boolean>;
 emailLogin:boolean;
 rememberSupported:boolean;
 remember:boolean;
 onRememberChange:(value:boolean)=>void;
 onForgotPassword:()=>void;
};
type Screen=Extract<KanidmAuthReply,{phase:"choose"|"challenge"|"consent"}>|{phase:"username"};
const methodNames:Record<KanidmAuthMethod,[string,string]>={
 password:["Mật khẩu","Password"],
 passwordmfa:["Mật khẩu và mã OTP","Password and OTP"],
 passwordbackupcode:["Mật khẩu và mã dự phòng","Password and backup code"],
 passwordsecuritykey:["Mật khẩu và khóa bảo mật","Password and security key"],
 passkey:["Passkey","Passkey"]
};
const kindNames:Record<KanidmAuthKind,[string,string]>={
 password:["Mật khẩu","Password"],totp:["Mã OTP","Authentication code"],
 backupcode:["Mã dự phòng","Backup code"],passkey:["Passkey","Passkey"],
 securitykey:["Khóa bảo mật","Security key"]
};
function supportsWebAuthn(){
 return typeof PublicKeyCredential!=="undefined"&&typeof PublicKeyCredential.parseRequestOptionsFromJSON==="function"&&!!navigator.credentials;
}
async function webAuthnAnswer(challenge:KanidmAuthChallenge,signal:AbortSignal):Promise<Record<string,unknown>>{
 if(!challenge.public_key||!supportsWebAuthn())throw Error("WEBAUTHN_UNAVAILABLE");
 const publicKey=PublicKeyCredential.parseRequestOptionsFromJSON(challenge.public_key as unknown as PublicKeyCredentialRequestOptionsJSON);
 const answer=await navigator.credentials.get({publicKey,signal});
 if(!(answer instanceof PublicKeyCredential)||typeof answer.toJSON!=="function")throw Error("WEBAUTHN_CANCELLED");
 return {...answer.toJSON()};
}
export function KanidmLoginForm({lang,disabled,onActiveChange,onComplete,emailLogin,rememberSupported,remember,onRememberChange,onForgotPassword}:Props){
 const t=(vi:string,en:string)=>lang==="vi"?vi:en;
 const label=(names:[string,string])=>names[lang==="vi"?0:1];
 const [screen,setScreen]=useState<Screen>({phase:"username"});
 const [username,setUsername]=useState(""),[secret,setSecret]=useState("");
 const [legacy,setLegacy]=useState(false);
 const emailMode=emailLogin&&!legacy;
 const [method,setMethod]=useState<KanidmAuthMethod>("password");
 const [kind,setKind]=useState<KanidmAuthKind>("password");
 const [busy,setBusy]=useState(false),[notice,setNotice]=useState("");
 const active=useRef(false),mounted=useRef(true),running=useRef(false);
 const current=useRef<AbortController|null>(null);
 const choices=screen.phase==="choose"?screen.methods.filter(m=>supportsWebAuthn()||(m!=="passkey"&&m!=="passwordsecuritykey")):[];
 const challenges=screen.phase==="challenge"?screen.challenges.filter(c=>supportsWebAuthn()||(c.kind!=="passkey"&&c.kind!=="securitykey")):[];
 const challenge=challenges.find(c=>c.kind===kind);
 const webauthn=kind==="passkey"||kind==="securitykey";
 useEffect(()=>{
  mounted.current=true;
  return()=>{
   mounted.current=false;current.current?.abort();
   if(active.current){active.current=false;onActiveChange(false);void cancelKanidmAuthentication(apiClient).catch(()=>{});}
  };
 },[]);
 const markActive=(value:boolean)=>{active.current=value;onActiveChange(value);};
 const reset=()=>{setSecret("");setScreen({phase:"username"});markActive(false);};
 const failMessage=(e:unknown)=>{
  if(e instanceof ApiError){
   if(e.status===401)return t("Không xác thực được tài khoản. Kiểm tra thông tin rồi thử lại.","Authentication failed. Check your details and retry.");
   if(e.status===409)return t("Phiên xác thực đã hết hạn hoặc đang được xử lý. Hãy bắt đầu lại.","Sign-in expired or is busy. Start again.");
   if(e.status===429)return t("Bạn đã thực hiện quá nhiều yêu cầu. Hãy thử lại sau.","Too many requests. Try again later.");
   if(e.status>=500)return t("Dịch vụ xác thực chưa sẵn sàng. Vui lòng thử lại.","Identity service unavailable. Please retry.");
  }
  return t("Không thể hoàn tất xác thực. Vui lòng thử lại.","Could not complete authentication. Please retry.");
 };
 const accept=async(reply:KanidmAuthReply)=>{
  if(!mounted.current)return;
  setSecret("");
  if(reply.phase==="complete"){
   markActive(false);
   if(!await onComplete()&&mounted.current){
    reset();setNotice(t("Máy chủ chưa xác nhận được phiên đăng nhập.","The server could not confirm the session."));
   }
  }else if(reply.phase==="cancelled"){
   reset();
  }else if(reply.phase==="choose"){
   const supported=reply.methods.filter(m=>supportsWebAuthn()||(m!=="passkey"&&m!=="passwordsecuritykey"));
   if(!supported.length)throw Error("METHOD_UNAVAILABLE");
   setMethod(supported[0]!);setScreen(reply);
  }else if(reply.phase==="challenge"){
   const supported=reply.challenges.filter(c=>supportsWebAuthn()||(c.kind!=="passkey"&&c.kind!=="securitykey"));
   if(!supported.length)throw Error("CHALLENGE_UNAVAILABLE");
   setKind(supported[0]!.kind);setScreen(reply);
  }else if(reply.phase==="consent")setScreen(reply);
 };
 const run=async(action:(signal:AbortSignal)=>Promise<KanidmAuthReply>)=>{
  if(running.current||disabled)return;
  running.current=true;setBusy(true);setNotice("");
  const controller=new AbortController();current.current=controller;
  try{
   const reply=await action(controller.signal);
   if(mounted.current&&!controller.signal.aborted)await accept(reply);
  }catch(e){
   if(!mounted.current||controller.signal.aborted)return;
   // WebAuthn cancellation does not authenticate the user or advance the challenge.
   if(e instanceof DOMException&&e.name==="NotAllowedError"){
    setNotice(t("Đã hủy xác thực bằng thiết bị. Bạn có thể thử lại hoặc chọn cách khác.","Device authentication cancelled. Retry or choose another method."));
   }else{
    if(active.current)await cancelKanidmAuthentication(apiClient).catch(()=>{});
    if(mounted.current){reset();setNotice(failMessage(e));}
   }
  }finally{
   running.current=false;
   if(current.current===controller)current.current=null;
   if(mounted.current){setBusy(false);setSecret("");}
  }
 };
 const submit=(e:FormEvent<HTMLFormElement>)=>{
  e.preventDefault();
  if(busy||disabled)return;
  if(screen.phase==="username"){
   if(!username.trim()||!secret)return;
   // Keep the password only in this submission closure, never in persistent
   // storage. The server remains the owner of every authentication challenge.
   const answer=secret;
   setSecret("");markActive(true);
   void run(async signal=>{
    const start=await startKanidmAuthentication(apiClient,{
     username:username.trim(),...(emailMode?{email_login:true}:{}),
     ...(rememberSupported?{remember_me:remember}:{}),
    },signal);
    if(start.phase==="challenge"&&start.challenges.some(c=>c.kind==="password"))
     return advanceKanidmAuthentication(apiClient,{step:"credential",kind:"password",value:answer},signal);
    if(start.phase!=="choose")return start;
    const preferred=start.methods.find(m=>m==="password")??start.methods.find(m=>m==="passwordmfa"||m==="passwordbackupcode");
    if(!preferred)return start;
    const selected=await advanceKanidmAuthentication(apiClient,{step:"select",method:preferred},signal);
    if(selected.phase!=="challenge"||!selected.challenges.some(c=>c.kind==="password"))return selected;
    return advanceKanidmAuthentication(apiClient,{step:"credential",kind:"password",value:answer},signal);
   });
  }else if(screen.phase==="choose"){
   void run(signal=>advanceKanidmAuthentication(apiClient,{step:"select",method},signal));
  }else if(screen.phase==="challenge"&&challenge){
   if(!webauthn&&!secret)return;
   const answer=secret;setSecret("");
   void run(async signal=>{
    const value=webauthn?await webAuthnAnswer(challenge,signal):answer;
    return advanceKanidmAuthentication(apiClient,{step:"credential",kind,value},signal);
   });
  }else if(screen.phase==="consent"){
   void run(signal=>advanceKanidmAuthentication(apiClient,{step:"consent",allow:true},signal));
  }
 };
 const cancel=async()=>{
  if(running.current||disabled)return;
  running.current=true;setBusy(true);setSecret("");
  try{await cancelKanidmAuthentication(apiClient);}
  catch(e){if(mounted.current)setNotice(failMessage(e));}
  finally{running.current=false;if(mounted.current){reset();setBusy(false);}}
 };
 return <>
  <form className="lab-native-auth-form" onSubmit={submit} autoComplete="on">
   {screen.phase==="username"&&<>
    <label htmlFor="ovg-auth-username">{emailMode?"Email":t("Tài khoản đã cấp","Existing account")}</label>
    <Input id="ovg-auth-username" name="username" type={emailMode?"email":"text"} autoComplete="username" size="large" value={username} onChange={setUsername} maxLength={256} disabled={busy||disabled} placeholder={emailMode?t("Nhập địa chỉ email","Enter your email"):t("Tên tài khoản hiện có","Existing account name")} required/>
    <label htmlFor="ovg-auth-password">{t("Mật khẩu","Password")}</label>
    <Input.Password id="ovg-auth-password" name="password" autoComplete="current-password" size="large" value={secret} onChange={setSecret} disabled={busy||disabled} placeholder={t("Nhập mật khẩu","Enter your password")} maxLength={4096} required/>
    <div className="lab-auth-options">
     {rememberSupported?<Checkbox checked={remember} onChange={onRememberChange} disabled={busy||disabled}>{t("Ghi nhớ đăng nhập","Remember me")}</Checkbox>:<span/>}
     <Button type="text" size="small" disabled={busy||disabled} onClick={onForgotPassword}>{t("Quên mật khẩu?","Forgot password?")}</Button>
    </div>
    {emailLogin&&<Button className="lab-legacy-login" type="text" size="mini" disabled={busy||disabled} onClick={()=>{setLegacy(v=>!v);setUsername("");setSecret("");setNotice("");}}>{legacy?t("Dùng địa chỉ email","Use email instead"):t("Tài khoản cũ chưa liên kết email?","Existing account without linked email?")}</Button>}
   </>}
   {screen.phase==="choose"&&<>
    <p className="lab-auth-note">{t("Chọn phương thức xác thực cho tài khoản của bạn.","Choose an authentication method for your account.")}</p>
    <Radio.Group direction="vertical" value={method} onChange={v=>setMethod(v as KanidmAuthMethod)} disabled={busy||disabled}>
     {choices.map(m=><Radio key={m} value={m}>{label(methodNames[m])}</Radio>)}
    </Radio.Group>
   </>}
   {screen.phase==="challenge"&&<>
    {challenges.length>1&&<Radio.Group direction="vertical" value={kind} onChange={v=>{setKind(v as KanidmAuthKind);setSecret("");}} disabled={busy||disabled}>
     {challenges.map(c=><Radio key={c.kind} value={c.kind}>{label(kindNames[c.kind])}</Radio>)}
    </Radio.Group>}
    {webauthn?<Alert type="info" content={t("Sử dụng thiết bị bảo mật hoặc Passkey của bạn để xác thực.","Authenticate using your security device or passkey.")}/>:<>
     <label htmlFor="ovg-auth-challenge">{label(kindNames[kind])}</label>
     {kind==="password"?<Input.Password id="ovg-auth-challenge" name="password" autoComplete="current-password" value={secret} onChange={setSecret} disabled={busy||disabled} maxLength={4096} required/>:
      <Input id="ovg-auth-challenge" name="verification-code" autoComplete={kind==="totp"?"one-time-code":"off"} inputMode={kind==="totp"?"numeric":"text"} value={secret} onChange={setSecret} disabled={busy||disabled} maxLength={kind==="totp"?8:128} required/>}
    </>}
   </>}
   {screen.phase==="consent"&&<Alert type="info" title={t("Cho phép OpenVietGIS xác thực","Authorize OpenVietGIS")} content={<>
    <p>{t("Cho phép ứng dụng nhận thông tin định danh cần thiết để đăng nhập:","Allow the application to receive identity information required for sign-in:")}</p>
    <p>{screen.scopes.map(s=>s==="openid"?t("Định danh tài khoản","Account identity"):s==="email"?"Email":t("Hồ sơ","Profile")).join(" · ")}</p>
   </>}/>}
   {notice&&<Alert type="warning" content={notice}/>}
   <Button type="primary" htmlType="submit" long size="large" loading={busy} disabled={disabled||busy||(screen.phase==="username"&&(!username.trim()||!secret))||(screen.phase==="challenge"&&(!challenge||(!webauthn&&!secret)))}>
    {screen.phase==="username"?t("Đăng nhập","Sign in"):screen.phase==="consent"?t("Cho phép và đăng nhập","Authorize and sign in"):screen.phase==="challenge"&&webauthn?label(kindNames[kind]):screen.phase==="challenge"?t("Xác thực","Verify"):t("Tiếp tục","Continue")}
   </Button>
   {screen.phase!=="username"&&<Space><Button type="text" disabled={busy||disabled} onClick={()=>void cancel()}>{t("Bắt đầu lại","Start over")}</Button></Space>}
  </form>
 </>;
}
