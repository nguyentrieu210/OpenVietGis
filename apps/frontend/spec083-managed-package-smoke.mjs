// Actual WebView2 + production-shaped packaged UI, using a synthetic signed
// vault seeded by the ignored Windows native test. Never point at real data.
import { chromium,expect } from "@playwright/test";
import assert from "node:assert/strict";
import {spawn,spawnSync} from "node:child_process";
import {mkdtemp,readFile,writeFile,readdir} from "node:fs/promises";
import {tmpdir} from "node:os";
import path from "node:path";
const exe=process.env.OVG_MANAGED_QA_EXE;
const namespace=process.env.OVG_MANAGED_QA_NAMESPACE;
const output=process.env.OVG_MANAGED_QA_EVIDENCE;
assert.ok(process.platform==="win32"&&path.isAbsolute(exe)&&path.isAbsolute(output)&&/^[0-9a-f]{32}$/.test(namespace));
const manifest=JSON.parse(await readFile(path.join(output,"package-manifest.json"),"utf8"));
assert.equal(manifest.release_qualified,false);assert.equal(manifest.identity.qa_namespace,namespace);
assert.equal(manifest.profile.origin,"https://windows-vault.example.invalid");
assert.equal(manifest.identifier,"cloud.openvietgis.qa.managed."+namespace);
const ownerRoot=path.join(process.env.LOCALAPPDATA,manifest.identifier,"standalone");
assert.equal((await readdir(ownerRoot).catch(error=>{if(error.code==="ENOENT")return [];throw error})).length,0);
let selectedOperation,savedCamera,savedCaption,rawOperation;
const partial="{\"name\":\"qa-incomplete-unsent";
const readCheckpoint=page=>page.evaluate(()=>window.__TAURI__.core.invoke("desktop_managed_request",{command:{kind:"workbench_get"}}));
function registry(mode,expectSuccess=true){
 const flag=mode==="Register"?"--managed-protocol-register-qa":"--managed-protocol-unregister-qa";
 const result=spawnSync(exe,[flag],{windowsHide:true,stdio:"pipe",encoding:"utf8",timeout:20000});
 assert.equal(result.status,expectSuccess?0:1,"Owned transient callback registration "+mode);
 if(expectSuccess)assert.equal(result.stdout.trim(),"MANAGED_PROTOCOL_OK");
}
async function withStudio(check){
 const webview=await mkdtemp(path.join(tmpdir(),"ovg-managed-webview2-"));
 const app=spawn(exe,[],{windowsHide:true,stdio:"ignore",env:{...process.env,
   WEBVIEW2_USER_DATA_FOLDER:webview,
   WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS:"--remote-debugging-port=0 --remote-debugging-address=127.0.0.1"}});
 const exited=new Promise((resolve,reject)=>{app.once("exit",resolve);app.once("error",reject)});
 let browser;
 try{
  await expect.poll(async()=>{
   if(app.exitCode!==null)throw Error("Studio exited during launch");
   for(const root of [webview,path.join(webview,"EBWebView")]){
    try{
     const [port,endpoint]=(await readFile(path.join(root,"DevToolsActivePort"),"utf8")).trim().split(/\r?\n/);
     if(!/^\d+$/.test(port)||!endpoint?.startsWith("/devtools/browser/"))continue;
     const list=await fetch("http://127.0.0.1:"+port+"/json/list",{signal:AbortSignal.timeout(1200)});
     if(!list.ok||!(await list.json()).some(t=>t.type==="page"&&/^(https?:\/\/tauri\.localhost|tauri:\/\/localhost)/.test(t.url)))continue;
     browser=await chromium.connectOverCDP("ws://127.0.0.1:"+port+endpoint,{timeout:1500});return true;
    }catch{}
   }
   return false;
  },{timeout:40000}).toBe(true);
  const context=browser.contexts()[0];await context.setOffline(true);
  await expect.poll(()=>context.pages().some(p=>/^(https?:\/\/tauri\.localhost|tauri:\/\/localhost)/.test(p.url())),{timeout:15000}).toBe(true);
  const page=context.pages().find(p=>/^(https?:\/\/tauri\.localhost|tauri:\/\/localhost)/.test(p.url()));
  await page.locator(".studio-home").waitFor();
  // Invoke the real registered command through the shared command palette.
  await page.getByRole('textbox',{name:'Dòng lệnh GIS'}).focus();
  const input=page.getByRole("textbox",{name:"Dòng lệnh GIS"});
  await input.fill("HELP.DIAGNOSTICS");
  await expect(page.getByRole("listbox",{name:"Lệnh khả dụng"}).getByRole("button",{name:/^HELP\.DIAGNOSTICS /})).toBeEnabled();
  await input.press("Enter");
  const workbench=page.getByRole("region",{name:"Phiên quản lý bản đồ native thử nghiệm"});
  await expect(workbench).toBeVisible();
  await expect(workbench.getByText("Đã tìm thấy phiên native",{exact:true})).toBeVisible();
  await workbench.getByRole("button",{name:"Mở lại phiên native",exact:true}).click();
  await expect(workbench.getByText("Đang mở phiên bảo vệ",{exact:true})).toBeVisible({timeout:15000});
  await expect(workbench.getByRole("button",{name:"f1",exact:true})).toBeVisible();
  await check(page,workbench);
 }finally{
  if(browser)await browser.close().catch(()=>{});
  if(app.exitCode===null)app.kill();
  await exited;
 }
}
registry("Register");
try {
registry("Register",false); // Atomic existing-key check: never overwrite.

await withStudio(async(page,workbench)=>{
 // Prove actual Windows URL activation reaches this native instance but
 // cannot invent an authorization session without a matching PKCE request.
 const status=()=>page.evaluate(()=>window.__TAURI__.core.invoke("desktop_managed_candidate_status"));
 const before=await status();
 const issuer=encodeURIComponent(manifest.profile.origin);
 const synthetic="openvietgis-desktop://auth/callback#code=ovg_mc_"+"a".repeat(43)+"&state="+"b".repeat(43)+"&iss="+issuer;
 const ps=spawnSync("powershell.exe",["-NoProfile","-NonInteractive","-Command","Start-Process -FilePath '"+synthetic+"'"],{windowsHide:true,stdio:"ignore",timeout:10000});
 assert.equal(ps.status,0);
 await expect.poll(async()=>(await status()).os_callback_count,{timeout:15000}).toBe(before.os_callback_count+1);
 assert.equal((await status()).authorization_status,"not_authorized");
 await workbench.getByRole("button",{name:"f1",exact:true}).click();
 const props=workbench.getByRole("textbox",{name:"Thuộc tính JSON"});
 assert.equal(JSON.parse(await props.inputValue()).rank,14);
 // Save genuinely incomplete JSON and a partial numeric value, not just
 // an already queued valid change. Change the actual MapLibre camera.
 await props.fill(partial);
 await workbench.getByLabel("Kinh độ",{exact:false}).fill("-");
 await workbench.getByLabel("Vĩ độ",{exact:false}).fill("10.");
 const camera=workbench.getByLabel("Vùng nhìn bản đồ",{exact:true});
 const start=await camera.innerText();
 const canvas=workbench.getByLabel("Bản đồ bản nháp native đang cấp quyền").locator("canvas.maplibregl-canvas");
 await expect(canvas).toBeVisible();
 await canvas.hover();
 await page.mouse.wheel(0,-480);
 await expect(camera).not.toHaveText(start,{timeout:10000});
 await expect(workbench.getByLabel("Trạng thái lưu Workbench")).toHaveText("Đã lưu trạng thái Workbench trên thiết bị");
 await expect.poll(async()=>{
   const r=await readCheckpoint(page);return r.state?.form?.attributes;
 }).toBe(partial);
 const stored=await readCheckpoint(page);
 assert.equal(stored.state.form.longitude,"-");assert.equal(stored.state.form.latitude,"10.");
 assert.equal(stored.state.selected_feature,"f1");assert.equal(stored.stale,false);
 savedCamera=stored.state.viewport;savedCaption=await camera.innerText();rawOperation=stored.state.form.operation;
 // The synthetic .invalid profile cannot reach a server. An attempted
 // renewal must preserve the old signed offline lease and exact saved form.
 await workbench.getByRole("button",{name:"Gia hạn phiên trực tuyến",exact:true}).click();
 await expect(workbench.getByText("Mất kết nối máy chủ. Phiên offline cũ vẫn có hiệu lực trong thời hạn còn lại.",{exact:true})).toBeVisible({timeout:20000});
 await expect(props).toHaveValue(partial);
 assert.deepEqual((await readCheckpoint(page)).state,stored.state);

 await expect(workbench.getByRole("button",{name:/^[0-9a-f]{8} · queued$/})).toHaveCount(0);
 // Switching the diagnostics drawer must keep the single checkpoint owner.
 await page.locator(".studio-diagnostics").getByRole("button",{name:"Đóng",exact:true}).click();
 await expect(workbench).not.toBeVisible();
 await page.getByRole('textbox',{name:'Dòng lệnh GIS'}).focus();
 const input=page.getByRole("textbox",{name:"Dòng lệnh GIS"});await input.fill("HELP.DIAGNOSTICS");await input.press("Enter");
 await expect(props).toHaveValue(partial);
 await expect(camera).toHaveText(savedCaption);
 // No normal Close Session: terminate both UI and parent in finally after
 // the durable acknowledgement, then open a new process and WebView profile.
});
await withStudio(async(page,workbench)=>{
 const props=workbench.getByRole("textbox",{name:"Thuộc tính JSON"});
 await expect(workbench.getByRole("button",{name:"f1",exact:true})).toHaveAttribute("aria-pressed","true");
 await expect(props).toHaveValue(partial);
 await expect(workbench.getByLabel("Kinh độ",{exact:false})).toHaveValue("-");
 await expect(workbench.getByLabel("Vĩ độ",{exact:false})).toHaveValue("10.");
 await expect(workbench.getByLabel("Vùng nhìn bản đồ")).toHaveText(savedCaption);
 const restored=await readCheckpoint(page);assert.deepEqual(restored.state.viewport,savedCamera);assert.equal(restored.state.form.operation,rawOperation);
 // Incomplete input remains a form and is rejected at explicit submit.
 await workbench.getByRole("button",{name:"Lưu nháp mã hóa",exact:true}).click();
 await expect(workbench.getByText("MANAGED_INVALID_REQUEST",{exact:false})).toBeVisible();
 await expect(props).toHaveValue(partial);
 await expect(workbench.getByRole("button",{name:/^[0-9a-f]{8} · queued$/})).toHaveCount(0);
 const edited={name:"Packaged Studio QA edit",rank:15,raw:"-"};
 await props.fill(JSON.stringify(edited));
 await workbench.getByLabel("Kinh độ",{exact:false}).fill("106.7");
 await workbench.getByLabel("Vĩ độ",{exact:false}).fill("10.8");
 await workbench.getByRole("button",{name:"Lưu nháp mã hóa",exact:true}).click();
 await expect(workbench.getByText("Đã mã hóa và lưu bản nháp vào hàng chờ trên máy.",{exact:true})).toBeVisible();
 const queued=workbench.getByRole("button",{name:/^[0-9a-f]{8} · queued$/});
 await expect(queued).toHaveCount(1);
 selectedOperation=await queued.innerText();
 assert.equal(selectedOperation,rawOperation.slice(0,8)+" · queued");
 const submitted=await readCheckpoint(page);assert.equal(submitted.state.form,null);assert.deepEqual(submitted.state.viewport,savedCamera);
 await workbench.getByRole("button",{name:"Đóng phiên",exact:true}).click();
 await expect(workbench.getByRole("button",{name:"Mở lại phiên native",exact:true})).toBeVisible();
});
await withStudio(async(page,workbench)=>{
 const queued=workbench.getByRole("button",{name:/^[0-9a-f]{8} · queued$/});
 await expect(queued).toHaveCount(1);
 assert.equal(await queued.innerText(),selectedOperation);
 await expect(workbench.getByRole("button",{name:"f1",exact:true})).toHaveAttribute("aria-pressed","true");
 await expect(workbench.getByLabel("Vùng nhìn bản đồ")).toHaveText(savedCaption);
 assert.deepEqual((await readCheckpoint(page)).state.viewport,savedCamera);
 await queued.click();
 await expect(workbench.getByText(/Bản nháp đã lưu:.*Packaged Studio QA edit/)).toBeVisible();
 await expect(workbench.getByText(/Bản nháp đã lưu:.*"raw":"-"/)).toBeVisible();
 await workbench.getByRole("button",{name:"Đóng phiên",exact:true}).click();
 await expect(workbench.getByRole("button",{name:"Mở lại phiên native",exact:true})).toBeVisible();
});
}finally{registry("Unregister");}
await writeFile(path.join(output,"qa-workbench-receipt.json"),JSON.stringify({status:"passed",actual_webview2:true,actual_pinned_sidecar:true,synthetic_signed_fixture:true,distinct_process_reopen:true,offline_renderer:true,queued_edit_survived:true,raw_attribute_survived:true,unsubmitted_invalid_json_restored:true,partial_coordinate_restored:true,selected_feature_restored:true,viewport_restored:true,drawer_retains_form:true,invalid_submit_refused:true,atomic_form_to_outbox:true,offline_renewal_keeps_original_lease:true,viewport:savedCamera,windows_protocol_activation_reached_native:true,unmatched_callback_rejected:true,transient_registration_removed:true,live_auth:false,release_qualified:false},null,2)+"\n");
console.log("PACKAGED_MANAGED_WEBVIEW2_OFFLINE_REOPEN_PASS");
