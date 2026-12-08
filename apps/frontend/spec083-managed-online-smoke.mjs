// Actual Windows browser + OS callback + packaged Tauri/SQLCipher journey.
// Server is an explicitly isolated, synthetic HTTPS fixture, NOT PostGIS or
// production OAuth. No current-user CA install, hosts edit, or policy change.
import {chromium,expect} from "@playwright/test";
import assert from "node:assert/strict";
import {spawn,spawnSync} from "node:child_process";
import {mkdtemp,readFile,writeFile,readdir,rm,lstat} from "node:fs/promises";
import {tmpdir} from "node:os";
import path from "node:path";
import {startOnlineQa} from "../../tests/desktop-server/online-qa-fixture.mjs";

const exe=process.env.OVG_MANAGED_QA_EXE,output=process.env.OVG_MANAGED_QA_EVIDENCE,tls=process.env.OVG_MANAGED_QA_TLS_FIXTURE;
assert.ok(process.platform==="win32"&&[exe,output,tls].every(p=>p&&path.isAbsolute(p)));
const manifest=JSON.parse(await readFile(path.join(output,"package-manifest.json"),"utf8"));
const profile=manifest.profile,ns=profile.qa_namespace;
assert.equal(manifest.mode,"online-qa");assert.equal(manifest.release_qualified,false);assert.ok(profile.qa_loopback&&/^[0-9a-f]{32}$/.test(ns));
assert.equal(manifest.identity.qa_namespace,ns);assert.equal(manifest.identifier,"cloud.openvietgis.qa.managed."+ns);
const local=process.env.LOCALAPPDATA,qaRoot=path.join(local,"OpenVietGIS","ManagedCandidateQA",ns,"v1"),slotRoot=path.join(qaRoot,manifest.identity.slot);
const browserRoot=path.join(tmpdir(),"OpenVietGIS-QA-Browser-"+ns);
const normalRoot=path.join(local,"OpenVietGIS","ManagedCandidate","v1");
const list=async folder=>readdir(folder).catch(e=>{if(e.code==="ENOENT")return [];throw e});
const normalBefore=(await list(normalRoot)).sort();
assert.deepEqual(await list(qaRoot),[],"fresh isolated native vault");
assert.deepEqual(await list(browserRoot),[],"fresh private QA browser root");
assert.deepEqual(await list(path.join(local,manifest.identifier,"standalone")),[]);
const transientProfiles=new Set(),knownBrowsers=new Set(),usedAuthDirs=new Set();
let registered=false,service,callbackMode=[],stage="setup";
const mark=s=>{stage=s;console.log("ONLINE_QA_STAGE "+s)};
function registry(flag){
 const r=spawnSync(exe,[flag],{windowsHide:true,stdio:"pipe",encoding:"utf8",timeout:20000});
 assert.equal(r.status,0,"owned QA protocol "+flag);assert.equal(r.stdout.trim(),"MANAGED_PROTOCOL_OK");
}
const invoke=(page,command)=>page.evaluate(c=>window.__TAURI__.core.invoke("desktop_managed_request",{command:c}),command);
const status=page=>page.evaluate(()=>window.__TAURI__.core.invoke("desktop_managed_candidate_status"));
async function attachCDP(root,match){
 for(const dir of [root,path.join(root,"EBWebView")]){
  try{
   const [port,endpoint]=(await readFile(path.join(dir,"DevToolsActivePort"),"utf8")).trim().split(/\r?\n/);
   if(!/^\d+$/.test(port)||!endpoint?.startsWith("/devtools/browser/"))continue;
   const targets=await fetch("http://127.0.0.1:"+port+"/json/list",{signal:AbortSignal.timeout(1000)});
   if(!targets.ok||!(await targets.json()).some(t=>t.type==="page"&&match(t.url)))continue;
   const browser=await chromium.connectOverCDP("ws://127.0.0.1:"+port+endpoint,{timeout:1500});
   const page=browser.contexts().flatMap(c=>c.pages()).find(p=>match(p.url()));
   if(page)return {browser,page};
   await browser.close().catch(()=>{});
  }catch{}
 }
 return null;
}
async function closeOwnedBrowser(browser){
 try{const cdp=await browser.newBrowserCDPSession();await cdp.send("Browser.close")}catch{}
 await browser.close().catch(()=>{});
}
async function withStudio(check){
 const folder=await mkdtemp(path.join(tmpdir(),"ovg-managed-online-webview2-"));transientProfiles.add(folder);
 const app=spawn(exe,[],{windowsHide:true,stdio:"ignore",env:{...process.env,WEBVIEW2_USER_DATA_FOLDER:folder,
   WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS:"--remote-debugging-port=0 --remote-debugging-address=127.0.0.1"}});
 const exited=new Promise((resolve,reject)=>{app.once("exit",resolve);app.once("error",reject)});
 let connection;
 try{
  await expect.poll(async()=>{if(app.exitCode!==null)return false;connection=await attachCDP(folder,u=>/^(https?:\/\/tauri\.localhost|tauri:\/\/localhost)/.test(u));return !!connection},{timeout:40000}).toBe(true);
  const {page}=connection;await connection.browser.contexts()[0].setOffline(true); // only renderer; native HTTPS remains independent
  page.on("dialog",d=>void d.accept().catch(()=>{}));
  // Managed confirmations use the in-app dialog (ui-dialog); accept each one, as the native handler above does.
  await page.addLocatorHandler(page.getByRole("dialog",{name:"Xác nhận",exact:true}),d=>d.getByRole("button",{name:"Đồng ý",exact:true}).click());
  await page.locator(".studio-home").waitFor({timeout:20000});
  await page.getByRole('textbox',{name:'Dòng lệnh GIS'}).focus();
  const input=page.getByRole("textbox",{name:"Dòng lệnh GIS"});await input.fill("HELP.DIAGNOSTICS");
  await expect(page.getByRole("listbox",{name:"Lệnh khả dụng"}).getByRole("button",{name:/^HELP\.DIAGNOSTICS /})).toBeEnabled();
  await input.press("Enter");
  const workbench=page.getByRole("region",{name:"Phiên quản lý bản đồ native thử nghiệm"});
  await expect(workbench).toBeVisible();
  try{await check(page,workbench)}catch(error){
   // Keep test diagnostics restricted to this synthetic fixture and fixed
   // error names. Never print a URL, browser page body, token or credential.
   const alerts=await workbench.getByRole("alert").allTextContents().catch(()=>[]);
   const fixed=alerts.flatMap(t=>t.match(/MANAGED_[A-Z_]+/g)??[]);
   const buttons=await workbench.getByRole("button").allTextContents().catch(()=>[]);
   console.error("ONLINE_QA_UI_FAILURE "+JSON.stringify({stage,errors:fixed,buttons:buttons.map(t=>t.trim()).filter(t=>t.length<=90).slice(0,30)}));
   throw error;
  }
 }finally{
  if(connection)await closeOwnedBrowser(connection.browser);
  if(app.exitCode===null)app.kill();
  await exited;
 }
}
async function authorize(page,workbench,recovering){
 const before=await status(page);
 assert.equal(before.connected,false);
 await workbench.getByRole("button",{name:recovering?"Đăng nhập lại để khôi phục kho cũ":"Thử cấp quyền qua trình duyệt Windows",exact:true}).click();
 let auth,dir;
 await expect.poll(async()=>{
  for(const name of await list(browserRoot)){
   if(!/^[0-9a-f]{32}$/.test(name)||usedAuthDirs.has(name))continue;
   const candidate=path.join(browserRoot,name);
   const found=await attachCDP(candidate,u=>u.startsWith(profile.origin+"/desktop/authorize?"));
   if(found){dir=name;auth=found;return true}
  }
  return false;
 },{timeout:30000}).toBe(true);
 usedAuthDirs.add(dir);knownBrowsers.add(auth.browser);
 try{
  await auth.page.getByRole("button",{name:"Cấp quyền QA",exact:true}).click();
  const link=auth.page.getByRole("link",{name:"Mở OpenVietGIS Studio",exact:true});
  await expect(link).toBeVisible();
  // The consent response is created by the TLS fixture, not injected into
  // Studio. Prefer the actual external-protocol browser navigation.
  const callback=await link.getAttribute("href");
  assert.ok(callback?.startsWith("openvietgis-desktop://auth/callback#")&&callback.length<2048&&!/['\r\n\0]/.test(callback));
  await link.click({timeout:5000}).catch(()=>{});
  let direct=false;
  try{await expect.poll(async()=>(await status(page)).authorization_status,{timeout:3500}).toBe("callback_validated");direct=true}catch{}
  if(!direct){
   // Chromium may require a native external-app confirmation unavailable
   // to CDP. Hand the exact browser-produced URI to Windows ShellExecute;
   // still traverse the real registered OS scheme, never invoke Rust gate
   // or renderer callback directly. Record this limitation explicitly.
   const now=await status(page);
   if(now.os_callback_count===before.os_callback_count&&now.authorization_status==="waiting_for_browser"){
    const r=spawnSync("powershell.exe",["-NoProfile","-NonInteractive","-Command","Start-Process -FilePath '"+callback+"'"],{windowsHide:true,stdio:"ignore",timeout:10000});
    assert.equal(r.status,0);
   }
  }
  await expect.poll(async()=>(await status(page)).authorization_status,{timeout:15000}).toBe("callback_validated");
  assert.equal((await status(page)).os_callback_count,before.os_callback_count+1);
  callbackMode.push(direct?"browser_protocol_click":"browser_uri_via_windows_shell");
 }finally{await closeOwnedBrowser(auth.browser);knownBrowsers.delete(auth.browser)}
 await workbench.getByRole("button",{name:recovering?"Xác thực và phục hồi":"Cấp quyền và mở kho offline",exact:true}).click();
 await expect(workbench.getByText("Đang mở phiên bảo vệ",{exact:true})).toBeVisible({timeout:20000});
 await expect(workbench.getByRole("button",{name:"f1",exact:true})).toBeVisible({timeout:15000});
}
const props=workbench=>workbench.getByRole("textbox",{name:"Thuộc tính JSON",exact:true});
const activeQueue=workbench=>workbench.getByRole("region",{name:"Thao tác chờ đồng bộ",exact:true});
const archive=workbench=>workbench.getByRole("region",{name:"Phục hồi thao tác phiên trước",exact:true});
const outboxRow=(w,id,state)=>activeQueue(w).getByRole("button",{name:id.slice(0,8)+" · "+state,exact:true}).locator("..");
const archivedRow=(w,id,state)=>archive(w).getByRole("button",{name:id.slice(-12)+" · "+state,exact:true}).locator("..");
async function queue(page,w,name,rank){
 await props(w).fill(JSON.stringify({name,rank}));
 await expect(w.getByLabel("Trạng thái lưu Workbench")).toHaveText("Đã lưu trạng thái Workbench trên thiết bị");
 const checkpoint=await invoke(page,{kind:"workbench_get"}),id=checkpoint.state.form.operation;
 assert.ok(/^[0-9a-f-]{36}$/.test(id));
 await w.getByRole("button",{name:"Lưu nháp mã hóa",exact:true}).click();
 await expect(outboxRow(w,id,"queued")).toBeVisible();
 return id;
}
let first,absent,replacement,rawCheckpoint,replacementCheckpoint,reviewedEdits,serverEvidence;
const incompleteReplacement='[{"op_type":"update","feature_id":"f1","properties":{"name":"qa-unfinished-replacement';
const partial="{\"name\":\"online-qa-incomplete";
async function safeRemove(target,expectedParent){
 assert.equal(path.dirname(target),expectedParent);
 const info=await lstat(target).catch(e=>{if(e.code==="ENOENT")return null;throw e});
 if(info){assert.ok(info.isDirectory()&&!info.isSymbolicLink());await rm(target,{recursive:true,force:true,maxRetries:5,retryDelay:300})}
}
try{
 service=await startOnlineQa(profile,tls);
 registry("--managed-protocol-register-qa");registered=true;
 mark("first_browser_enrollment");
 await withStudio(async(page,w)=>{
  await authorize(page,w,false);
  await w.getByRole("button",{name:"f1",exact:true}).click();
  assert.equal(JSON.parse(await props(w).inputValue()).rank,14);
  mark("one_commit_lost_ack");
  first=await queue(page,w,"online-qa-accepted",31);
  await outboxRow(w,first,"queued").getByRole("button",{name:"Gửi thao tác",exact:true}).click();
  await expect(outboxRow(w,first,"unknown")).toBeVisible({timeout:20000});
  assert.equal(service.evidence().counts.commit_requests,1);
  // Preserve an unsent action and a genuinely incomplete form separately.
  absent=await queue(page,w,"online-qa-never-sent",32);
  await props(w).fill(partial);await w.getByLabel("Kinh độ",{exact:false}).fill("-");
  await expect(w.getByLabel("Trạng thái lưu Workbench")).toHaveText("Đã lưu trạng thái Workbench trên thiết bị");
  rawCheckpoint=await invoke(page,{kind:"workbench_get"});
  assert.equal(rawCheckpoint.state.form.attributes,partial);
  assert.equal(rawCheckpoint.state.form.longitude,"-");
  await w.getByRole("button",{name:"Khóa phiên",exact:true}).click();
  await expect(w.getByRole("button",{name:"Đăng nhập lại để khôi phục kho cũ",exact:true})).toBeVisible();
 });
 mark("second_browser_same_owner_recovery");
 await withStudio(async(page,w)=>{
  await authorize(page,w,true);
  await expect(props(w)).toHaveValue(partial);
  assert.deepEqual((await invoke(page,{kind:"workbench_get"})).state,rawCheckpoint.state);
  const archived=await invoke(page,{kind:"recovery_list",after:null,limit:100});
  assert.equal(archived.items.length,2);
  const oldFirst=archived.items.find(r=>r.operation_id.endsWith(first)),oldAbsent=archived.items.find(r=>r.operation_id.endsWith(absent));
  assert.equal(oldFirst.state,"unknown");assert.equal(oldAbsent.state,"queued");
  first=oldFirst.operation_id;absent=oldAbsent.operation_id;
  mark("historical_receipt_and_fence");
  mark("reconcile_accepted");
  await archivedRow(w,first,"unknown").getByRole("button",{name:"Đối soát biên nhận",exact:true}).click();
  await expect(archivedRow(w,first,"acknowledged")).toBeVisible();
  mark("missing_receipt");
  await archivedRow(w,absent,"queued").getByRole("button",{name:"Đối soát biên nhận",exact:true}).click();
  await expect(w.getByText("Chưa có biên nhận xác thực khớp thao tác. Giữ nguyên trạng thái; không được tự gửi lại.",{exact:true})).toBeVisible();
  mark("retire_old_session");
  await archivedRow(w,absent,"queued").getByRole("button",{name:"Khóa phiên cũ và xác minh",exact:true}).click();
  await expect(archivedRow(w,absent,"not_applied")).toBeVisible();
  mark("open_replacement_review");
  await archivedRow(w,absent,"not_applied").getByRole("button",{name:"Soạn bản thay thế",exact:true}).click();
  const panel=w.getByRole("region",{name:"Đối chiếu bản thay thế",exact:true});
  await expect(panel).toBeVisible();
  mark("read_current_comparison");
  assert.equal(JSON.parse(await panel.locator("label").filter({hasText:/^Dữ liệu hiện tại/}).locator("textarea").inputValue())[0].properties.name,"online-qa-accepted");
  const editor=panel.getByLabel("Nội dung thay thế",{exact:true}),edits=JSON.parse(await editor.inputValue());
  assert.equal(edits[0].properties.name,"online-qa-never-sent");
  reviewedEdits=edits;
  mark("save_incomplete_replacement");
  await editor.fill(incompleteReplacement);
  await expect(panel.getByLabel("Trạng thái lưu bản thay thế")).toHaveText("Đã lưu bản thay thế trên thiết bị");
  replacementCheckpoint=await invoke(page,{kind:"recovery_draft_get"});
  assert.equal(replacementCheckpoint.draft.raw_edits,incompleteReplacement);
  assert.equal(replacementCheckpoint.draft.old_id,absent);
  await panel.getByRole("checkbox").check();
  await panel.getByRole("button",{name:"Lưu bản thay thế vào hàng chờ",exact:true}).click();
  await expect(w.getByRole("alert").filter({hasText:"MANAGED_INVALID_REQUEST"})).toBeVisible();
  assert.equal((await invoke(page,{kind:"recovery_draft_get"})).draft.raw_edits,incompleteReplacement);
  assert.equal((await invoke(page,{kind:"outbox",after:null,limit:100})).items.length,0);
  // Confirm again, but close normally instead of submitting. Consent is
  // deliberately ephemeral: the next process must require a fresh click.
  await panel.getByRole("checkbox").check();
  await w.getByRole("button",{name:"Đóng phiên",exact:true}).click();
  await expect(w.getByRole("button",{name:"Mở lại phiên native",exact:true})).toBeVisible();
 });
 mark("third_process_restore_replacement_editor");
 await withStudio(async(page,w)=>{
  await w.getByRole("button",{name:"Mở lại phiên native",exact:true}).click();
  await expect(w.getByText("Đang mở phiên bảo vệ",{exact:true})).toBeVisible({timeout:15000});
  const panel=w.getByRole("region",{name:"Đối chiếu bản thay thế",exact:true});
  await expect(panel).toBeVisible();
  const editor=panel.getByLabel("Nội dung thay thế",{exact:true});
  await expect(editor).toHaveValue(incompleteReplacement);
  await expect(panel.getByRole("checkbox")).not.toBeChecked();
  await expect(panel.getByRole("button",{name:"Lưu bản thay thế vào hàng chờ",exact:true})).toBeDisabled();
  const restored=await invoke(page,{kind:"recovery_draft_get"});
  assert.deepEqual(restored.draft,replacementCheckpoint.draft);
  assert.equal(restored.revision,replacementCheckpoint.revision);
  await expect(props(w)).toHaveValue(partial);
  mark("recheck_replacement");
  await panel.getByRole("button",{name:"Cập nhật đối chiếu",exact:true}).click();
  await expect(w.getByText("Đã tải dữ liệu hiện tại. Nội dung đang soạn vẫn giữ nguyên; cần đối chiếu và xác nhận lại.",{exact:true})).toBeVisible();
  await expect(editor).toHaveValue(incompleteReplacement);
  await expect(panel.getByRole("checkbox")).not.toBeChecked();
  reviewedEdits[0].properties={name:"online-qa-reviewed-replacement",rank:33};
  mark("edit_replacement");
  await editor.fill(JSON.stringify(reviewedEdits));
  await expect(panel.getByLabel("Trạng thái lưu bản thay thế")).toHaveText("Đã lưu bản thay thế trên thiết bị");
  await expect(panel.getByRole("button",{name:"Lưu bản thay thế vào hàng chờ",exact:true})).toBeDisabled();
  mark("confirm_replacement");
  await panel.getByRole("checkbox").check();
  mark("queue_replacement");
  await panel.getByRole("button",{name:"Lưu bản thay thế vào hàng chờ",exact:true}).click();
  await expect(archivedRow(w,absent,"superseded")).toBeVisible();
  const queued=await invoke(page,{kind:"outbox",after:null,limit:100});
  assert.equal(queued.items.length,1);replacement=queued.items[0].operation;
  assert.equal(replacement,replacementCheckpoint.draft.operation);
  assert.notEqual(replacement,absent.slice(-36));assert.equal(queued.items[0].state,"queued");
  assert.equal((await invoke(page,{kind:"recovery_draft_get"})).draft,null);
  assert.equal(service.evidence().counts.commit_requests,1);
  mark("send_reviewed_replacement");
  await outboxRow(w,replacement,"queued").getByRole("button",{name:"Gửi thao tác",exact:true}).click();
  await expect(outboxRow(w,replacement,"acknowledged")).toBeVisible({timeout:20000});
  await expect(w.getByText("Máy chủ đã xác nhận thao tác.",{exact:true})).toBeVisible({timeout:15000});
  await expect(props(w)).toHaveValue(partial); // sync never drops raw draft
  await expect(w.getByLabel("Kinh độ",{exact:false})).toHaveValue("-");
  const after=await invoke(page,{kind:"workbench_get"});assert.deepEqual(after.state,rawCheckpoint.state);assert.equal(after.stale,true);
  const feature=await invoke(page,{kind:"feature",layer:profile.layers[0],feature:"f1"});
  assert.equal(feature.feature.properties.name,"online-qa-reviewed-replacement");
  await w.getByRole("button",{name:"Đóng phiên",exact:true}).click();
  await expect(w.getByRole("button",{name:"Mở lại phiên native",exact:true})).toBeVisible();
 });
 mark("fourth_process_resume");
 await withStudio(async(page,w)=>{
  await w.getByRole("button",{name:"Mở lại phiên native",exact:true}).click();
  await expect(w.getByText("Đang mở phiên bảo vệ",{exact:true})).toBeVisible({timeout:15000});
  await expect(props(w)).toHaveValue(partial);
  await expect(archivedRow(w,first,"acknowledged")).toBeVisible();
  await expect(archivedRow(w,absent,"superseded")).toBeVisible();
  await expect(outboxRow(w,replacement,"acknowledged")).toBeVisible();
  const final=await invoke(page,{kind:"feature",layer:profile.layers[0],feature:"f1"});
  assert.equal(final.feature.properties.rank,33);
  assert.equal((await invoke(page,{kind:"recovery_draft_get"})).draft,null);
  await w.getByRole("button",{name:"Khóa phiên",exact:true}).click();
  await expect(w.getByRole("button",{name:"Đăng nhập lại để khôi phục kho cũ",exact:true})).toBeVisible();
 });
 serverEvidence=service.evidence();
 assert.equal(serverEvidence.counts.exchanges,2);assert.equal(serverEvidence.counts.bootstraps,2);
 assert.equal(serverEvidence.counts.commit_requests,2);assert.equal(serverEvidence.counts.accepted,2);assert.equal(serverEvidence.counts.lost_ack,1);
 assert.equal(serverEvidence.counts.retired_sessions,1);assert.equal(serverEvidence.counts.unexpected,0);
 assert.ok(serverEvidence.operations.includes(first)&&!serverEvidence.operations.includes(absent)&&serverEvidence.operations.some(id=>id.endsWith(replacement)));
 const files=await list(slotRoot);
 assert.ok(files.includes("workspace.db")&&files.includes("authority.bin"));
 for(const file of ["workspace.db","authority.bin"]){
  const bytes=await readFile(path.join(slotRoot,file));assert.ok(!bytes.includes(Buffer.from("online-qa-incomplete"))&&!bytes.includes(Buffer.from("online-qa-reviewed-replacement")));
  if(file==="workspace.db")assert.ok(!bytes.subarray(0,16).equals(Buffer.from("SQLite format 3\0")));
 }
 mark("passed");
}catch(error){
 console.error("ONLINE_QA_FAILED_STAGE "+stage+" "+(error?.name??"Error"));
 // Assertion/Playwright diagnostics can include a one-time callback URL.
 // Persist only the test stage and aggregate synthetic counters.
 await writeFile(path.join(output,"qa-online-failure.json"),JSON.stringify({stage,kind:error?.name??"Error",server:service?.evidence()?.counts??null},null,2)+"\n");
 throw Error("Online QA failed at "+stage);
}finally{
 // Close only the QA browser processes/profiles created by this run.
 for(const b of knownBrowsers)await closeOwnedBrowser(b);
 try{if(registered)registry("--managed-protocol-unregister-qa")}finally{
  if(service)await service.close();
  for(const folder of transientProfiles)await safeRemove(folder,tmpdir());
  await safeRemove(browserRoot,tmpdir());
  await safeRemove(slotRoot,qaRoot);
  assert.deepEqual(await list(qaRoot),[]);
  assert.deepEqual((await list(normalRoot)).sort(),normalBefore);
 }
}
assert.equal(stage,"passed");
await writeFile(path.join(output,"qa-online-receipt.json"),JSON.stringify({
 status:"passed",actual_webview2:true,actual_external_windows_browser:true,callback_modes:callbackMode,
 native_https:true,pkce_exchange_count:2,synthetic_https_service:true,production_oauth:false,postgis:false,
 lost_ack_reconciled:true,never_sent_fenced:true,reviewed_replacement_once:true,raw_form_recovered:true,
 four_process_sessions:true,replacement_raw_restored:true,replacement_confirmation_reset:true,atomic_replacement_queue:true,encrypted_store:true,fixture_cleaned:true,release_qualified:false,server:serverEvidence
},null,2)+"\n");
console.log("PACKAGED_MANAGED_WINDOWS_ONLINE_QA_PASS");
