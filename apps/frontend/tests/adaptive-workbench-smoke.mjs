import {chromium} from "@playwright/test";
import assert from "node:assert/strict";
import {mkdir} from "node:fs/promises";
import {fileURLToPath} from "node:url";
const base=process.env.OVG_LAB_URL||"https://dev.openvietgis.cloud";
const origin=new URL(base).origin;
const org="08400000-0000-4000-8000-000000000001",pid="08400000-0000-4000-8000-000000000002";
const args=["--no-sandbox","--use-angle=swiftshader","--enable-unsafe-swiftshader"];
if(process.env.OVG_TEST_LOOPBACK==="1")args.push("--host-resolver-rules=MAP dev.openvietgis.cloud 127.0.0.1");
const browser=await chromium.launch({headless:true,args});
const errors=[],unknown=new Set();
const output=new URL("../test-results/",import.meta.url);
await mkdir(output,{recursive:true});
try{
 const page=await browser.newPage({viewport:{width:1440,height:900}});
 page.on("pageerror",e=>{errors.push(e.message);console.log("PAGE ERROR",e.message)});
 // Explicit, isolated browser fixture: no writes, credentials, or production data.
 await page.route("**/*",async route=>{
  const req=route.request(),u=new URL(req.url()),p=u.pathname;
  if(u.origin!==origin)return route.abort();
  if(!p.startsWith("/api/v1/"))return route.continue();
  if(req.method()!=="GET")return route.fulfill({status:405,json:{detail:"Read-only fixture"}});
  let body;
  if(p.endsWith("/me"))body={id:"08400000-0000-4000-8000-000000000003",display_name:"Kiểm thử Workbench",status:"active"};
  else if(p.endsWith("/auth/providers"))body=[{id:"fixture",display_name:"Identity fixture"}];
  else if(p.endsWith("/me/avatar"))body={data_url:null};
  else if(p.endsWith("/me/organizations"))body=[{id:org,name:"Fixture GIS",role:"owner",status:"active"}];
  else if(p===`/api/v1/organizations/${org}/members`||p===`/api/v1/organizations/${org}/grants`)body=[];
  else if(p.endsWith("/projects"))body=[{id:pid,organization_id:org,name:"Dự án kiểm thử SPEC 084",slug:"fixture",status:"active"}];
  else if(p.endsWith("/map"))body={configuration_revision:1,configuration:{layers:[],basemap:"grid",default_viewpoint:null}};
  else if(p.endsWith("/effective-permissions"))body={permissions:["project.read","project.edit","project.manage"]};
  else if(p.endsWith("/access/mine"))body={restricted:false,rules:[]};
  else if(["/extensions/activations","/layers","/sources","/cad/documents","/rasters","/3d/scenes","/3d/models","/3d/tilesets","/partner-contributions","/collaboration/notifications","/collaboration/comment-pins","/collaboration/tasks","/collaboration/messages","/collaboration/members","/collaboration/edit-locks"].some(x=>p.endsWith(x)))body={items:[],next_after_id:null};
  else {unknown.add(p.replace("/api/v1/organizations/"+org+"/projects/"+pid,"/project"));return route.fulfill({status:404,json:{detail:"Fixture not found"}})}
  return route.fulfill({json:body});
 });
 await page.goto(origin+"/app/organizations/"+org+"/projects/"+pid+"/spatial",{waitUntil:"domcontentloaded",timeout:30000});
 await page.locator(".ovg-rail-host .ovg-adaptive-rail").waitFor({timeout:45000}).catch(async e=>{console.log("STARTUP_URL",page.url());console.log("STARTUP_BODY",(await page.locator("body").innerText()).slice(0,2000));console.log("UNMATCHED_FIXTURE_ENDPOINTS",JSON.stringify([...unknown]));throw e});
 const rail=page.locator(".ovg-rail-host"),button=name=>rail.getByRole("button",{name,exact:true});
 await page.waitForFunction(()=>document.querySelector('[data-testid=map-engine-ready]')?.getAttribute("data-ready")==="true",null,{timeout:30000});
 const canvas=page.locator('[data-testid="map-canvas"]');
 await page.getByTestId("studio-dockview").waitFor();
 assert.equal(await rail.locator(".ovg-rail-modes button").count(),5);
 assert.deepEqual(await rail.locator(".ovg-rail-modes button").evaluateAll(buttons=>buttons.map(b=>b.getAttribute("aria-label"))),["Home","GIS","CAD","3D","Flycam"]);
 assert.equal(await rail.locator(".ovg-rail-end button").count(),2);
 assert.equal(await rail.locator(".ovg-rail-end button[aria-pressed]").count(),0);
 assert.equal(await page.locator(".ovg-rail-account .ovg-account-trigger").count(),1);
 assert.equal(await page.locator(".qgis-browser").count(),1);
 assert.equal(await page.locator(".qgis-layers").count(),1);
 assert.equal(await page.locator(".ovg-studio-dockview").count(),1);
 await canvas.evaluate(el=>el.dataset.adaptiveProbe="same-map");
 for(const area of ["Flycam","GIS"]){
  await button(area).click({timeout:7000});
  assert.equal(await button(area).getAttribute("aria-pressed"),"true");
  if(area!=="GIS")await page.locator(".ovg-context-toolbar").waitFor();
  assert.equal(await canvas.getAttribute("data-adaptive-probe"),"same-map");
 }
 // Utilities must not change the selected production workspace.
 await button("AI").click();
 await page.locator(".ovg-ai-dock-host").waitFor();
 assert.equal(await button("GIS").getAttribute("aria-pressed"),"true");
 assert.equal(await canvas.getAttribute("data-adaptive-probe"),"same-map");
 await page.getByRole("button",{name:"Đóng AI Copilot",exact:true}).click();
 await page.locator(".ovg-ai-dock-host").waitFor({state:"hidden"});
 await button("Plugin").click();
 const marketplace=page.getByRole("dialog",{name:"Chợ ứng dụng",exact:true});
 await marketplace.waitFor();
 assert.equal(await button("GIS").getAttribute("aria-pressed"),"true");
 await marketplace.getByRole("button",{name:"Đóng",exact:true}).click();
 await marketplace.waitFor({state:"hidden"});
 // Home owns organization and project permissions without changing the map.
 for(const [label,expected] of [["Thành viên và quyền tổ chức",""],["Quyền truy cập dự án",pid]]){
  await button("Home").click();
  const homePicker=page.getByRole("dialog",{name:"Mở dự án"});
  await homePicker.getByRole("button",{name:label,exact:true}).click();
  const access=page.getByRole("dialog",{name:"Phân quyền tổ chức & dự án"});
  await access.waitFor();
  assert.equal(await access.getByRole("combobox",{name:"Phạm vi quyền"}).inputValue(),expected);
  await access.getByRole("button",{name:"Đóng",exact:true}).click();
  await access.waitFor({state:"hidden"});
  assert.equal(await canvas.getAttribute("data-adaptive-probe"),"same-map");
 }
 const account=page.getByRole("button",{name:"Menu tài khoản",exact:true});
 await account.click();
 await page.locator(".ovg-rail-account .ovg-account-popover").waitFor({state:"visible"});
 assert.ok(await page.locator(".ovg-account-popover").getByRole("button",{name:"Đăng xuất",exact:true}).isVisible());
 await account.click();
 await page.locator(".ovg-account-popover").waitFor({state:"hidden"});
 await page.mouse.move(900,460);
 await page.waitForTimeout(400);
 await page.screenshot({path:fileURLToPath(new URL("adaptive-gis.png",output)),animations:"disabled"});
 const headerSearch=page.locator(".ovg-workbench-search-button");
 await headerSearch.click();
 await page.getByRole("dialog",{name:"Tìm công cụ và lệnh"}).waitFor({timeout:10000});
 const search=page.getByRole("combobox",{name:"Tìm lệnh Workbench"});
 await search.fill("buffer");
 assert.ok(await page.locator(".ovg-palette-result").count()>=1);
 await search.press("ArrowDown");
 assert.ok(await search.evaluate(el=>document.getElementById(el.getAttribute("aria-activedescendant"))?.getAttribute("aria-selected")==="true"));
 await page.screenshot({path:fileURLToPath(new URL("adaptive-command-palette.png",output)),animations:"disabled"});
 await page.keyboard.press("Escape");
 await page.getByRole("dialog",{name:"Tìm công cụ và lệnh"}).waitFor({state:"hidden"});
 await page.locator('.ovg-command-palette[aria-modal="true"]').waitFor({state:"detached"});
 await page.waitForFunction(()=>document.activeElement?.matches(".ovg-workbench-search-button"),null,{timeout:3000});
 const projectMenu=page.getByTestId("gis-ribbon").getByRole("button",{name:"Dự án",exact:true});
 await projectMenu.click();
 await page.getByRole("region",{name:"Menu Dự án",exact:true}).waitFor();
 assert.equal(await projectMenu.getAttribute("aria-expanded"),"true");
 await page.keyboard.press("Escape");
 await page.keyboard.press("Control+k");
 await search.waitFor({state:"visible"});
 await search.fill("OPEN");
 // Run consecutive UI actions within one exit animation, independently of the
 // machine's Playwright round-trip latency.
 await search.evaluate(async input=>{
  const tick=()=>new Promise(resolve=>setTimeout(resolve,0));
  input.dispatchEvent(new KeyboardEvent("keydown",{key:"Enter",bubbles:true,cancelable:true}));
  await tick();
  const picker=document.querySelector('.ovg-ws[aria-modal="true"]');
  const close=picker?.querySelector('[aria-label="Đóng"]');
  if(!(close instanceof HTMLElement))throw Error("OPEN did not show the project picker");
  window.dispatchEvent(new Event("ovg:open-command-palette"));
  await tick();
  if(input.getAttribute("aria-expanded")!=="false")throw Error("Picker lost modal ownership");
  close.click();
  await tick();
  if(picker.isConnected||!input.isConnected)throw Error("Expected the picker closed during the palette exit");
  const header=document.querySelector(".ovg-workbench-search-button");
  const r=header.getBoundingClientRect(),hit=document.elementFromPoint(r.x+r.width/2,r.y+r.height/2);
  if(!header.contains(hit))throw Error("Closing palette intercepts Workbench search");
  header.click();
 });
 await page.waitForFunction(()=>document.querySelector('.ovg-command-palette input[role="combobox"]')?.getAttribute("aria-expanded")==="true");
 assert.equal(await search.inputValue(),"");
 await page.keyboard.press("Escape");
 await page.locator('.ovg-command-palette[aria-modal="true"]').waitFor({state:"detached"});
 await headerSearch.click();
 await search.fill("OPEN");
 await search.press("Enter");
 const picker=page.getByRole("dialog",{name:"Mở dự án"});
 await picker.waitFor();
 await page.locator('.ovg-command-palette[aria-modal="true"]').waitFor({state:"detached"});
 await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
 assert.ok(await picker.evaluate(el=>el.contains(document.activeElement)),"Picker should retain focus after palette teardown");
 await picker.getByRole("button",{name:"Đóng",exact:true}).click();
 // Source browser uses a real existing source-manager tab.
 await page.locator(".ovg-browser-providers").getByRole("button",{name:"CSV / Văn bản",exact:false}).click();
 await page.getByRole("dialog",{name:"Quản lý nguồn dữ liệu"}).waitFor({timeout:10000});
 await page.getByRole("dialog",{name:"Quản lý nguồn dữ liệu"}).getByRole("button",{name:"Đóng",exact:true}).click();
 console.log("GIS rail/context commands, retained map DOM, real source manager, Ctrl+K / Escape PASS");
 // CAD and 3D are actual existing renderer transitions (not new mock canvases).
 await button("CAD").click({timeout:8000});
 await page.locator('[data-workspace-mode="cad"]').waitFor({timeout:15000});
 await page.getByRole("heading",{name:"Kho bản vẽ CAD của dự án"}).waitFor({timeout:15000});
 await button("GIS").click({timeout:8000});
 await page.locator('[data-workspace-mode="gis"]').waitFor({timeout:15000});
 assert.equal(await canvas.getAttribute("data-adaptive-probe"),"same-map");
 console.log("CAD vault / GIS renderer round-trip PASS");
 for(const width of [1440,1024,768,390]){
  await page.setViewportSize({width,height:900});
  await page.waitForTimeout(220);
  const w=await page.evaluate(()=>({inner:innerWidth,body:document.documentElement.scrollWidth}));
  assert(w.body<=w.inner+1,"Page overflow at "+width+": "+w.body);
  assert(await rail.isVisible());
 }
 console.log("Responsive document / rail at 1440, 1024, 768 and 390 PASS");
 assert.equal(errors.length,0,errors.join("; "));
 console.log("Read-only fixture unknown endpoints:",JSON.stringify([...unknown]));
 console.log("No browser page errors; not live authentication or full feature acceptance.");
}finally{await browser.close()}
