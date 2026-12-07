import {chromium} from "@playwright/test";
import assert from "node:assert/strict";
const browser=await chromium.launch({headless:true,executablePath:process.env.OVG_CHROMIUM_PATH||undefined,args:["--no-sandbox","--use-angle=swiftshader","--enable-unsafe-swiftshader"]});
try{
 const context=await browser.newContext({viewport:{width:1280,height:850}});
 const page=await context.newPage(),errors=[];
 // Spatial-mode coverage must not depend on the unrelated chat pane covering map controls.
 await context.addInitScript(()=>{localStorage.setItem("ovg:chat-open","0");localStorage.setItem("ovg:chat-rail-min","1")});
 page.setDefaultTimeout(30000);page.on("pageerror",e=>{errors.push(e.message);console.error("PAGE ERROR",e.message)});
 const org="fixture-org",pid="fixture-project",id="drawing-id",feature={feature_id:"building",geometry_state:"present",attributes:{height_m:25},geometry:{type:"Polygon",coordinates:[[[106.66,10.76],[106.662,10.76],[106.662,10.762],[106.66,10.762],[106.66,10.76]]],coordinate_reference:{code:4326}}};
 const layer={id:"layer1",source_id:"source1",name:"Buildings",lifecycle:"active",capabilities:[{name:"feature_read",available:true,actor_authorized:true}],source:{feature_count:1,content_revision:"a".repeat(64),schema_revision:"b".repeat(64),stored_crs:{code:4326},schema:{geometry_family:"Polygon",fields:[]}}};
 const saved=[];let restricted=false,pluginActive=false,pluginCompatible=true,holdSave=false,releaseSave;
 const ver=()=>({id,filename:"building.dxf",format:"dxf",version:saved.length+1,byte_size:40,sha256:"a".repeat(64),created_at:"2026-01-01T00:00:00Z"});
 await context.route("**/*",route=>new URL(route.request().url()).hostname==="127.0.0.1"?route.continue():route.abort());
 await context.route("**/api/v1/**",async route=>{
  const p=new URL(route.request().url()).pathname,m=route.request().method();let body;
  if(p.endsWith("/me"))body={id:"fixture",display_name:"Spatial Test",status:"active"};
  else if(p.endsWith("/auth/providers"))body=[];
  else if(p.endsWith("/auth/csrf"))body={token:"fixture-csrf"};
  else if(p.endsWith("/me/organizations"))body=[{id:org,name:"Fixture",status:"active"}];
  else if(p.endsWith("/projects"))body=[{id:pid,organization_id:org,name:"Spatial project",status:"active"}];
  else if(p.endsWith("/access/mine"))body={restricted};
  else if(p.endsWith("/map"))body={configuration_revision:1,configuration:{layers:[],basemap:"grid",default_viewpoint:null}};
  else if(p.endsWith("/extensions/activations"))body={items:pluginActive?[{id:"activation",manifest_id:"manifest",extension_key:"house_numbering",manifest_version:pluginCompatible?"2.0.0":"1.0.0",runtime_compatible:pluginCompatible,status:"active"}]:[]};
  else if(p.endsWith("/effective-permissions"))body={permissions:["project.read","project.edit","project.manage"]};
  else if(p.endsWith("/layers"))body={items:[layer],next_after_id:null};
  else if(p.endsWith("/features"))body={context:{organization_id:org,source_id:"source1",layer_id:layer.id,project_id:pid,content_revision:layer.source.content_revision,schema_revision:layer.source.schema_revision,geometry_included:true,response_crs:{code:4326}},items:[feature],next_after_feature_id:null};
  else if(p.endsWith("/cad/documents")||p.endsWith("/cad/documents/"+id+"/versions")){
    if(m==="POST"){if(holdSave)await new Promise(resolve=>{releaseSave=resolve});const x=ver();saved.unshift(x);body=x}
    else body={items:p.endsWith("/versions")?saved:saved.slice(0,1)};
  }
  else if(p.includes("/cad/documents/")&&p.endsWith("/download"))return route.fulfill({body:"0\nSECTION\n",headers:{"content-type":"application/octet-stream"}});
  else body={items:[],next_after_id:null};
  return route.fulfill({json:body});
 });
 await page.goto(process.env.OVG_TEST_URL||"http://127.0.0.1:4187/rewrite/?live=1",{waitUntil:"domcontentloaded"});
 const workspaceModes=tab=>tab.getByRole("navigation",{name:"Phân hệ nghiệp vụ"}).or(tab.getByRole("group",{name:"Không gian làm việc"})).first();
 const modes=workspaceModes(page);
 await modes.waitFor({timeout:30000});
 await page.locator("#ovg-3d-height option").filter({hasText:"Buildings · height_m"}).waitFor({state:"attached",timeout:20000}).catch(async e=>{console.error("PAGE:",(await page.locator("body").innerText()).slice(0,3000),"ERRORS:",errors);throw e});
 // The compact dock retains all commands in the searchable ribbon.
 const compact=page.locator(".qgis-toolstrip");
 const advanced=compact.locator('[data-tool-detail="advanced"]').first();
 assert.equal(await advanced.isVisible(),false);
 await page.getByRole("button",{name:"Tất cả công cụ",exact:true}).click();
 assert.equal(await advanced.isVisible(),true);
 await page.getByRole("button",{name:"Thu gọn",exact:true}).click();
 assert.equal(await advanced.isVisible(),false);
 const find=page.getByRole("button",{name:/^Tìm công cụ/});
 await find.click();
 const palette=page.getByRole("dialog",{name:"Tìm công cụ và lệnh"});
 const search=palette.getByRole("combobox",{name:"Tìm lệnh Workbench"});
 await search.and(page.locator(":focus")).waitFor();
 await search.fill("BUFFER");
 await palette.getByRole("option").locator("code").filter({hasText:/^BUFFER$/}).waitFor();
 await search.press("Escape");
 await palette.waitFor({state:"hidden"});
 await find.and(page.locator(":focus")).waitFor();
 console.log("PASS compact/full toolbar, all-tool search and Escape focus restoration");
 await page.setViewportSize({width:390,height:844});
 await find.click();
 await search.waitFor();
 // Arco's 400ms zoom-in eases past scale 1 (cubic-bezier(.3,1.3,.3,1)) around the click point: measure the settled palette.
 // A cancelled animation rejects finished with AbortError: that also means it no longer runs.
 await palette.evaluate(el=>Promise.all(el.getAnimations().map(a=>a.finished.catch(()=>{}))));
 // The palette is measured once layout has settled after the resize; the bound itself is unchanged.
 for(let i=0;i<50;i++){const b=await palette.boundingBox();if(b&&b.x>=0&&b.x+b.width<=391&&await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth+1))break;await page.waitForTimeout(100)}
 const menuBox=await palette.boundingBox();
 assert.ok(menuBox.x>=0&&menuBox.x+menuBox.width<=391);
 assert.ok(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth+1));
 await search.press("Escape");
 await palette.waitFor({state:"hidden"});
 await page.setViewportSize({width:1280,height:850});
 console.log("PASS mobile ribbon search within viewport");
 // A project with no configured 3D source must still open the workspace.
 await page.getByRole("group",{name:"Chế độ bản đồ"}).getByRole("button",{name:"Địa cầu",exact:true}).click({noWaitAfter:true});
 await page.locator('[data-ovg-alternate-active="3d"] canvas').waitFor();
 // Hidden GIS command listeners must not consume keyboard events in alternate modes.
 const keyHandled=await page.evaluate(()=>!document.body.dispatchEvent(new KeyboardEvent("keydown",{key:"L",bubbles:true,cancelable:true})));
 assert.equal(keyHandled,false);
 assert.equal(await page.locator('.core-command input').inputValue(),"");
 console.log("PASS alternate mode does not intercept GIS shortcuts");
 assert.equal(await page.getByRole("group",{name:"Chế độ bản đồ"}).getByRole("button",{name:"Địa cầu",exact:true}).getAttribute("aria-pressed"),"true");
 await page.getByRole("group",{name:"Chế độ bản đồ"}).getByRole("button",{name:"2D",exact:true}).click();await page.locator(".ovg-map-3d-options").evaluate(e=>e.open=true);
 await page.getByLabel("Chiều cao 3D (m)").waitFor();
 console.log("PASS empty 3D workspace and configuration entry");
 await page.locator(".ovg-map-3d-options").evaluate(e=>e.open=true);await page.getByLabel("Chiều cao 3D (m)").selectOption(JSON.stringify(["layer1","height_m"]));
 await page.getByRole("group",{name:"Chế độ bản đồ"}).getByRole("button",{name:"Địa cầu",exact:true}).click({noWaitAfter:true});
 await page.locator('[data-ovg-alternate-active="3d"] .ovg-cesium-3d canvas').waitFor({timeout:30000});
 await page.getByText(/mốc phẳng 0 m/).waitFor();
 assert.equal(await page.getByRole("group",{name:"Chế độ bản đồ"}).getByRole("button",{name:"Địa cầu",exact:true}).getAttribute("aria-pressed"),"true");
 console.log("PASS live 3D adapter");
 await modes.getByRole("button",{name:"CAD",exact:true}).click({noWaitAfter:true});
 await page.getByRole("heading",{name:"Kho bản vẽ CAD của dự án"}).waitFor();
 await page.getByLabel("Thêm bản vẽ").setInputFiles({name:"building.dxf",mimeType:"application/octet-stream",buffer:Buffer.from("0\nSECTION\n2\nENTITIES\n0\nENDSEC\n0\nEOF\n")});
 await page.getByText("Đã lưu phiên bản 1.").waitFor();
 holdSave=true;await page.getByLabel("Lưu phiên bản mới").setInputFiles({name:"building.dxf",mimeType:"application/octet-stream",buffer:Buffer.from("0\nSECTION\n2\nENTITIES\n0\nENDSEC\n0\nEOF\n\n")});
 for(let i=0;i<100&&!releaseSave;i++)await new Promise(resolve=>setTimeout(resolve,20));
 assert.ok(releaseSave,"CAD save should be in flight");
 try{
  const gis=modes.getByRole("button",{name:"GIS",exact:true});
  if(await gis.isDisabled()){
   assert.equal(await gis.getAttribute("aria-disabled"),"true");
   await gis.locator("..").hover();
   // Hover shows the reason tooltip; the same reason is the entry's accessible description for keyboard users.
   const lockReason="Hoàn tất thao tác đang thực hiện trước khi chuyển phân hệ.";
   await page.getByText(lockReason,{exact:true}).filter({visible:true}).waitFor();
   assert.equal(await gis.evaluate(b=>document.getElementById(b.getAttribute("aria-describedby")??"")?.textContent),lockReason);
  }else{
   await gis.click();
   await page.getByText("Hãy lưu hoặc hủy chỉnh sửa trước khi chuyển chế độ.").waitFor();
  }
  assert.equal(await modes.getByRole("button",{name:"CAD",exact:true}).getAttribute("aria-pressed"),"true");
 }finally{holdSave=false;releaseSave()}
 await page.getByText("Đã lưu phiên bản 2.").waitFor();
 console.log("PASS in-flight CAD save blocks mode switch");
 console.log("PASS live CAD version UI");
 assert.equal(await page.getByRole("button",{name:"Tải xuống",exact:true}).count(),2);
 await modes.getByRole("button",{name:"GIS",exact:true}).click({noWaitAfter:true});
 await page.locator(".qgis-map-region .maplibregl-canvas").waitFor();
 const peer=await context.newPage();peer.setDefaultTimeout(30000);
 await peer.goto(process.env.OVG_TEST_URL||"http://127.0.0.1:4187/rewrite/?live=1",{waitUntil:"domcontentloaded"});
 await workspaceModes(peer).waitFor();
 await peer.locator(".qgis-map-region .maplibregl-canvas").waitFor();
 await modes.getByRole("button",{name:"CAD",exact:true}).click({noWaitAfter:true});
 await page.getByRole("heading",{name:"Kho bản vẽ CAD của dự án"}).waitFor();
 restricted=true;await page.evaluate(()=>window.dispatchEvent(new Event("focus")));
 await page.locator('[data-ovg-alternate-active]').waitFor({state:"detached"});
 const accessReason="Tài khoản bị giới hạn phạm vi GIS hoặc chưa xác minh được quyền.";
 // The visible notice; each unavailable rail entry also carries this reason as its accessible description.
 await page.getByText(accessReason,{exact:true}).filter({visible:true}).waitFor();
 assert.equal(await modes.getByRole("button",{name:/^CAD/}).getAttribute("aria-disabled"),"true");
 assert.equal(await modes.getByRole("button",{name:/^CAD/}).evaluate(b=>document.getElementById(b.getAttribute("aria-describedby")??"")?.textContent),accessReason);
 await peer.getByText(accessReason,{exact:true}).filter({visible:true}).waitFor();
 assert.equal(await workspaceModes(peer).getByRole("button",{name:/^CAD/}).getAttribute("aria-disabled"),"true");
 console.log("PASS project access revocation invalidates another open tab");
 restricted=false;await page.evaluate(()=>window.dispatchEvent(new Event("focus")));await peer.evaluate(()=>window.dispatchEvent(new Event("focus")));
 await modes.getByRole("button",{name:"CAD",exact:true}).waitFor();
 await modes.getByRole("button",{name:"CAD",exact:true}).click();
 await page.getByRole("heading",{name:"Kho bản vẽ CAD của dự án"}).waitFor();
 await workspaceModes(peer).getByRole("button",{name:"CAD",exact:true}).waitFor();
 await peer.close();
 console.log("PASS permission revocation, explicit restriction and restored access");
 pluginActive=true;await page.goto(process.env.OVG_TEST_URL||"http://127.0.0.1:4187/rewrite/?live=1",{waitUntil:"domcontentloaded"});
 // A reload restores the last authorized CAD mode, even with a business module.
 await page.getByRole("heading",{name:"Kho bản vẽ CAD của dự án"}).waitFor();
 assert.equal(await page.locator(".maplibregl-canvas").count(),0);
 await modes.getByRole("button",{name:"GIS",exact:true}).click();
 // Open the module workspace through its plugin command before checking its tabs.
 await page.getByTestId("gis-ribbon").getByRole("button",{name:"Plugin",exact:true}).click();
 await page.getByRole("button",{name:/Quản lý.*đánh số nhà/}).click();
 await page.getByRole("menuitemcheckbox",{name:"Mở không gian",exact:true}).click();
 await page.locator(".ovg-plugin-workspace").waitFor({state:"visible"});
 await page.getByRole("button",{name:"Địa bàn",exact:true}).waitFor();
 await modes.getByRole("button",{name:"CAD",exact:true}).click();
 await page.getByRole("heading",{name:"Kho bản vẽ CAD của dự án"}).waitFor();
 await modes.getByRole("button",{name:"GIS",exact:true}).click();
 await page.getByRole("group",{name:"Chế độ bản đồ"}).getByRole("button",{name:"Địa cầu",exact:true}).click();
 await page.locator('[data-ovg-alternate-active="3d"] canvas').waitFor();
 await page.getByRole("group",{name:"Chế độ bản đồ"}).getByRole("button",{name:"2D",exact:true}).click();
 await page.getByRole("button",{name:"Địa bàn",exact:true}).waitFor();
 console.log("PASS enabled business module can enter CAD and 3D without switching to Core");
 pluginCompatible=false;await page.evaluate(()=>window.dispatchEvent(new Event("focus")));
 await page.getByRole("button",{name:"Địa bàn",exact:true}).waitFor({state:"detached"});
 await page.getByRole("button",{name:/Chợ ứng dụng/}).click();
 const market=page.getByRole("dialog",{name:"Chợ ứng dụng"});
 const details=market.locator(".ovg-plugin-details");
 await details.getByRole("heading",{name:/đánh số nhà/i}).waitFor();
 await details.getByText("Không tương thích",{exact:true}).waitFor();
 await details.getByText("Phiên bản trên dự án: v1.0.0. Bản đi kèm Workbench: v2.0.0.",{exact:true}).waitFor();
 assert.equal(await details.getByRole("button",{name:"Mở",exact:true}).count(),0);
 await page.getByRole("dialog",{name:"Chợ ứng dụng"}).getByRole("button",{name:"Đóng",exact:true}).click();
 await modes.getByRole("button",{name:"GIS",exact:true}).waitFor();
 console.log("PASS incompatible activation falls back to Core with explicit reason");
 assert.equal(errors.length,0,errors.join("\n"));
 console.log("PASS integrated GIS → 3D → CAD, upload/revision, return to GIS, authorization revocation");
}finally{await browser.close()}
