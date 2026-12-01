import assert from "node:assert/strict";
import {existsSync} from "node:fs";
import {mkdir} from "node:fs/promises";
import {fileURLToPath} from "node:url";
import {chromium} from "@playwright/test";
const base=process.env.OVG_LAB_URL||"http://127.0.0.1:8080";
const chrome="C:/Program Files/Google/Chrome/Application/chrome.exe";
const executablePath=process.env.CHROME_PATH||(process.platform==="win32"&&existsSync(chrome)?chrome:undefined);
const browser=await chromium.launch({headless:true,...(executablePath?{executablePath}:{}),args:["--use-angle=swiftshader","--enable-unsafe-swiftshader"]});
const output=new URL("../test-results/",import.meta.url);
await mkdir(output,{recursive:true});
const errors=[];
const shot=(page,name)=>page.screenshot({path:fileURLToPath(new URL(name,output)),animations:"disabled"});
const pageTitle=async(page,text)=>page.getByRole("heading",{name:text,exact:true}).first().waitFor();
const json=(route,data,status=200)=>route.fulfill({status,contentType:"application/json",body:JSON.stringify(data)});
const html=(route,body)=>route.fulfill({status:200,contentType:"text/html; charset=utf-8",body:"<!doctype html><html><body>"+body+"</body></html>"});
try{
 const real=await browser.newContext({viewport:{width:1440,height:900},locale:"vi-VN"});
 const p=await real.newPage();p.on("pageerror",e=>errors.push(e.message));
 const pages=[
 ["/features","Năng lực nền tảng"],["/download","Tải OpenVietGIS"],["/download/archive","Lịch sử phát hành"],
 ["/docs","Trung tâm tài liệu"],["/plugins","Plugin Marketplace"],["/community","Cộng đồng OpenVietGIS"],["/changelog","Lịch sử phiên bản"]
 ];
 for(const [path,title] of pages){
   await p.goto(base+path,{waitUntil:"domcontentloaded"});
   await pageTitle(p,title);
   assert.equal(await p.locator(".ovg-header").count(),1);
   assert.equal(await p.locator(".landing-footer").count(),1);
 }
 await p.goto(base+"/features");
 await p.getByRole("textbox",{name:"Tìm tính năng"}).fill("anh flycam");
 await p.locator("#feature-photo").waitFor();
 assert.equal(await p.locator(".lab-card-grid>.arco-card").count(),1);
 await p.goto(base+"/");
 await p.locator(".ovg-download-nav").click();
 await p.waitForURL("**/download");await pageTitle(p,"Tải OpenVietGIS");
 await p.goBack();await p.waitForURL(base+"/");await p.getByRole("heading",{level:1}).waitFor();
 await p.goForward();await p.waitForURL("**/download");await pageTitle(p,"Tải OpenVietGIS");
 await p.getByRole("button",{name:"Xem bản Preview",exact:true}).click();
 await p.locator(".lab-release-card").first().waitFor();
 await shot(p,"router-download.png");
 await p.goto(base+"/?marketplace=1");await p.waitForURL("**/plugins");await pageTitle(p,"Plugin Marketplace");
 await p.getByRole("textbox",{name:"Tìm plugin"}).fill("so nha");
 await p.getByRole("heading",{name:"Quản lý và đánh số nhà",exact:true}).waitFor();
 await p.goto(base+"/does-not-exist");await p.getByText("404 · Page not found",{exact:true}).waitFor();
 for(const width of [390,320,768,1440]){
  await p.setViewportSize({width,height:844});
  await p.goto(base+"/docs");await pageTitle(p,"Trung tâm tài liệu");
  assert(await p.evaluate(()=>document.documentElement.scrollWidth<=innerWidth+1),"Docs overflow at "+width);
 }
 console.log("7 public routes / shared layout / search / real preview manifest / Back Forward / old marketplace alias / 404 / responsive PASS");
 // A real local connection is attempted; do not assume a particular result if an operator has started the API.
 const response=await real.request.get(base+"/api/v1/me",{failOnStatusCode:false});
 if(response.status()>=500){
   await p.goto(base+"/app");await pageTitle(p,"Chưa kết nối dịch vụ");
   assert.equal(await p.locator(".lab-dashboard").count(),0);
   await p.getByRole("button",{name:"Đăng nhập",exact:true}).click();
   await p.getByText("Dịch vụ xác thực chưa khả dụng",{exact:true}).waitFor();
   await shot(p,"router-auth-unavailable.png");
   console.log("REAL API unavailable: protected routes locked, identity error displayed PASS (not real login)");
 }else console.log("REAL API /me HTTP "+response.status()+"; no real credential used");
 await real.close();

 // Isolated browser-route fixtures; no runtime mocks, no server/database mutation.
 const fixture=await browser.newContext({viewport:{width:1440,height:900},locale:"vi-VN"});
 let loggedIn=false,actor="actor-a",meCalls=0,csrfSeen=false,lastCallback="",nativeRequest=false;
 const orgA="org-a",projectA="project-a";
 await fixture.route(base+"/api/v1/**",async route=>{
   const req=route.request(),u=new URL(req.url()),path=u.pathname.slice("/api/v1".length);
   if(path==="/me"){meCalls++;return loggedIn?json(route,{id:actor,display_name:"Tài khoản kiểm thử",email_snapshot:"fixture@example.invalid",status:"active"}):json(route,{detail:"Unauthorized"},401);}
   if(path==="/auth/providers")return json(route,[{id:"keycloak",display_name:"Keycloak"},{id:"external-fixture",display_name:"External provider"}]);
   if(path==="/auth/login/keycloak"){
     lastCallback=u.searchParams.get("return_to")||"";
     const target=new URL(lastCallback,base);
     assert.equal(target.origin,base);assert.equal(target.pathname,"/auth/callback");
     assert.equal(u.searchParams.get("prompt"),"login");
     const finish="/api/v1/test-only-complete?destination="+encodeURIComponent(lastCallback);
     return html(route,'<main><h1>Keycloak contract fixture</h1><form id="kc-form-login"><a href="'+finish+'">Confirm fixture session</a></form><div id="kc-registration"><a href="/realms/fixture/login-actions/registration">Register fixture</a></div><a href="/realms/fixture/login-actions/reset-credentials">Recover fixture</a><a href="/?auth_cancelled=1">Cancel fixture</a></main>');
   }
   if(path==="/test-only-complete"){loggedIn=true;return route.fulfill({status:302,headers:{location:u.searchParams.get("destination")||"/auth/callback"}});}
   if(path==="/auth/csrf")return loggedIn?json(route,{token:"fixture-csrf"}):json(route,{},401);
   if(path==="/auth/logout"){csrfSeen=req.method()==="POST"&&req.headers()["x-openvietgis-csrf"]==="fixture-csrf";if(!csrfSeen)return json(route,{},403);loggedIn=false;return route.fulfill({status:204});}
   if(path==="/marketplace/catalog"||path==="/marketplace/v2/catalog")return json(route,{items:[],profile:"metadata_only"});
   if(!loggedIn)return json(route,{},401);
   if(path==="/me/organizations")return json(route,[{id:orgA,name:"Tổ chức kiểm thử A",slug:"org-a",role:"owner",status:"active"}]);
   if(path==="/organizations/org-a/projects")return json(route,[{id:projectA,organization_id:orgA,workspace_id:null,name:"Dự án kiểm thử A",slug:"project-a",status:"active"},{id:"leak",organization_id:"org-b",workspace_id:null,name:"Không được hiển thị",slug:"leak",status:"active"}]);
   if(path==="/organizations/org-a/projects/project-a")return json(route,{id:projectA,organization_id:orgA,workspace_id:null,name:"Dự án kiểm thử A",slug:"project-a",status:"active"});
   if(path==="/organizations/org-a/effective-permissions")return json(route,{permissions:["fixture"]});
   if(path==="/organizations/org-a/members")return json(route,[{id:"member-a",organization_id:orgA,user_id:"member-a",role:"member",status:"active"}]);
   if(path==="/me/identity-links")return json(route,[{id:"link-a",issuer:"https://fixture.invalid",subject:"fixture",email_snapshot:"fixture@example.invalid",email_verified:true}]);
   if(path.includes("/organizations/"))return json(route,{detail:"Forbidden"},403);
   if(path.includes("/native/"))nativeRequest=true;
   return json(route,{detail:"Not found"},404);
 });
 await fixture.route(base+"/realms/fixture/**",route=>html(route,new URL(route.request().url()).pathname.includes("reset-credentials")?"<h1>Recovery fixture reached</h1>":"<h1>Registration fixture reached</h1>"));
 const q=await fixture.newPage();q.on("pageerror",e=>errors.push(e.message));
 const frame=q.frameLocator(".lab-auth-frame");
 const scoped="/app/organizations/org-a/projects/project-a";
 await q.goto(base+scoped);
 await q.waitForURL("**/login?return_to=*");
 await frame.getByText("Confirm fixture session",{exact:true}).waitFor();
 assert.equal(await q.locator(".lab-dashboard").count(),0);
 assert.equal(new URL(lastCallback,base).searchParams.get("return_to"),scoped);
 const calls=meCalls;
 await q.evaluate(()=>window.postMessage({type:"ovg:auth-complete"},location.origin));
 await q.waitForTimeout(250);
 assert.equal(meCalls,calls,"Forged parent message must not verify a session");
 await frame.getByText("Confirm fixture session",{exact:true}).click();
 await q.waitForURL(base+scoped);
 await pageTitle(q,"Dự án kiểm thử A");
 await q.getByText("Workbench mới chưa được nối với dự án này",{exact:true}).waitFor();
 await q.reload();await pageTitle(q,"Dự án kiểm thử A");
 await q.goto(base+"/app/projects");await pageTitle(q,"Dự án của bạn");
 await q.getByRole("heading",{name:"Dự án kiểm thử A",exact:true}).waitFor();
 assert.equal(await q.getByText("Không được hiển thị",{exact:true}).count(),0);
 await shot(q,"router-projects-fixture.png");
 await q.goto(base+"/app/organizations/org-b/projects/private");await q.getByText("Không có quyền truy cập",{exact:true}).waitFor();
 assert.equal(await q.getByRole("heading",{name:"Dự án kiểm thử A",exact:true}).count(),0);
 await q.goto(base+"/app/account");await pageTitle(q,"Tài khoản");await q.getByText("Email đã xác minh",{exact:true}).waitFor();
 await q.goto(base+"/app/admin");await pageTitle(q,"Quản trị tổ chức");await q.getByText("member-a",{exact:true}).waitFor();
 await q.goto(base+"/app/settings");await pageTitle(q,"Cài đặt");
 await q.getByRole("button",{name:"Đăng xuất",exact:true}).click();await q.waitForURL(base+"/");assert(csrfSeen);
 await q.goto(base+"/app");await q.waitForURL("**/login?return_to=*");
 console.log("FIXTURE: anonymous guard / exact deep-link return / verified callback / spoofed message ignored / project scope / 403 / account / admin / CSRF logout PASS");
 await q.goto(base+"/register");await frame.getByRole("heading",{name:"Registration fixture reached",exact:true}).waitFor();
 await q.goto(base+"/forgot-password");await frame.getByRole("heading",{name:"Recovery fixture reached",exact:true}).waitFor();
 await q.goto(base+"/login?return_to="+encodeURIComponent("https://evil.invalid/"));await frame.getByText("Confirm fixture session",{exact:true}).waitFor();
 assert.equal(new URL(lastCallback,base).searchParams.get("return_to"),"/app");
 await frame.getByText("Cancel fixture",{exact:true}).click();
 await q.getByText("Đã hủy đăng nhập. Hãy thử lại.",{exact:true}).waitFor();
 await q.goto(base+"/desktop/callback?code=synthetic&state=synthetic");await q.waitForURL(base+"/desktop/callback");
 await pageTitle(q,"Điểm vào ứng dụng native");assert.equal(nativeRequest,false);
 console.log("FIXTURE: registration / recovery / cancellation / safe return URL / native callback fail-closed PASS");
 await fixture.close();
 assert.equal(errors.length,0,errors.join("\n"));
 console.log("Router smoke passed. Identity fixture is NOT evidence of real Keycloak/Rust API authentication.");
}finally{await browser.close();}
