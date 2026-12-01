import {chromium} from "@playwright/test";
import assert from "node:assert/strict";
import {mkdir} from "node:fs/promises";
import {fileURLToPath} from "node:url";
const base=process.env.OVG_LAB_URL||"https://dev.openvietgis.cloud";
const origin=new URL(base).origin;
const org="fixture-org-084",pid="fixture-project-084";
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
  if(p.endsWith("/me"))body={id:"fixture-user-084",display_name:"Kiểm thử Workbench",status:"active"};
  else if(p.endsWith("/auth/providers"))body=[{id:"fixture",display_name:"Identity fixture"}];
  else if(p.endsWith("/me/avatar"))body={data_url:null};
  else if(p.endsWith("/me/organizations"))body=[{id:org,name:"Fixture GIS",role:"owner",status:"active"}];
  else if(p.endsWith("/projects"))body=[{id:pid,organization_id:org,name:"Dự án kiểm thử SPEC 084",slug:"fixture",status:"active"}];
  else if(p.endsWith("/effective-permissions"))body={permissions:["project.read","project.edit","project.manage"]};
  else if(p.endsWith("/access/mine"))body={restricted:false};
  else if(["/extensions/activations","/layers","/sources","/cad/documents","/rasters","/3d/scenes","/3d/models","/3d/tilesets","/partner-contributions","/collaboration/notifications","/collaboration/comment-pins","/collaboration/tasks","/collaboration/messages","/collaboration/members","/collaboration/edit-locks"].some(x=>p.endsWith(x)))body={items:[],next_after_id:null};
  else {unknown.add(p.replace("/api/v1/organizations/"+org+"/projects/"+pid,"/project"));return route.fulfill({status:404,json:{detail:"Fixture not found"}})}
  return route.fulfill({json:body});
 });
 await page.goto(origin+"/app/organizations/"+org+"/projects/"+pid+"/spatial",{waitUntil:"domcontentloaded",timeout:30000});
 await page.locator(".ovg-rail-host .ovg-adaptive-rail").waitFor({timeout:45000});
 const rail=page.locator(".ovg-rail-host"),button=name=>rail.getByRole("button",{name,exact:true});
 await page.waitForFunction(()=>document.querySelector('[data-testid=map-engine-ready]')?.getAttribute("data-ready")==="true",null,{timeout:30000});
 const canvas=page.locator('[data-testid="map-canvas"]');
 assert.equal(await rail.locator("button").count(),9);
 assert.equal(await page.locator(".ovg-rail-account .ovg-account-trigger").count(),1);
 assert.equal(await page.locator(".qgis-browser").count(),1);
 assert.equal(await page.locator(".qgis-layers").count(),1);
 assert.equal(await page.locator(".ovg-studio-dockview").count(),1);
 await canvas.evaluate(el=>el.dataset.adaptiveProbe="same-map");
 for(const area of ["Data","Flycam","Layout","GIS"]){
  await button(area).click({timeout:7000});
  assert.equal(await button(area).getAttribute("aria-pressed"),"true");
  if(area!=="GIS")await page.locator(".ovg-context-toolbar").waitFor();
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
 await page.keyboard.press("Control+k");
 await page.getByRole("dialog",{name:"Tìm công cụ và lệnh"}).waitFor({timeout:10000});
 await page.getByRole("textbox",{name:"Tìm lệnh Workbench"}).fill("buffer");
 assert.ok(await page.locator(".ovg-palette-result").count()>=1);
 await page.screenshot({path:fileURLToPath(new URL("adaptive-command-palette.png",output)),animations:"disabled"});
 await page.keyboard.press("Escape");
 await page.getByRole("dialog",{name:"Tìm công cụ và lệnh"}).waitFor({state:"hidden"});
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
