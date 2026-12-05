import {chromium} from "@playwright/test";
import assert from "node:assert/strict";
import {isDomainStudioRequest} from "./smoke-domain-chunk.mjs";
const browser=await chromium.launch({headless:true,executablePath:process.env.OVG_CHROMIUM_PATH||undefined,args:["--no-sandbox","--use-angle=swiftshader","--enable-unsafe-swiftshader"]});
const url=process.env.OVG_TEST_URL||"http://127.0.0.1:4176/rewrite/?live=1";
try{
 const page=await browser.newPage({viewport:{width:1440,height:900}});const errors=[];page.on("pageerror",e=>errors.push(e.message));
 const org="fixture-org",pid="fixture-project",layer=(i)=>({id:"layer"+i,source_id:"source"+i,name:"Khảo sát số nhà · Phần 0"+i,lifecycle:"active",layer_revision:1,capabilities:[{name:"feature_read",available:true,actor_authorized:true},{name:"edit",available:true,actor_authorized:true,technical_supported:true}],source:{feature_count:100,content_revision:i===2?revision:"a".repeat(64),schema_revision:"b".repeat(64),stored_crs:{code:4326},schema:{geometry_family:i===2?"LineString":"Point",dimensions:"XY",fields:[{field_id:"fld_name",name:"Tên hiển thị",type:"text",nullable:false}]}}});
 const features=part=>Array.from({length:100},(_,i)=>({feature_id:"f"+i,geometry_state:"present",attributes:{fld_name:"Điểm "+i,name:"Điểm "+i,ap:"Ấp "+part,ten_duong:i<50?"Đường A":"Đường B",hem:i%2===0?"12":"",so_nha:String(1000+i),hien_trang:"Nhà ở",trang_thai:"khop"},geometry:{type:part===2?"LineString":"Point",coordinates:part===2?[[106.60+(i%10)*.006,10.58+part*.03+Math.floor(i/10)*.006],[106.60+(i%10)*.006+.002,10.58+part*.03+Math.floor(i/10)*.006+.002]]:[106.60+(i%10)*.006,10.58+part*.03+Math.floor(i/10)*.006],coordinate_reference:{code:4326}}}));
 let active=false,pluginCalls=0,chunkCalls=0,manual,commits=[],revision="a".repeat(64),history=[],reverts=[];
 page.on("request",r=>{if(isDomainStudioRequest(r.url()))chunkCalls++});
 await page.route("**/api/v1/**",async route=>{
  const p=new URL(route.request().url()).pathname,method=route.request().method();let body;
  if(p.endsWith("/me"))body={id:"fixture",display_name:"Test UI",status:"active"};
  else if(p.endsWith("/auth/providers"))body=[{id:"rauthy",display_name:"Rauthy"}];
  else if(p.endsWith("/auth/csrf"))body={token:"fixture-csrf"};
  else if(p.endsWith("/me/organizations"))body=[{id:org,name:"Bình Hưng",status:"active"}];
  else if(p.endsWith("/projects"))body=[{id:pid,organization_id:org,name:"Khảo sát số nhà xã Bình Hưng",status:"active"}];
  else if(p.endsWith("/map")&&method==="GET")body={configuration_revision:1,configuration:{layers:[],basemap:"grid",default_viewpoint:null}};
  else if(p.endsWith("/map")&&method==="PUT"){const payload=route.request().postDataJSON();body={operation_id:payload.operation_id,configuration_revision:2};}
  else if(p.endsWith("/changesets")&&method==="POST"){const payload=route.request().postDataJSON();commits.push(payload);body={operation_id:payload.operation_id,source_id:p.includes("source2")?"source2":"source1",base_content_revision:payload.base_content_revision};if(p.includes("source2")){revision="c".repeat(64);history=[{id:"commit-1",source_id:"source2",actor_display_snapshot:"Test UI",summary:"Chỉnh đỉnh",operation_count:1,resulting_content_revision:revision,created_at:new Date().toISOString(),reverted_from_changeset_id:null}]}}
  else if(p.endsWith("/changesets")&&method==="GET")body={items:p.includes("source2")?history:[]};
  else if(p.includes("/changesets/")&&method==="GET"){const id=p.split("/").at(-1);const c=history.find(x=>x.id===id);if(!c)return route.fulfill({status:404,json:{}});body={...c,base_catalog_revision:1,resulting_catalog_revision:2,operations:[{id:"op-test",ordinal:1,feature_id:"f0",op_type:"update",before_geometry:null,after_geometry:null,before_properties:{fld_name:"Tên cũ"},after_properties:{fld_name:"Tên mới"}}]}}
  else if(p.endsWith("/revert")&&method==="POST"){const payload=route.request().postDataJSON(),target=p.split("/").at(-2);assert.equal(target,history[0].id);reverts.push(payload);revision=(reverts.length===1?"d":"e").repeat(64);body={...history[0],id:"revert-"+reverts.length,operation_id:payload.operation_id,summary:payload.summary,reverted_from_changeset_id:target,resulting_content_revision:revision};history=[body,...history]}
  else if(p.endsWith("/projects/"+pid))body={id:pid,organization_id:org,name:"Bình Hưng",status:"active"};
  else if(p.endsWith("/layers/manual")){manual=route.request().postDataJSON();body={operation_id:manual.operation_id,layer_id:"new-layer",source_id:"new-source"}}
  else if(p.endsWith("/access/mine"))body={restricted:false,rules:[]};
  else if(p.endsWith("/cad/documents"))body={items:[]};
  else if(p.endsWith("/layers"))body={items:[layer(1),layer(2)],next_after_id:null};
  else if(p.endsWith("/extensions/activations")&&method==="GET")body={items:active?[{id:"activation",manifest_id:"manifest",extension_key:"house_numbering",manifest_version:"2.0.0",runtime_compatible:true,status:"active"}]:[]};
  else if(p.endsWith("/extensions/activations")&&method==="POST"){active=true;body={id:"activation",extension_key:"house_numbering",manifest_version:"2.0.0",runtime_compatible:true,status:"active"}}
  else if(p.endsWith("/extensions/manifests"))body={items:[{id:"manifest",extension_key:"house_numbering",version:"2.0.0",api_compatibility:"1.x",enabled:true}]};
  else if(p.endsWith("/extensions/house_numbering/disable")){active=false;body={id:"activation",extension_key:"house_numbering",status:"disabled"}}
  else if(p.endsWith("/effective-permissions"))body={permissions:["project.read","project.edit","project.manage"]};
  else if(p.endsWith("/areas")||p.endsWith("/routes")||p.endsWith("/rules")||p.endsWith("/buildings")){pluginCalls++;body={items:[]};}
  else if(p.endsWith("/features")){const part=p.includes("layer2")?2:1;body={context:{organization_id:org,layer_id:"layer"+part,source_id:"source"+part,project_id:pid,content_revision:part===2?revision:"a".repeat(64),schema_revision:"b".repeat(64),geometry_included:true,response_crs:{code:4326}},items:features(part),next_after_feature_id:null};}
  else return route.fulfill({status:404,json:{}});
  return route.fulfill({json:body});
 });
 await page.goto(url,{waitUntil:"domcontentloaded"});
 await page.getByText(/200 đang hiển thị/).waitFor({timeout:30000}).catch(async e=>{console.log("BODY", (await page.locator("body").innerText()).slice(0,3000));console.log("URL",page.url());throw e});
 assert.equal(pluginCalls,0,"Core must not request domain endpoints");assert.equal(chunkCalls,0,"Core must not load the domain studio chunk");
 assert.equal(await page.getByRole("button",{name:"Địa bàn",exact:true}).count(),0);
 assert.equal(await page.locator(".live-left label.live-layer").count(),2);

 if(process.env.OVG_CAPTURE_DIR){const fs=await import('node:fs/promises');await fs.mkdir(process.env.OVG_CAPTURE_DIR,{recursive:true});for(const width of [360,390,768,1024,1440,1920]){await page.setViewportSize({width,height:900});await page.waitForTimeout(200);const metrics=await page.evaluate(()=>({width:innerWidth,scroll:document.documentElement.scrollWidth,canvas:!!document.querySelector('canvas'),transfer:performance.getEntriesByType('resource').filter(r=>r.name.includes('/assets/')&&r.name.endsWith('.js')).reduce((s,r)=>s+r.transferSize,0)}));console.log('SPEC077_VIEWPORT',JSON.stringify(metrics));await page.screenshot({path:process.env.OVG_CAPTURE_DIR+'/'+width+'.png'});}await page.setViewportSize({width:1440,height:900});}
 page.setDefaultTimeout(12000);
 const account=page.getByRole("button",{name:"Menu tài khoản",exact:true});
 await account.click();console.log("SPEC077_ACCOUNT_OPEN");
 await page.getByLabel("Giao diện sáng tối").selectOption("dark");
 await page.getByLabel("Mật độ giao diện").selectOption("touch");
 await page.getByLabel("Tương phản giao diện").selectOption("high");
 await page.getByLabel("Chuyển động giao diện").selectOption("reduce");
 await page.waitForFunction(()=>document.documentElement.dataset.ovgTheme==="dark"&&document.documentElement.dataset.ovgDensity==="touch"&&document.documentElement.dataset.ovgContrast==="high"&&document.documentElement.dataset.ovgMotion==="reduce");
 console.log("SPEC077_PREFERENCES_SET");
 await page.reload();await page.getByText(/200 đang hiển thị/).waitFor({timeout:20000});
 await page.waitForFunction(()=>document.documentElement.dataset.ovgDensity==="touch");
 await account.click();await page.getByLabel("Giao diện sáng tối").selectOption("light");await page.getByLabel("Mật độ giao diện").selectOption("compact");await page.getByLabel("Tương phản giao diện").selectOption("normal");await page.getByLabel("Chuyển động giao diện").selectOption("system");await account.click();
 console.log("SPEC077_PREFERENCES_RESTORED");
 await page.locator(".qgis-crs").click();
 const crs=page.getByRole("dialog",{name:"Hệ tọa độ hiển thị"});await crs.waitFor();await crs.getByLabel("Lọc hệ tọa độ").fill("binh phuoc");
 await crs.getByRole("option",{name:/Bình Phước/}).first().click();await crs.getByRole("button",{name:"OK",exact:true}).click();
 assert.equal(await page.getByLabel("Tọa độ hiển thị · chỉ đọc",{exact:true}).getAttribute("readonly"),"");
 console.log("PASS account preferences persistence and shared CRS search");
 const command=async(t)=>{const input=page.getByRole("textbox",{name:"Dòng lệnh GIS"});await input.fill(t);await input.press("Enter")};
 await command("ATTR");
 const table=page.locator("section[aria-label=\"Bảng thuộc tính\"]");await table.waitFor();
 await table.getByLabel("Layer bảng thuộc tính").selectOption("layer1");
 const tableRows=table.locator("tbody tr.live-table-row");
 await tableRows.first().waitFor();
 assert.ok(await tableRows.count()<40,"Only a bounded row window should mount");
 const firstRow=table.getByRole("checkbox",{name:"Chọn f0",exact:true});await firstRow.check();
 const gridScroll=table.locator(".qgis-table-scroll");
 await gridScroll.evaluate(el=>el.scrollTop=el.scrollHeight);
 await table.getByRole("checkbox",{name:"Chọn f99",exact:true}).waitFor();
 assert.ok(await tableRows.count()<40,"Scrolling must keep the row window bounded");
 await gridScroll.evaluate(el=>el.scrollTop=0);await firstRow.waitFor();assert.ok(await firstRow.isChecked());
 await table.getByRole("button",{name:"Đóng bảng thuộc tính",exact:true}).click();
 console.log("PASS shared TanStack row window and GIS selection across scrolling");
 if(new URL(process.env.OVG_TEST_URL||page.url()).searchParams.get("dockview")!=="0"){
  // Use the existing user-facing collapse action before exercising dock
  // placement; the unrelated floating chat rail can cover comparison controls.
  const foldChat=page.getByRole("button",{name:"Thu thanh chat",exact:true});
  if(await foldChat.isVisible()){await foldChat.click();await foldChat.waitFor({state:"hidden"})}
  const workbench=page.getByTestId("studio-dockview");
  await workbench.waitFor();
  const canvas=workbench.locator(".maplibregl-canvas").first();await canvas.waitFor();
  const original=await canvas.elementHandle();
  const layoutTrigger=page.getByRole("button",{name:"Bố cục",exact:true});
  const controls=page.getByRole("toolbar",{name:"Bố cục không gian làm việc",exact:true});
  const openLayout=async()=>{
   if(!await controls.isVisible())await layoutTrigger.click();
   await controls.waitFor();
  };
  const layoutButton=name=>controls.getByRole("button",{name,exact:true});
  const layoutAction=async(name)=>{await openLayout();await layoutButton(name).click()};
  const panel=controls.getByLabel("Khung làm việc",{exact:true});
  const selectPanel=async(id)=>{await openLayout();await panel.selectOption(id)};
  const workspaceSettings=controls.getByText("Không gian làm việc",{exact:true});
  const savedLayout=controls.locator("label").filter({has:page.getByLabel("Bố cục đã lưu",{exact:true})});
  await selectPanel("layers");await layoutAction("Gom tab");
  await selectPanel("map");await layoutAction("Mở khung");
  await selectPanel("layers");await layoutAction("Gắn phải");
  await layoutAction("Khung nổi");
  await layoutAction("Gắn trái");
  assert.ok(await original.evaluate(el=>el.isConnected&&el===document.querySelector(".maplibregl-canvas")),"Studio map canvas must not remount");
  await page.keyboard.press("Escape");
  const focusButton=page.getByRole("button",{name:"Tập trung bản đồ",exact:true});
  await focusButton.click();await page.getByRole("button",{name:"Khôi phục khung",exact:true}).click();
  assert.ok(await original.evaluate(el=>el.isConnected&&el===document.querySelector(".maplibregl-canvas")));
  await command("MAPVIEW");
  const secondary=workbench.locator('[data-slot="comparison"] .ovg-secondary-map');
  await secondary.waitFor();
  const other=await secondary.locator(".maplibregl-canvas").elementHandle();
  assert.ok(other,"Comparison panel must host its real map renderer");
  await selectPanel("comparison");
  await layoutAction("Gắn dưới");
  assert.ok(await other.evaluate(el=>el.isConnected),"Moving the comparison panel must retain its renderer");
  assert.ok(await original.evaluate(el=>el.isConnected),"Moving comparison must retain primary map");
  await layoutAction("Thêm bản đồ");
  const second=workbench.locator('[data-slot="comparison2"] .ovg-secondary-map');
  await page.keyboard.press("Escape");
  await layoutTrigger.and(page.locator('[aria-expanded="false"]')).waitFor();
  assert.equal(await controls.isVisible(),false,"Closing layout tools must not leave clickable exit-animation controls");
  await second.waitFor();await second.locator(".maplibregl-canvas").waitFor();
  await second.getByRole("checkbox",{name:"Theo góc nhìn chính"}).check();
  assert.equal(await secondary.getByRole("checkbox",{name:"Theo góc nhìn chính"}).isChecked(),false);
  await layoutAction("Thêm bản đồ");
  const third=workbench.locator('[data-slot="comparison3"] .ovg-secondary-map');
  await selectPanel("comparison3");
  await layoutAction("Mở khung");
  await third.waitFor();await third.locator(".maplibregl-canvas").waitFor();
  assert.ok(await layoutButton("Thêm bản đồ").isDisabled());
  await page.keyboard.press("Escape");
  await third.getByRole("button",{name:"Đóng Bản đồ so sánh 3",exact:true}).click();
  await selectPanel("comparison2");
  assert.ok(await layoutButton("Thêm bản đồ").isEnabled());
  await layoutAction("Mở khung");
  await page.keyboard.press("Escape");
  await second.getByRole("button",{name:"Đóng Bản đồ so sánh 2",exact:true}).click();
  assert.ok(await original.evaluate(el=>el.isConnected),"Multi-view must retain primary renderer");
  await secondary.getByRole("button",{name:"Đóng Bản đồ so sánh",exact:true}).click();
  await secondary.waitFor({state:"detached"});
  await command("TEMPORAL");
  const temporal=workbench.locator('[data-slot="temporal"] .ovg-secondary-map');
  await temporal.waitFor();await temporal.getByRole("button",{name:"Đóng Temporal Controller",exact:true}).click();
  await temporal.waitFor({state:"detached"});
  console.log("PASS actual Studio Dockview primary, comparison and temporal map movement and focus");
  await openLayout();await workspaceSettings.click();
  await controls.getByRole("textbox",{name:"Tên bố cục",exact:true}).fill("Bố cục kiểm thử");
  await layoutButton("Nhân bản").click();
  await savedLayout.getByText("Bố cục kiểm thử",{exact:true}).waitFor();
  assert.ok(await original.evaluate(el=>el.isConnected&&el===document.querySelector(".maplibregl-canvas")),"Duplicating the workspace must retain its map renderer");
  await page.reload({waitUntil:"domcontentloaded"});
  await page.getByText(/200 đang hiển thị/).waitFor({timeout:30000});
  await openLayout();await workspaceSettings.click();
  await savedLayout.getByText("Bố cục kiểm thử",{exact:true}).waitFor();
  await controls.getByRole("textbox",{name:"Tên bố cục",exact:true}).fill("Bố cục đổi tên");
  await layoutButton("Đổi tên").click();
  await savedLayout.getByText("Bố cục đổi tên",{exact:true}).waitFor();
  await workspaceSettings.click();
  console.log("PASS named workspace duplicate, reload and rename");
  await layoutAction("Tổng quan");
  await workbench.locator('[data-slot="overview"]').waitFor();
  await selectPanel("overview");
  const popupPromise=page.waitForEvent("popup",{timeout:15000});
  await layoutAction("Tách cửa sổ");
  const popup=await popupPromise;
  await popup.getByText("Chỉ đọc · không chứa dữ liệu đối tượng.",{exact:true}).waitFor();
  assert.equal(new URL(popup.url()).origin,new URL(page.url()).origin);
  await layoutAction("Gắn lại cửa sổ");
  await workbench.locator('[data-slot="overview"]').waitFor();
  await layoutAction("Tổng quan");
  await workbench.locator('[data-slot="overview"]').waitFor({state:"detached"});
  console.log("PASS same-origin read-only popout and rejoin");
  await openLayout();await workspaceSettings.click();
  const downloadPromise=page.waitForEvent("download");
  await layoutButton("Xuất JSON").click();
  const download=await downloadPromise;
  assert.equal(download.suggestedFilename(),"openvietgis-layout.json");
  await page.keyboard.press("Escape");
  console.log("PASS portable layout file export");

  const modes=page.getByRole("navigation",{name:"Phân hệ nghiệp vụ"});
  await modes.getByRole("button",{name:"CAD",exact:true}).click();
  const cad=page.getByTestId("cad-dockview");
  await cad.getByTestId("cad-dock-drawing").waitFor();
  await cad.getByTestId("cad-dock-links").waitFor();
  await modes.getByRole("button",{name:"GIS",exact:true}).click();
  await workbench.getByTestId("map-canvas").waitFor();
  console.log("PASS CAD Dockview host and return to GIS");


 }
 await command("NEWLAYER");
 const d=page.getByRole("dialog",{name:"Tạo layer rỗng"});await d.waitFor();
 await d.getByLabel("Tên layer").fill("Test focus");
 await page.keyboard.press("Tab");
 assert.ok(await d.evaluate(el=>el.contains(document.activeElement)));
 await page.keyboard.press("Escape");await d.waitFor({state:"detached"});
 await command("NEWLAYER");await d.waitFor();
 await d.getByLabel("Tên layer").fill("Tuyến kiểm thử");await d.getByLabel("Hình học").selectOption("LineString");
 await d.getByRole("button",{name:"＋ Thêm trường"}).click();
 await d.getByLabel("Mã trường").fill("fld_name");await d.getByLabel("Tên trường").fill("Tên");
 await d.getByRole("button",{name:"Tạo layer",exact:true}).click();await d.waitFor({state:"detached"});
 assert.equal(manual.geometry_family,"LineString");assert.deepEqual(errors,[]);
 console.log("PASS modal keyboard focus, Escape, reopen, create layer submit");
 if(await page.getByTestId("studio-dockview").count()){
  const classicUrl=new URL(page.url());
  classicUrl.searchParams.set("dockview","0");
  await page.goto(classicUrl.href,{waitUntil:"domcontentloaded"});
  await page.getByRole("button",{name:"Mở Workbench",exact:true}).waitFor();
  await page.getByText(/200 đang hiển thị/).waitFor({timeout:30000});
  assert.equal(await page.getByTestId("studio-dockview").count(),0);
  console.log("PASS rollback to classic layout");
 }
}finally{await browser.close()}
