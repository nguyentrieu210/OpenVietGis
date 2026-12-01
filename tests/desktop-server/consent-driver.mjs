import {constants} from "node:fs";
import {open,realpath} from "node:fs/promises";
import {isAbsolute,sep} from "node:path";
import {fileURLToPath} from "node:url";

// This driver qualifies browser consent + PKCE handoff to the native test over
// private pipes. It does not qualify an OS app-link handler or persist tokens.
const ORIGIN="https://desktop-acceptance.example.invalid";
const HOST="desktop-acceptance.example.invalid";
const TLS_PORT=19443;
const uuid=value=>typeof value==="string"&&/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/.test(value)&&value!=="00000000-0000-0000-0000-000000000000";
const cookie=value=>typeof value==="string"&&value.length<=256&&/^ovgs_(?:[0-9a-f]{32}|[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})\.[A-Za-z0-9_-]+$/.test(value);
let browser,expired=false,failureReported=false;
function fail(){
 if(!failureReported){failureReported=true;process.stderr.write("Desktop consent driver failed.\n")}
 process.exitCode=1;
}
function terminate(){
 expired=true;fail();process.stdin.destroy();
 void browser?.close().catch(()=>{});
 setTimeout(()=>process.exit(1),2000).unref();
}
process.once("uncaughtException",terminate);
process.once("unhandledRejection",terminate);
const deadline=setTimeout(terminate,55_000);

// Debug protocol logs can contain grants and cookies. The parent should also
// remove these variables before spawning this process.
for(const name of ["DEBUG","DEBUG_FILE","PWDEBUG","NODE_DEBUG"])delete process.env[name];

async function fixture(){
 const path=process.env.OVG_DESKTOP_NATIVE_FIXTURE;
 if(!path||!isAbsolute(path))throw Error();
 const [file,root]=await Promise.all([realpath(path),realpath(fileURLToPath(new URL("../../",import.meta.url)))]);
 if(file===root||file.startsWith(root+sep))throw Error();
 const handle=await open(file,constants.O_RDONLY|constants.O_NOFOLLOW);
 try{
  const info=await handle.stat();
  if(!info.isFile()||(info.mode&0o7777)!==0o600||info.size>65_536)throw Error();
  const buffer=Buffer.alloc(65_537),{bytesRead}=await handle.read(buffer,0,buffer.length,0);
  if(bytesRead>65_536)throw Error();
  const data=JSON.parse(buffer.subarray(0,bytesRead).toString("utf8"));
  if(data.origin!==ORIGIN||data.tls_port!==TLS_PORT||!Array.isArray(data.actors)||
   data.actors.length<1||data.actors.length>2||data.actors.some(actor=>!actor||!uuid(actor.id)||!cookie(actor.session_cookie))||
   new Set(data.actors.map(actor=>actor.id)).size!==data.actors.length)throw Error();
  return data;
 }finally{await handle.close()}
}
async function input(){
 const chunks=[];let size=0;
 for await(const chunk of process.stdin){
  size+=chunk.length;if(size>8192)throw Error();chunks.push(chunk);
 }
 const value=JSON.parse(Buffer.concat(chunks).toString("utf8"));
 if(!value||typeof value!=="object"||Array.isArray(value)||Object.keys(value).length!==2||
  typeof value.url!=="string"||value.url.length>4096||(value.actor_index!==0&&value.actor_index!==1))throw Error();
 const url=new URL(value.url);
 if(url.origin!==ORIGIN||url.hostname!==HOST||url.protocol!=="https:"||url.port||url.username||url.password||
  url.pathname!=="/desktop/authorize"||url.hash||url.href!==value.url)throw Error();
 const {parseNativeConsent}=await import("../../apps/web-next/src/native-consent.ts");
 return {url,actorIndex:value.actor_index,request:parseNativeConsent("desktop",url.search)};
}
function checkedCallback(raw,request){
 if(typeof raw!=="string"||raw.length>8192)throw Error();
 const url=new URL(raw),params=new URLSearchParams(url.hash.slice(1));
 if(url.protocol!=="openvietgis-desktop:"||url.hostname!=="auth"||url.pathname!=="/callback"||url.port||url.username||url.password||url.search||
  url.href!==raw||Array.from(params.keys()).length!==3||["code","state","iss"].some(key=>params.getAll(key).length!==1)||
  params.get("state")!==request.state||params.get("iss")!==ORIGIN)throw Error();
 const code=params.get("code");
 if(!code||!/^ovg_mc_[A-Za-z0-9_-]{43}$/.test(code))throw Error();
 return raw;
}
async function consent(){
 const [data,{url,actorIndex,request}]=await Promise.all([fixture(),input()]);
 const actor=data.actors[actorIndex];if(!actor)throw Error();
 const {chromium}=await import("@playwright/test");
 const env=Object.fromEntries(["PATH","HOME","TMPDIR","LANG","LC_ALL","XDG_RUNTIME_DIR"].filter(key=>process.env[key]).map(key=>[key,process.env[key]]));
 browser=await chromium.launch({headless:true,timeout:15_000,env,args:[
  "--no-sandbox","--disable-dev-shm-usage","--no-proxy-server",
  "--host-resolver-rules=MAP "+HOST+" 127.0.0.1:"+TLS_PORT+", MAP * ~NOTFOUND",
 ]});
 const context=await browser.newContext({ignoreHTTPSErrors:true,serviceWorkers:"block",acceptDownloads:false,viewport:{width:1100,height:780}});
 context.setDefaultTimeout(15_000);context.setDefaultNavigationTimeout(20_000);
 let forbiddenNetwork=false;
 const api=new Map([["/api/v1/me","GET"],["/api/v1/auth/providers","GET"],["/api/v1/auth/csrf","GET"],["/api/v1/desktop/auth/grant","POST"]]);
 // Abort forbidden destinations; never fabricate API or page responses.
 await context.route("**/*",async route=>{
  try{
   const request=route.request(),destination=new URL(request.url());
   const allowed=destination.origin===ORIGIN&&!destination.username&&!destination.password&&
    (destination.pathname.startsWith("/api/")?api.get(destination.pathname)===request.method():request.method()==="GET");
   if(!allowed){forbiddenNetwork=true;await route.abort("blockedbyclient");return}
   await route.continue();
  }catch{forbiddenNetwork=true;await route.abort().catch(()=>{})}
 });
 await context.addCookies([{name:"ovg_session",value:actor.session_cookie,domain:HOST,path:"/",httpOnly:true,secure:true,sameSite:"Lax"}]);
 const page=await context.newPage();
 const [me,navigation]=await Promise.all([
  page.waitForResponse(response=>response.url()===ORIGIN+"/api/v1/me"&&response.request().method()==="GET"),
  page.goto(url.href,{waitUntil:"domcontentloaded"}),
 ]);
 if(me.status()!==200||navigation?.status()!==200||page.url()!==url.href)throw Error();
 const current=await me.json();
 if(current.id!==actor.id||current.status!=="active"||forbiddenNetwork)throw Error();
 await page.getByRole("heading",{name:"Cấp quyền OpenVietGIS Desktop",exact:true}).waitFor();
 const [granted]=await Promise.all([
  page.waitForResponse(response=>response.url()===ORIGIN+"/api/v1/desktop/auth/grant"&&response.request().method()==="POST"),
  page.getByRole("button",{name:"Đồng ý cấp quyền",exact:true}).click(),
 ]);
 if(granted.status()!==200||!(await granted.headerValue("cache-control"))?.split(",").map(value=>value.trim().toLowerCase()).includes("no-store"))throw Error();
 const link=page.getByRole("link",{name:"Quay về ứng dụng Desktop",exact:true});
 await link.waitFor();
 if(forbiddenNetwork||await link.getAttribute("referrerpolicy")!=="no-referrer"||!(await link.getAttribute("rel"))?.split(/\s+/).includes("noreferrer"))throw Error();
 // No screenshot, trace, console listener or callback navigation after grant.
 return checkedCallback(await link.getAttribute("href"),request);
}
let callback;
try{callback=await consent()}catch{fail()}
finally{
 try{await browser?.close()}catch{fail()}
 clearTimeout(deadline);
}
if(!failureReported&&!expired&&callback)process.stdout.write(JSON.stringify({callback})+"\n");
else process.exitCode=1;
