import {measureAttributeEditor} from "./scripts/attribute-editor-metrics.mjs";
import {readFile} from "node:fs/promises";
import {createHash} from "node:crypto";
import {preview} from "vite";
import {fileURLToPath} from "node:url";
import {dirname} from "node:path";
import {chromium,expect} from "@playwright/test";
import assert from "node:assert/strict";
const server=process.env.OVG_TEST_URL?null:await preview({root:dirname(fileURLToPath(import.meta.url)),build:{outDir:process.env.OVG_TEST_DIST??"dist"},preview:{host:"127.0.0.1",port:0,strictPort:true}});
const address=server?.httpServer.address();
const testUrl=process.env.OVG_TEST_URL??"http://127.0.0.1:"+address.port+"/app";
if(new URL(testUrl).hostname!=="127.0.0.1")throw Error("Synthetic fixture must stay on loopback");
const browser=await chromium.launch({headless:true,executablePath:process.env.CHROMIUM_PATH||undefined,args:["--no-sandbox","--use-angle=swiftshader","--enable-unsafe-swiftshader"]});
try{
 const page=await browser.newPage({viewport:{width:1280,height:850}}),errors=[];
 // Spatial-mode coverage must not depend on the unrelated chat pane covering map controls.
 await page.addInitScript(()=>{localStorage.setItem("ovg:chat-open","0");localStorage.setItem("ovg:chat-rail-min","1")});
 if(process.env.OVG_SHELL_ONLY==="1")await page.addInitScript(()=>{const key="ovg-workspace:v1:fixture:fixture-org:fixture-project:camera";if(!localStorage.getItem(key))localStorage.setItem(key,JSON.stringify({center:[106.66,10.76],zoom:14,bearing:20,pitch:30}))});
 page.setDefaultTimeout(12000);page.on("pageerror",e=>{errors.push(e.message);console.error("PAGE ERROR",e.message)});
 const paired=process.env.OVG_STUDIO_POINT_FIXTURE?JSON.parse(await readFile(process.env.OVG_STUDIO_POINT_FIXTURE,"utf8")):null;
 const org="fixture-org",pid="fixture-project",id="drawing-id",feature={feature_id:"building",geometry_state:"present",attributes:{height_m:25},geometry:{type:"Polygon",coordinates:[[[106.66,10.76],[106.662,10.76],[106.662,10.762],[106.66,10.762],[106.66,10.76]]],coordinate_reference:{code:4326}}};
 const layer={id:"layer1",source_id:"source1",name:"Buildings",lifecycle:"active",capabilities:[{name:"export",available:true,actor_authorized:true},{name:"feature_read",available:true,technical_supported:true,actor_authorized:true},{name:"query",available:true,technical_supported:true,actor_authorized:true},{name:"edit",available:true,technical_supported:true,actor_authorized:true}],source:{lifecycle:"active",validation_state:"ready",feature_count:1,content_revision:"a".repeat(64),schema_revision:"b".repeat(64),stored_crs:{code:4326},schema:{geometry_family:"Polygon",fields:[{field_id:"height_m",name:"Height",type:"integer",nullable:true}]}}};
 if(paired){
  assert.equal(paired.type,"Feature");
  assert.equal(paired.geometry.type,"Point");
  Object.assign(feature,{feature_id:paired.id,attributes:paired.properties,geometry:{...paired.geometry,coordinate_reference:{code:4326}}});
  layer.name="Mốc nghiệm thu";
  layer.source.schema={geometry_family:"Point",fields:[{field_id:"name",name:"name",type:"text"},{field_id:"rank",name:"rank",type:"integer"},{field_id:"verified",name:"verified",type:"boolean",nullable:true}]};
 }
 const secondLayer={...layer,id:"layer2",source_id:"source2",name:"Second layer",organization_id:org,project_id:pid,layer_revision:1,source:{...layer.source,feature_count:1001}};
 const sessionScopeOnly=process.env.OVG_PANEL_SESSION_ONLY==="1";
 let scopeActor="fixture",denyPanelSession=sessionScopeOnly,scopeReads=0;
 if(sessionScopeOnly){
   Object.assign(layer,{organization_id:org,project_id:pid});
   Object.assign(layer.source,{id:layer.source_id,organization_id:org,project_id:pid});
 }
 const catalogOnly=process.env.OVG_LAYER_CATALOG_ONLY==="1";
 const catalogLayers=catalogOnly?[{...layer,organization_id:org,project_id:pid},secondLayer,...Array.from({length:178},(_,i)=>({
   ...secondLayer,id:"catalog-"+i,source_id:"source-"+i,name:"Survey layer "+i,capabilities:[],
 }))]:[];
 let locatorUnavailable=false,otherOrgDenied=false;
 const raster={id:"12345678-1234-1234-1234-123456789abc",name:"QA DEM",method:"band",width:3,height:3,bands:1,output_bands:1,epsg:3857,bounds:[106.66,10.76,106.662,10.762],maxzoom:12,tile_count:1,byte_size:123,legend:[0,20],stats:{valid:8,nodata:1,min:0,max:20,mean:10,std:8}};
 let rasterPosts=0;const binaryRequests=[];const binaryBytes=Buffer.from("synthetic artifact, not GIS file");const binaryHash=createHash("sha256").update(binaryBytes).digest("hex");let binaryOp="";
 const saved=[],edits=[],processingRequests=[];let domainCalls=0;let restricted=false,pluginActive=process.env.OVG_PLUGIN071_ONLY==="1",pluginCompatible=true,holdSave=false,releaseSave;
 const ver=()=>({id,filename:"building.dxf",format:"dxf",version:saved.length+1,byte_size:40,sha256:"a".repeat(64),created_at:"2026-01-01T00:00:00Z"});
 const lifecycle=[];
 let marketUnavailable=true;
 const partnerRelease={publisher_id:"survey",publisher_name:"Đội Đo Đạc",signature:"test-signature",
  manifest:{extension_key:"partner_survey",display_name:"Bản đồ đường tỉnh",version:"1.3.0",description:"Đo tuyến",api_compatibility:"1.x",
   permissions:[],commands:[],entity_schemas:{},capabilities:["host_context"],ui_contributions:[]}};
 const activeManifest={id:"manifest",extension_key:"house_numbering",version:"2.0.0",api_compatibility:"1.x",enabled:true};
 const activation=()=>({id:"activation",manifest_id:activeManifest.id,extension_key:activeManifest.extension_key,manifest_version:pluginCompatible?"2.0.0":"1.0.0",runtime_compatible:pluginCompatible,status:pluginActive?"active":"disabled"});
 await page.route("**/*",route=>new URL(route.request().url()).hostname==="127.0.0.1"?route.continue():route.abort());
 await page.route("**/api/v1/**",async route=>{
  const p=new URL(route.request().url()).pathname,m=route.request().method();let body;
  if(p.endsWith("/me")){
    if(sessionScopeOnly&&scopeReads++>0&&denyPanelSession)return route.fulfill({status:403,json:{detail:"session denied"}});
    body={id:scopeActor,display_name:scopeActor==="fixture"?"Spatial Test":"Spatial Test B",status:"active"};
  }
  else if(p.endsWith("/auth/providers"))body=[];
  else if(p.endsWith("/auth/csrf"))body={token:"fixture-csrf"};
  else if(p.endsWith("/me/organizations"))body=[{id:org,name:"Fixture",status:"active"},...(process.env.OVG_RIBBON_ONLY==="1"?[{id:"other-org",name:"Second organization",status:"active"}]:[])];
  else if(otherOrgDenied&&p.endsWith("/organizations/other-org/projects"))return route.fulfill({status:403,json:{detail:"Access denied"}});
  else if(p.endsWith("/organizations/other-org/projects"))body=[{id:"other-project",organization_id:"other-org",name:"Bản đồ Đường tỉnh",status:"active"}];
  else if(p.endsWith("/projects"))body=[{id:pid,organization_id:org,name:"Spatial project",status:"active"}];
  else if(p.endsWith("/access/mine"))body={restricted};
  else if(p.endsWith("/map"))body={configuration_revision:1,configuration:{layers:[],basemap:"grid",default_viewpoint:process.env.OVG_SHELL_ONLY==="1"?{longitude:105,latitude:20,zoom:7,bearing:0,pitch:0,crs:4326}:null}};
  else if(p.endsWith("/marketplace/catalog")&&process.env.OVG_PLUGIN071_ONLY==="1"){
    if(marketUnavailable)return route.fulfill({status:503,json:{detail:"unavailable"}});
    body={items:[partnerRelease]};
  }
  else if(p==="/api/v1/organizations/"+org+"/extensions/manifests"&&m==="GET")body={items:[activeManifest]};
  else if(p==="/api/v1/organizations/"+org+"/projects/"+pid+"/extensions/house_numbering/disable"&&m==="POST"){
    assert.equal(route.request().headers()["x-openvietgis-csrf"],"fixture-csrf");
    pluginActive=false;lifecycle.push("disable");body=activation();
  }
  else if(p.endsWith("/extensions/activations")){
    if(m==="POST"){
      assert.equal(p,"/api/v1/organizations/"+org+"/projects/"+pid+"/extensions/activations");
      assert.equal(route.request().headers()["x-openvietgis-csrf"],"fixture-csrf");
      assert.equal(route.request().postDataJSON().manifest_id,activeManifest.id);
      pluginActive=true;lifecycle.push("activate");body=activation();
    }else body={items:pluginActive?[activation()]:[]};
  }
  else if(p.includes("/modules/house-numbering/")){domainCalls++;body={items:[],next_after_id:null}}
  else if(p.endsWith("/effective-permissions"))body={permissions:["project.read","project.edit","project.manage"]};
  else if(p.endsWith("/raster/layers")){if(m==="POST"){rasterPosts++;return route.fulfill({status:503,json:{}})}body={items:[raster]};}
  else if(p.includes("/raster/layers/")&&p.endsWith(".png"))return route.fulfill({contentType:"image/png",body:Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==","base64")});
  else if(p.endsWith("/navigation/locator")){
    const params=new URL(route.request().url()).searchParams;
    assert.equal(p,`/api/v1/organizations/${org}/projects/${pid}/navigation/locator`);
    assert.equal(params.get("q"),"Second layer");assert.equal(params.get("kind"),"layer");
    if(locatorUnavailable)return route.fulfill({status:503,json:{}});
    body={account_id:"fixture",organization_id:org,project_id:pid,truncated:false,items:[{
      kind:"layer",layer_id:secondLayer.id,layer_name:secondLayer.name,layer_revision:secondLayer.layer_revision,
      source_id:secondLayer.source_id,content_revision:secondLayer.source.content_revision,
      schema_revision:secondLayer.source.schema_revision,label:secondLayer.name,
    }]};
  }
  else if(p.endsWith("/layers/layer2"))body=secondLayer;
  else if(p.endsWith("/layers")&&catalogOnly){
    const after=new URL(route.request().url()).searchParams.get("after_id");
    const start=after===null?0:catalogLayers.findIndex(item=>item.id===after)+1;
    assert.ok(after===null||start>0);
    const items=catalogLayers.slice(start,start+100);
    body={organization_id:org,project_id:pid,items,next_after_id:start+items.length<catalogLayers.length?items.at(-1).id:null};
  }
  else if(p.endsWith("/layers"))body={items:paired?[layer]:[layer,secondLayer],next_after_id:null};
  else if(p.endsWith("/pro/topology")&&m==="POST"){const q=route.request().postDataJSON();assert.equal(q.primary.layer_id,"layer1");body={source_id:"source1",content_revision:layer.source.content_revision,schema_revision:layer.source.schema_revision,requested_count:1,scanned_count:0,skipped_count:1,truncated:false,complete:false,secondary_pin:null,items:[]}}
  else if(p.endsWith("/exports/preview")&&m==="POST"){const q=route.request().postDataJSON();body={...q,source_id:"source1",source_crs:4326,feature_count:1,geometry_family:"Polygon",confirmable:true,preview_fingerprint:"f".repeat(64),field_mappings:[],disclosures:[{code:"DBF_TEST",message:"Chuyển đổi QA cần xác nhận",requires_approval:true,affected_fields:["height_m"]}]}}
  else if(p.endsWith("/exports/confirm")&&m==="POST"){const q=route.request().postDataJSON();binaryRequests.push(q);binaryOp=q.operation_id;assert.deepEqual(q.approved_disclosures,["DBF_TEST"]);if(binaryRequests.length===1)return route.fulfill({status:503,json:{}});body={id:"export-job",operation_id:binaryOp,kind:"export",status:"succeeded",organization_id:org,project_id:pid,target_source_id:"source1",target_layer_id:"layer1",artifact_id:"artifact-test"}}
  else if(p.endsWith("/artifacts/artifact-test"))body={id:"artifact-test",job_id:"export-job",organization_id:org,project_id:pid,source_id:"source1",layer_id:"layer1",source_content_revision:layer.source.content_revision,source_schema_revision:layer.source.schema_revision,output_format:"shapefile_zip",output_crs:4326,state:"ready",sha256:binaryHash,byte_size:binaryBytes.length,content_type:"application/zip",comparison_report:{exported_feature_count:1}};
  else if(p.endsWith("/artifacts/artifact-test/download"))return route.fulfill({contentType:"application/zip",headers:{"x-content-sha256":binaryHash},body:binaryBytes});
  else if(p.endsWith("/processing/algorithms"))body={items:[{id:"buffer",name:"Buffer",description:"Buffer",required_inputs:["input_layer_id"],parameters_schema:{}},{id:"clip",name:"Clip",description:"Clip",required_inputs:["input_layer_id","overlay_layer_id"],parameters_schema:{}}]};
  else if(p.endsWith("/processing/jobs")&&m==="GET")body={items:[]};
  else if(p.endsWith("/processing/jobs")&&m==="POST"){const payload=route.request().postDataJSON();processingRequests.push(payload);if(processingRequests.length===1||processingRequests.length===4)return route.fulfill({status:503,json:{}});body={id:processingRequests.length<=2?"job-test":"job-batch-"+processingRequests.length,operation_id:payload.operation_id,algorithm_id:payload.algorithm_id,output_name:payload.output_name,status:"queued",feature_count:null,output_crs:4326,input_refs:Object.fromEntries([["input",payload.expected_input],["overlay",payload.expected_overlay]].flatMap(([prefix,pin])=>pin?Object.entries(pin).map(([key,value])=>[prefix+"_"+key,value]):[]))};}
  else if(p.endsWith("/changesets")&&m==="POST"){const payload=route.request().postDataJSON();edits.push(payload);if(paired){if(edits.length===1){feature.attributes=structuredClone(payload.operations[0].properties);layer.source.content_revision="c".repeat(64);return route.abort("connectionreset")}}else if(edits.length===1||edits.length===3)return route.fulfill({status:503,json:{}});body={id:"receipt-"+edits.length,operation_id:payload.operation_id,source_id:p.includes("/sources/source2/")?"source2":"source1",base_content_revision:payload.base_content_revision,resulting_content_revision:"c".repeat(64),status:"committed",operation_count:1};}
  else if(p.endsWith("/query")&&m==="POST"){const q=route.request().postDataJSON();assert.equal(q.attribute_only,true);body={attribute_only:true,layer_id:"layer1",source_id:"source1",content_revision:layer.source.content_revision,schema_revision:layer.source.schema_revision,stored_crs:4326,limit:q.limit,offset:q.offset,query_fingerprint:"d".repeat(64),total_count:2,has_more:false,selection_feature_ids:["building","missing"],items:[{feature_id:"building",geometry_state:"present",geometry:null,attributes:{height_m:25}},{feature_id:"missing",geometry_state:"absent",geometry:null,attributes:{height_m:null}}]};}
  else if(p.includes("/integration-hub/adapters/qgis/layers/")&&p.endsWith("/export")){const raw=JSON.stringify({type:"FeatureCollection",features:[{type:"Feature",id:"building",geometry:feature.geometry,properties:feature.attributes}]});return route.fulfill({status:200,contentType:"application/geo+json",headers:{"x-content-sha256":createHash("sha256").update(raw).digest("hex"),"x-openvietgis-crs":"EPSG:4326","x-openvietgis-content-revision":layer.source.content_revision,"x-openvietgis-schema-revision":layer.source.schema_revision,"x-openvietgis-feature-count":"1"},body:raw})}
  else if(p.endsWith("/features")){const second=p.includes("layer2");body={context:{organization_id:org,project_id:pid,layer_id:second?"layer2":"layer1",source_id:second?"source2":"source1",content_revision:layer.source.content_revision,schema_revision:layer.source.schema_revision,response_crs:{code:4326},geometry_included:true},items:[feature],next_after_feature_id:null};}
  else if(p.includes("/pro/tiles/"))return route.fulfill({status:200,contentType:"application/vnd.mapbox-vector-tile",body:Buffer.alloc(0)});
  else if(p.endsWith("/cad/documents")||p.endsWith("/cad/documents/"+id+"/versions")){
    if(m==="POST"){if(holdSave)await new Promise(resolve=>{releaseSave=resolve});const x=ver();saved.unshift(x);body=x}
    else body={items:p.endsWith("/versions")?saved:saved.slice(0,1)};
  }
  else if(p.includes("/cad/documents/")&&p.endsWith("/download"))return route.fulfill({body:"0\nSECTION\n",headers:{"content-type":"application/octet-stream"}});
  else body={items:[],next_after_id:null};
  return route.fulfill({json:body});
 });
 const navigationGuardOnly=process.env.OVG_NAVIGATION_GUARD_ONLY==="1";
 if(navigationGuardOnly){
   await page.goto(new URL("/app/projects",testUrl).href);
   await page.getByRole("link",{name:"Mở dự án"}).click();
 }else await page.goto(testUrl,{waitUntil:"domcontentloaded"});

 const first=page.locator('[data-layer-id="layer1"] .qgis-layer-name'), second=page.locator('[data-layer-id="layer2"] .qgis-layer-name');
 if(!sessionScopeOnly)await first.waitFor({timeout:45000}).catch(async error=>{console.error("Workbench fixture",page.url(),(await page.locator("body").innerText()).slice(0,1200));throw error;});
 if(!paired&&!sessionScopeOnly){
  await second.waitFor();
  const layerFilter=page.getByRole("textbox",{name:"Lọc lớp theo tên"});
  await layerFilter.fill("BUILDINGS");
  await expect(first).toBeVisible();
  await expect(second).toHaveCount(0);
  await page.getByRole("button",{name:"Xóa lọc lớp",exact:true}).click();
  await expect(layerFilter).toBeFocused();
  await expect(second).toBeVisible();
 }
 if(!sessionScopeOnly){
  // Redo once reused the Reload glyph; identical icons make different commands indistinguishable.
  const sharedGlyphs=await page.evaluate(()=>{const by=new Map();for(const b of document.querySelectorAll(".qgis-toolrow .qgis-icon-button")){const svg=b.querySelector("svg")?.innerHTML??"";by.set(svg,[...(by.get(svg)??[]),b.getAttribute("aria-label")])}return [...by.values()].filter(v=>v.length>1)});
  assert.deepEqual(sharedGlyphs,[],"each toolbar command needs its own glyph");
  console.log("PASS toolbar commands have distinct glyphs");
 }
 async function focusCommandLine(){
  const canvas=page.locator(".qgis-map-region canvas.maplibregl-canvas").first();
  await canvas.focus();
  await page.keyboard.press("/");
  await expect(page.getByRole("textbox",{name:"Dòng lệnh GIS"})).toBeFocused();
 }
 async function checkPaletteShortcut(){
  await page.locator(".qgis-map-region canvas.maplibregl-canvas").first().focus();
  await page.keyboard.press("Control+k");
  const dialog=page.getByRole("dialog",{name:"Tìm công cụ và lệnh"});
  await expect(dialog.getByRole("combobox",{name:"Tìm lệnh Workbench"})).toBeFocused();
  await page.keyboard.press("Escape");await dialog.waitFor({state:"detached"});
 }
 async function verifyTileSelection(){
  const table=page.locator("section.qgis-table");
  const command=page.getByRole("textbox",{name:"Dòng lệnh GIS"});
 await focusCommandLine();await command.fill("TILES");await command.press("Enter");
 await page.locator(".qgis-footer-message").filter({hasText:"đã tải · Tiles"}).waitFor();
 await page.locator('[data-layer-id="layer2"]').waitFor();
 await page.waitForTimeout(800);
 if(!await table.isVisible()){await focusCommandLine();await command.fill("ATTR");await command.press("Enter");await table.waitFor();}
 await table.getByLabel("Lớp của bảng thuộc tính").selectOption("layer2");
 const remoteRow=table.locator("tbody tr").first();await remoteRow.waitFor();
 assert.equal(await remoteRow.getByRole("checkbox").isEnabled(),false);
 await remoteRow.click();await page.waitForFunction(()=>!document.querySelector("section.qgis-table tbody input")?.disabled);
 assert.equal(await remoteRow.getByRole("checkbox").isChecked(),true);
 await table.getByRole("button",{name:"Đóng bảng thuộc tính",exact:true}).click();
 await focusCommandLine();await command.fill("TILES");await command.press("Enter");
 await page.locator(".qgis-footer-message").filter({hasText:"đang hiển thị"}).waitFor();await page.waitForTimeout(800);
 await expect(page.locator(".qgis-footer-message")).toContainText("1 đối tượng được chọn");
 // This fixture intentionally serves an incomplete full-layer snapshot. The
 // feature becomes pageable again when the tile provider is restored.
 await focusCommandLine();await command.fill("TILES");await command.press("Enter");
 await page.locator(".qgis-footer-message").filter({hasText:"đã tải · Tiles"}).waitFor();
 await focusCommandLine();await command.fill("ATTR");await command.press("Enter");await table.waitFor();
 await table.getByLabel("Lớp của bảng thuộc tính").selectOption("layer2");
 await expect(remoteRow.getByRole("checkbox")).toBeChecked();
 await table.getByRole("button",{name:"Đóng bảng thuộc tính",exact:true}).click();
 await focusCommandLine();await command.fill("TILES");await command.press("Enter");
 await page.locator(".qgis-footer-message").filter({hasText:"đang hiển thị"}).waitFor();
 console.log("PASS synthetic Chromium: unloaded tile rows cannot be selected before hydration");
 }
 if(sessionScopeOnly){
   const filters=page.getByRole("heading",{name:"Bộ lọc Thuộc tính có kiểu & Truy vấn Không gian"});
   await page.getByRole("heading",{name:"Không có quyền truy cập",exact:true}).waitFor().catch(async error=>{console.error("Session checks",scopeReads,page.url(),(await page.locator("body").innerText()).slice(0,450));throw error;});
   assert.equal(await filters.count(),0);
   assert.equal(await page.locator(".ovg-unified-workspace").count(),0);
   denyPanelSession=false;
   await page.getByRole("button",{name:"Thử lại",exact:true}).click();
   await filters.waitFor();
   const queryName=page.locator('input[value="Bộ lọc đã lưu"]');
   await queryName.fill("Bản nháp chỉ của A");
   scopeActor="fixture-b";
   await page.evaluate(()=>window.dispatchEvent(new Event("focus")));
   await expect(page.locator(".ovg-account-name")).toHaveText("Spatial Test B");
   await filters.waitFor();
   await expect(page.locator('input[value="Bản nháp chỉ của A"]')).toHaveCount(0);
   denyPanelSession=true;
   await page.evaluate(()=>window.dispatchEvent(new Event("focus")));
   await page.getByRole("heading",{name:"Không có quyền truy cập",exact:true}).waitFor();
   assert.equal(await filters.count(),0);
   console.log("PASS Managed query panel: failed mount revalidation locks workspace, actor switch isolates edit state, subsequent denial removes data");
 }else if(navigationGuardOnly){
   await first.click();
   const command=page.getByRole("textbox",{name:"Dòng lệnh GIS"});
   await command.fill("POLYGON");await command.press("Enter");
   const before=page.url();
   await page.locator('summary[aria-label="Chế độ dự án: Online"]').click();
   const stay=page.waitForEvent("dialog").then(async dialog=>{assert.match(dialog.message(),/biên tập/);await dialog.dismiss();});
   await page.getByRole("link",{name:"Mở gói khảo sát offline"}).click();
   await stay;
   await expect(page).toHaveURL(before);
   const dismiss=page.waitForEvent("dialog").then(async dialog=>{assert.match(dialog.message(),/biên tập/);await dialog.dismiss();});
   await page.evaluate(()=>history.back());
   await dismiss;
   await expect(page).toHaveURL(before);
   await expect(first).toBeVisible();
   const accept=page.waitForEvent("dialog").then(dialog=>dialog.accept());
   await page.evaluate(()=>history.back());
   await accept;
   await expect(page).toHaveURL(new URL("/app/projects",testUrl).href);
   await expect(page.getByRole("heading",{name:"Dự án của bạn"})).toBeVisible();
   assert.equal(edits.length,0);
   console.log("PASS actual polygon editing guards same-origin offline link and Back through one Router without committing edits");
 }else if(process.env.OVG_PROVIDER_SELECTION_ONLY==="1"){
  await verifyTileSelection();
 }else if(catalogOnly){
  const tree=page.getByRole("tree",{name:"Cây lớp"});
  assert.ok(await tree.getByRole("treeitem").count()<100);
  await first.press("End");
  const last=tree.getByRole("button",{name:"Survey layer 177",exact:true});
  await expect(last).toBeFocused();
  assert.ok(await tree.getByRole("treeitem").count()<100);
  await last.press("Home");
  await expect(first).toBeFocused();
  console.log("PASS paged Managed catalog and keyboard navigation across virtual layer rows");
 }else if(paired){
  await first.click();
  await focusCommandLine();
  const command=page.getByRole("textbox",{name:"Dòng lệnh GIS"});
  await command.fill("ATTR");await command.press("Enter");
  const table=page.locator("section.qgis-table");
  await table.getByLabel("Lớp của bảng thuộc tính").selectOption("layer1");
  await table.getByRole("textbox",{name:"Lọc bảng thuộc tính"}).fill(paired.properties.name);
  const row=table.locator("tbody tr").filter({has:page.getByRole("cell",{name:paired.id,exact:true})});
  await expect(row).toHaveCount(1);
  for(const [field,value] of Object.entries(paired.properties)){
    const column=table.getByRole("columnheader",{name:field,exact:true});
    const index=await column.evaluate(header=>header.cellIndex);
    await expect(row.getByRole("cell").nth(index)).toHaveText(String(value));
  }
  await expect(table.getByRole("button",{name:"Sửa thuộc tính",exact:true})).toBeDisabled();
  await row.press("Enter");
  await expect(row).toHaveClass(/selected/);
  if(process.env.OVG_WEB_ATTRIBUTE_SCREENSHOT)await table.screenshot({path:process.env.OVG_WEB_ATTRIBUTE_SCREENSHOT});
  await table.getByRole("button",{name:"Sửa thuộc tính",exact:true}).click();
  const edit=page.getByRole("dialog",{name:"Sửa biểu mẫu đối tượng",exact:true});
  const rank=edit.getByRole("textbox",{name:"rank",exact:true});
  await expect(rank).toHaveValue(String(paired.properties.rank));
  await expect(edit.getByRole("button",{name:"Lưu toàn bộ thuộc tính"})).toBeDisabled();
  assert.ok(Math.abs((await edit.boundingBox()).width-640)<2);
  if(paired.formLayout){
    const layout=await measureAttributeEditor(edit);
    assert.deepEqual(layout.fields,paired.formLayout.fields,"field sizes must match Studio for the same schema");
    assert.equal(layout.dialog[0],paired.formLayout.dialog[0]);
  }
  if(process.env.OVG_WEB_EDIT_SCREENSHOT)await edit.screenshot({path:process.env.OVG_WEB_EDIT_SCREENSHOT});
  await edit.getByText("Thuộc tính dạng JSON",{exact:true}).click();
  const jsonPreview=edit.getByRole("textbox",{name:/^Thuộc tính /});
  assert.equal(await jsonPreview.evaluate(input=>input.readOnly),true);
  assert.deepEqual(JSON.parse(await jsonPreview.inputValue()),paired.properties);
  await edit.getByText("Thuộc tính dạng JSON",{exact:true}).click();
  const size=page.viewportSize();
  await page.setViewportSize({width:390,height:670});
  const fit=await edit.boundingBox();
  assert.ok(fit.x>=0&&fit.y>=0&&fit.x+fit.width<=390&&fit.y+fit.height<=670,"editor fits the narrow viewport "+JSON.stringify(fit));
  await page.setViewportSize(size);
  await rank.fill("3.5");
  await expect(rank).toHaveAttribute("aria-invalid","true");
  await expect(rank).toHaveAccessibleDescription(/rank/);
  await edit.getByRole("button",{name:"Đóng",exact:true}).click();
  await edit.getByRole("button",{name:"Tiếp tục sửa"}).click();
  await expect(rank).toHaveValue("3.5");
  await edit.getByRole("button",{name:"Đóng",exact:true}).click();
  await edit.getByRole("button",{name:"Bỏ thay đổi"}).click();
  await expect(edit).toHaveCount(0);
  await table.getByRole("button",{name:"Sửa thuộc tính",exact:true}).click();
  await expect(rank).toHaveValue(String(paired.properties.rank));
  await rank.fill("4");
  await page.context().setOffline(true);
  await expect.poll(()=>page.evaluate(()=>navigator.onLine)).toBe(false);
  await expect(edit.getByRole("status").filter({hasText:"Mất kết nối"})).toBeVisible();
  await expect(edit.getByRole("button",{name:"Lưu toàn bộ thuộc tính"})).toBeDisabled();
  await rank.fill("5");
  await expect(rank).toHaveValue("5");
  assert.equal(edits.length,0);
  await page.context().setOffline(false);
  await expect(edit.getByRole("button",{name:"Lưu toàn bộ thuộc tính"})).toBeEnabled();
  await expect(rank).toHaveValue("5");
  assert.equal(edits.length,0);
  await rank.fill("4");
  await edit.getByRole("button",{name:"Lưu toàn bộ thuộc tính"}).click();
  const retry=edit.getByRole("button",{name:"Thử lại lưu"});
  await expect(retry).toBeEnabled();
  await expect(edit.getByRole("alert")).toBeVisible();
  await expect(rank).toBeDisabled();
  await expect(rank).toHaveValue("4");
  await page.context().setOffline(true);
  await expect(retry).toBeDisabled();
  await expect(edit.getByRole("status").filter({hasText:"trước khi nhận xác nhận"})).toBeVisible();
  await page.context().setOffline(false);
  await expect(retry).toBeEnabled();
  await retry.click();
  await expect(edit).toHaveCount(0);
  assert.equal(edits.length,2);
  assert.deepEqual(edits[0],edits[1]);
  assert.deepEqual(edits[0].operations,[{op_type:"update",feature_id:paired.id,properties:{...paired.properties,rank:4}}]);
  await expect(row.getByRole("cell",{name:"4",exact:true})).toBeVisible();
  layer.capabilities=layer.capabilities.map(capability=>capability.name==="edit"?{...capability,actor_authorized:false}:capability);
  await page.reload();
  await first.click();
  if(!await table.isVisible()){
    await focusCommandLine();await command.fill("ATTR");await command.press("Enter");
  }
  await table.getByLabel("Lớp của bảng thuộc tính").selectOption("layer1");
  await row.press("Enter");
  await expect(row).toHaveClass(/selected/);
  await expect(table.getByRole("button",{name:"Sửa thuộc tính",exact:true})).toBeDisabled();
  assert.deepEqual(errors,[]);
  console.log("PASS shared attribute editor: discard and lost commit response retried with identical operation");
  console.log("PASS Chromium attribute table opened and filtered the OGR-verified Studio point by name, UUID, rank and boolean");
 }else if(process.env.OVG_RIBBON_ONLY==="1"){
  await first.click();
  const ribbon=page.getByTestId("gis-ribbon");
  const layers=ribbon.getByRole("button",{name:"Lớp",exact:true});
  await layers.click();
  const layerMenu=page.getByRole("region",{name:"Menu Lớp",exact:true});
  await expect(layerMenu.getByRole("button",{name:/Bảng thuộc tính/})).toBeVisible();
  const filter=layerMenu.getByRole("textbox",{name:"Tìm công cụ"});
  await filter.fill("bang thuoc tinh");
  await expect(layerMenu.getByRole("button",{name:/Bảng thuộc tính/})).toBeVisible();
  await filter.press("Enter");
  await expect(layerMenu).toBeVisible();
  await expect(page.locator("section.qgis-table")).toBeHidden();
  await page.keyboard.press("Escape");
  await expect(layers).toBeFocused();
  await page.locator(".ovg-project-header").getByRole("button",{name:/Tìm công cụ/}).click();
  const palette=page.getByRole("dialog",{name:"Tìm công cụ và lệnh"});
  const search=palette.getByRole("combobox",{name:"Tìm lệnh Workbench"});
  await expect(search).toBeFocused();
  await search.fill("bang thuoc tinh");
  await expect(palette.getByRole("option",{name:/Bảng thuộc tính/}).first()).toBeVisible();
  await search.fill("view.attributes");
  await expect(palette.getByRole("option",{name:/Bảng thuộc tính/})).toBeVisible();
  await search.press("Enter");
  await expect(palette).toBeHidden();
  await expect(page.locator("section.qgis-table")).toBeVisible();
  if(process.env.OVG_WEB_FRAME_SCREENSHOT){
   await page.setViewportSize({width:1280,height:800});
   await page.screenshot({path:process.env.OVG_WEB_FRAME_SCREENSHOT});
  }
  const storage=page.getByLabel("Chế độ dự án: Online");
  expect(await storage.evaluate(el=>{const r=el.getBoundingClientRect();return el.contains(document.elementFromPoint(r.x+r.width/2,r.y+r.height/2));})).toBe(true);
  const header=page.locator(".ovg-project-header");
  expect(await header.evaluate(el=>el.getBoundingClientRect().height<=112&&el.querySelector(".top-right").getBoundingClientRect().right<=innerWidth)).toBe(true);
  assert.deepEqual(errors,[]);
  const previousUrl=page.url();
  const openPicker=async()=>{
    await ribbon.getByRole("button",{name:"Dự án",exact:true}).click();
    await page.getByRole("region",{name:"Menu Dự án"}).getByText("Mở dự án",{exact:true}).click();
    return page.getByRole("dialog",{name:"Mở dự án"});
  };
  let picker=await openPicker();
  await expect(picker.getByRole("textbox",{name:"Tìm dự án"})).toBeFocused();
  await picker.getByRole("button",{name:/Second organization/}).click();
  await expect(picker.getByRole("button",{name:/Bản đồ Đường tỉnh/})).toBeVisible();
  await expect(picker.getByRole("button",{name:/Spatial project/})).toHaveCount(0);
  assert.equal(page.url(),previousUrl);
  await page.keyboard.press("Escape");
  await expect(picker).toHaveCount(0);
  await expect(ribbon.getByRole("button",{name:"Dự án",exact:true})).toBeFocused();
  await expect(page.locator("section.qgis-table")).toBeVisible();
  picker=await openPicker();
  await picker.getByRole("textbox",{name:"Tìm dự án"}).fill("absent");
  await expect(picker.getByText("Không tìm thấy dự án phù hợp.")).toBeVisible();
  await picker.getByRole("textbox",{name:"Tìm dự án"}).fill("");
  otherOrgDenied=true;
  await picker.getByRole("button",{name:/Second organization/}).click();
  await expect(picker.getByRole("alert")).toHaveText("Không tải được danh sách dự án.");
  await expect(picker.getByRole("button",{name:/Bản đồ Đường tỉnh|Spatial project/})).toHaveCount(0);
  assert.equal(page.url(),previousUrl);
  otherOrgDenied=false;
  await picker.getByRole("button",{name:/Fixture/}).click();
  await picker.getByRole("button",{name:/Second organization/}).click();
  const projectSearch=picker.getByRole("textbox",{name:"Tìm dự án"});
  await projectSearch.fill("ban do duong tinh");
  await expect(picker.getByRole("button",{name:/Bản đồ Đường tỉnh/})).toBeVisible();
  await projectSearch.fill("other-project");
  await projectSearch.press("Enter");
  await expect(page.locator(".ovg-ws-trigger")).toContainText("Bản đồ Đường tỉnh");
  const frame=page.locator(".ovg-workbench-frame");
  await frame.getByLabel("Chế độ dự án: Online").click();
  await frame.getByRole("link",{name:"Mở gói khảo sát offline"}).click();
  await expect(page).toHaveURL(/\/offline-field\/other-org\/other-project$/);
  await expect(frame.getByRole("heading",{name:"Khảo sát ngoại tuyến"})).toBeVisible();
  await frame.getByLabel("Chế độ dự án: Offline").click();
  await frame.getByRole("link",{name:"Mở dự án online"}).click();
  await expect(page).toHaveURL(/\/app\/organizations\/other-org\/projects\/other-project\/spatial$/);
  await expect(frame.locator(".ovg-ws-trigger")).toContainText("Bản đồ Đường tỉnh");
  assert.equal(new URL(page.url()).pathname,"/app/organizations/other-org/projects/other-project/spatial");
  assert.deepEqual(errors,[]);
  console.log("PASS Web ribbon: layer menu, keyboard focus, unaccented search and attribute table by command ID");
 }else if(process.env.OVG_SELECTION_ONLY==="1"){
  const canvas=page.locator(".maplibregl-canvas").first();await canvas.waitFor();await page.locator('[data-testid="map-engine-ready"][data-ready="true"]').waitFor({state:"attached"});
  const box=page.locator(".ovg-select-box");const r=await canvas.boundingBox();assert.ok(r&&r.width>160&&r.height>160);
  const drag=async(end,escape=false)=>{await page.mouse.move(r.x+40,r.y+80);await page.mouse.down();await page.mouse.move(end[0],end[1],{steps:8});await box.waitFor({state:"visible"});if(escape)await page.keyboard.press("Escape");await page.mouse.up();await box.waitFor({state:"detached"});};
  await drag([r.x+140,r.y+180]);await drag([r.x-20,r.y+150]);await drag([r.x+140,r.y+180],true);await drag([r.x+140,r.y+180]);assert.deepEqual(errors,[]);console.log("PASS LiveApp selection rectangle release inside/outside, Escape and next gesture");
 }else if(process.env.OVG_PLUGIN071_ONLY==="1"){
  assert.equal(await page.locator(".qgis-plugin-toolbar").getByText("Quản lý số nhà",{exact:false}).count(),0);
  assert.equal(domainCalls,0,"no business API before opening plugin");
  const command=async(label)=>{await page.locator(".core-ribbon").getByRole("button",{name:"Plugin",exact:true}).click();const root=page.getByRole("region",{name:"Menu Plugin",exact:true});const trigger=root.locator(".ovg-plugin-sub-trigger").first();await trigger.focus();await trigger.press("ArrowRight");const submenu=page.locator(".ovg-plugin-submenu");await submenu.waitFor();assert.equal(await submenu.locator("code").count(),0);const contained=await submenu.evaluate(el=>{const b=el.getBoundingClientRect();return b.left>=0&&b.right<=innerWidth&&b.top>=0&&b.bottom<=innerHeight});assert.ok(contained,"submenu remains inside viewport");await submenu.getByText(label,{exact:true}).click()};
  await command("Mở không gian");
  const workspace=page.getByRole("complementary",{name:"Quản lý số nhà",exact:true});await workspace.waitFor();
  await workspace.getByRole("button",{name:"Hiện thanh công cụ",exact:true}).click();
  const palette=page.getByRole("toolbar",{name:"Công cụ plugin"});await palette.waitFor();
  const grip=palette.getByRole("button",{name:"Di chuyển thanh công cụ plugin"}),b=await grip.boundingBox(),before=await palette.boundingBox();
  await page.mouse.move(b.x+b.width/2,b.y+b.height/2);await page.mouse.down();await page.mouse.move(b.x+b.width/2+45,b.y+b.height/2+30,{steps:5});await page.mouse.up();
  assert.ok((await palette.boundingBox()).x>before.x+30,"toolbar moves");
  await palette.getByLabel("Vị trí thanh công cụ plugin").selectOption("top");assert.ok(await palette.evaluate(el=>el.classList.contains("dock-top")));
  await palette.getByLabel("Vị trí thanh công cụ plugin").selectOption("bottom");assert.ok(await palette.evaluate(el=>el.classList.contains("dock-bottom")));
  await palette.getByLabel("Vị trí thanh công cụ plugin").selectOption("float");
  const dock=page.getByTestId("studio-dockview");if(await dock.count()){assert.ok(await workspace.evaluate(e=>e.classList.contains("dock-hosted")));await page.getByRole("button",{name:"Bố cục",exact:true}).click();const controls=page.getByRole("toolbar",{name:"Bố cục không gian làm việc",exact:true});const picker=controls.getByLabel("Khung làm việc",{exact:true});const pluginId=await picker.locator("option").evaluateAll(options=>options.map(o=>o.value).find(v=>v.startsWith("plugin:")&&v.endsWith(":workspace")));assert.ok(pluginId);await picker.selectOption(pluginId);await controls.getByRole("button",{name:"Gắn trái",exact:true}).click();await page.keyboard.press("Escape");await expect.poll(async()=>{const p=await workspace.boundingBox(),m=await page.getByTestId("map-canvas").boundingBox();return p&&m&&p.x<m.x}).toBeTruthy()}else{await workspace.getByLabel("Vị trí khung plugin").selectOption("left");assert.ok(await workspace.evaluate(e=>e.classList.contains("side-left")))}
  await workspace.getByRole("button",{name:"Địa bàn",exact:true}).click();
  await workspace.getByRole("button",{name:"Đóng plugin",exact:true}).click();
  await workspace.waitFor({state:"detached"});assert.equal(await palette.count(),0);
  assert.equal(await first.count(),1);assert.equal(await second.count(),1);
  await command("Mở không gian");await workspace.waitFor();
  if(await dock.count())assert.ok(await workspace.evaluate(e=>e.classList.contains("dock-hosted")));else assert.equal(await workspace.getByLabel("Vị trí khung plugin").inputValue(),"left");
  await workspace.getByRole("button",{name:"Nghiệp vụ số nhà",exact:true}).click();
  const dialog=page.getByRole("dialog",{name:"Nghiệp vụ số nhà",exact:true});await dialog.waitFor();
  await dialog.getByRole("button",{name:"Đóng",exact:true}).click();await dialog.waitFor({state:"detached"});
  await workspace.getByRole("button",{name:"Đóng plugin",exact:true}).click();
  await page.locator(".core-ribbon").getByRole("button",{name:"Plugin",exact:true}).click();
  await page.getByRole("region",{name:"Menu Plugin"}).getByRole("button",{name:/Plugin & công cụ mở rộng/}).click();
  const manager=page.getByRole("dialog",{name:"Chợ ứng dụng"});await manager.waitFor();
  await manager.getByRole("group",{name:"Danh sách plugin"}).waitFor();
  const findApp=manager.getByRole("searchbox",{name:"Tìm ứng dụng"});
  const releases=manager.locator(".partner-marketplace");
  await expect(releases.getByRole("alert")).toContainText("Không đọc được danh mục");
  marketUnavailable=false;
  await releases.getByRole("button",{name:"Thử lại"}).click();
  await findApp.fill("do dac duong");
  await expect(releases.getByText("Bản đồ đường tỉnh",{exact:true})).toBeVisible();
  await expect(releases.getByRole("button",{name:"Cài vào tổ chức"})).toBeVisible();
  await manager.getByRole("tab",{name:"Đã cài",exact:true}).click();
  await expect(releases.getByText("Bản đồ đường tỉnh",{exact:true})).toHaveCount(0);
  await manager.getByRole("tab",{name:"Chưa cài",exact:true}).click();
  await expect(releases.getByText("Bản đồ đường tỉnh",{exact:true})).toBeVisible();
  await findApp.fill("zz-no-matching-plugin");
  await manager.getByRole("button",{name:"Xóa bộ lọc"}).press("Enter");
  await expect(findApp).toHaveValue("");
  await expect(findApp).toBeFocused();
  await expect(manager.getByRole("tab",{name:"Tất cả",exact:true})).toHaveAttribute("aria-selected","true");
  await findApp.fill("GIS Core");
  await expect(manager.getByRole("button",{name:/GIS Core/})).toHaveAttribute("aria-pressed","true");
  await expect(manager.getByRole("button",{name:"Mở bản đồ",exact:true})).toBeVisible();
  await findApp.fill("so nha");
  await expect(manager.getByRole("group",{name:"Danh sách plugin"}).getByRole("button",{name:/số nhà/i})).toBeVisible();
  await findApp.fill("house_numbering");
  await expect(manager.getByRole("group",{name:"Danh sách plugin"}).getByRole("button",{name:/số nhà/i})).toBeVisible();
  await findApp.fill("");
  await manager.getByRole("tab",{name:"Đã cài",exact:true}).click();
  assert.ok(await manager.getByRole("button",{name:"Ngừng sử dụng",exact:true}).isVisible());
  await manager.getByRole("button",{name:"Thẻ",exact:true}).click();assert.ok(await manager.locator(".ovg-market-grid").first().isVisible());
  await manager.getByRole("button",{name:"Danh sách",exact:true}).click();
  if(process.env.OVG_DIALOG072_ONLY==="1"){
   const old=page.viewportSize();
   for(const width of [1920,1280,768,640,390,360]){
    await page.setViewportSize({width,height:width<640?720:900});await page.waitForTimeout(100);
    const layout=await manager.evaluate(el=>{const b=el.getBoundingClientRect(),body=el.querySelector(".live-modal-body"),buttons=[...el.querySelectorAll(".ovg-plugin-manager-actions button")];return {width:innerWidth,left:b.left,right:b.right,client:body.clientWidth,scroll:body.scrollWidth,padding:parseFloat(getComputedStyle(body).paddingLeft),gap:parseFloat(getComputedStyle(el.querySelector(".ovg-market-top")).gap),buttons:buttons.every(x=>{const r=x.getBoundingClientRect();return r.left>=b.left-1&&r.right<=b.right+1})}});
    console.log("DIALOG072",JSON.stringify(layout));assert.ok(layout.left>=-1&&layout.right<=width+1&&layout.scroll<=layout.client+1&&layout.buttons,"no clipped action or horizontal overflow");assert.ok(layout.padding>=12&&layout.gap>=10,"shared modal spacing" );
   }
   await page.setViewportSize(old);if(process.env.OVG_UI_SCREENSHOTS)await manager.screenshot({path:process.env.OVG_UI_SCREENSHOTS+"/plugin-manager.png"});await manager.getByRole("button",{name:"Phóng to cửa sổ"}).click();assert.ok(await manager.evaluate(e=>e.classList.contains("ovg-dialog-maximized")));
   await manager.getByRole("button",{name:"Khôi phục kích thước"}).click();assert.ok(await manager.evaluate(e=>!e.classList.contains("ovg-dialog-maximized")));
  }
  await manager.getByRole("button",{name:"Đóng",exact:true}).click();
  if(process.env.OVG_DIALOG072_ONLY==="1"){
    const account=page.getByRole("button",{name:"Menu tài khoản",exact:true});await account.click();
    await page.getByLabel("Giao diện sáng tối").selectOption("dark");
    await page.waitForFunction(()=>document.documentElement.dataset.ovgTheme==="dark");
    await account.click();await page.reload({waitUntil:"domcontentloaded"});await first.waitFor();
    await page.waitForFunction(()=>document.documentElement.dataset.ovgTheme==="dark");
    await page.locator(".core-ribbon").getByRole("button",{name:"Plugin",exact:true}).click();
    const menu=page.getByRole("region",{name:"Menu Plugin"});assert.equal(await menu.evaluate(e=>getComputedStyle(e).backgroundColor),"rgb(32, 43, 52)");
    await menu.getByRole("button",{name:/Plugin & công cụ mở rộng/}).click();await manager.waitFor();
    const themeLayout=await manager.evaluate(el=>({bg:getComputedStyle(el).backgroundColor,body:getComputedStyle(el.querySelector(".live-modal-body")).backgroundColor,ink:getComputedStyle(el).color}));
    console.log("DARK072",JSON.stringify(themeLayout));assert.equal(themeLayout.bg,"rgb(32, 43, 52)");
    await manager.getByRole("button",{name:"Đóng",exact:true}).click();
    await account.click();await page.getByLabel("Giao diện sáng tối").selectOption("light");await page.waitForFunction(()=>document.documentElement.dataset.ovgTheme==="light");await account.click();
  }
  const openMarket=async()=>{
    await page.getByTestId("gis-ribbon").getByRole("button",{name:"Plugin",exact:true}).click();
    await page.getByRole("region",{name:"Menu Plugin"}).getByRole("button",{name:/Plugin & công cụ mở rộng/}).click();
    await manager.waitFor();
  };
  await openMarket();
  await findApp.fill("house_numbering");
  const remove=manager.getByRole("button",{name:"Gỡ khỏi dự án",exact:true});
  await remove.click();
  const confirm=page.getByRole("dialog",{name:"Xác nhận",exact:true});
  await confirm.getByRole("button",{name:"Hủy",exact:true}).click();
  assert.deepEqual(lifecycle,[]);
  await remove.click();
  await confirm.getByRole("button",{name:"Gỡ",exact:true}).click();
  const install=manager.getByRole("button",{name:"Cài vào dự án",exact:true});
  await expect(install).toBeEnabled();
  assert.deepEqual(lifecycle,["disable"]);
  await manager.getByRole("button",{name:"Đóng",exact:true}).click();
  await page.getByTestId("gis-ribbon").getByRole("button",{name:"Plugin",exact:true}).click();
  await expect(page.getByRole("region",{name:"Menu Plugin"}).locator(".ovg-plugin-sub-trigger")).toHaveCount(0);
  await page.keyboard.press("Escape");
  await openMarket();
  await findApp.fill("house_numbering");
  await install.click();
  await expect(remove).toBeEnabled();
  assert.deepEqual(lifecycle,["disable","activate"]);
  await manager.getByRole("button",{name:"Đóng",exact:true}).click();
  await command("Mở không gian");
  await expect(workspace).toBeVisible();
  assert.deepEqual(errors,[]);
  console.log("PASS SPEC 071: hidden default, scoped lazy plugin, movable palette, workspace docking, native workbench, close and restore");
 }else if(process.env.OVG_LAYER070_ONLY==="1"){
  const firstRow=page.locator('[data-layer-id="layer1"]'),secondRow=page.locator('[data-layer-id="layer2"]');
  await first.click();
  const dock=page.locator(".qgis-dock"),widthHandle=page.getByRole("separator",{name:"Đổi chiều rộng cây layer"});
  const drag=async(handle,dx,dy)=>{const b=await handle.boundingBox();await page.mouse.move(b.x+b.width/2,b.y+b.height/2);await page.mouse.down();await page.mouse.move(b.x+b.width/2+dx,b.y+b.height/2+dy,{steps:6});
   const scope=await handle.evaluate(e=>{const r=e.parentElement.getBoundingClientRect();return {left:r.left,right:r.right,top:r.top,bottom:r.bottom,axis:e.getAttribute("aria-orientation")}});
   const ghost=page.locator(".ovg-split-ghost"),g=await ghost.boundingBox();assert.ok(g,"resize preview is visible");
   if(scope.axis==="horizontal"){assert.ok(g.x>=scope.left-1&&g.x+g.width<=scope.right+1,"horizontal guide stays within panel width")}else{assert.ok(g.y>=scope.top-1&&g.y+g.height<=scope.bottom+1,"vertical guide stays within panel height")}
   await page.mouse.up();assert.equal(await ghost.count(),0,"preview removed after pointer release")};
  const w0=(await dock.boundingBox()).width;await drag(widthHandle,55,0);
  const w1=(await dock.boundingBox()).width;assert.ok(w1>=w0+45,"dock must grow by pointer delta");
  const browserPanel=page.locator(".qgis-browser"),browserHandle=page.getByRole("separator",{name:"Chiều cao Trình duyệt"});
  const h0=(await browserPanel.boundingBox()).height;await drag(browserHandle,0,40);
  const h1=(await browserPanel.boundingBox()).height;assert.ok(h1>=h0+30,"browser height must grow");
  await first.dblclick();const props=page.getByRole("dialog",{name:/Thuộc tính lớp/});await props.waitFor();
  const dialogH=props.getByRole("separator",{name:"Chiều cao cửa sổ"}),dialogW=props.getByRole("separator",{name:"Chiều rộng cửa sổ"});
  const box0=await props.boundingBox();await drag(dialogW,-45,0);await drag(dialogH,0,-40);
  const box1=await props.boundingBox();assert.ok(box1.width<box0.width-40&&box1.height<box0.height-40,"dialog resize both axes");
  await props.getByRole("tab",{name:"Nhãn",exact:true}).click();
  await props.getByLabel("Kiểu nhãn").selectOption("field");
  assert.ok(await props.getByRole("button",{name:"Áp dụng kiểu trên bản đồ"}).isVisible());
  const contained=await props.evaluate(el=>{const b=el.getBoundingClientRect(),foot=el.querySelector(".lp-footer").getBoundingClientRect(),body=el.querySelector(".lp-body");return {bottom:b.bottom,footer:foot.bottom,scroll:body.scrollHeight,client:body.clientHeight,styles:[el,el.querySelector(".live-modal-body"),el.querySelector(".layer-properties"),body].map(x=>({h:x.getBoundingClientRect().height,display:getComputedStyle(x).display,flex:getComputedStyle(x).flex,overflow:getComputedStyle(x).overflow}))}});
  console.log("DIALOG_LAYOUT",JSON.stringify(contained));assert.ok(contained.footer<=contained.bottom+1&&contained.scroll>contained.client,"footer stays within dialog while content scrolls");
  await props.getByRole("button",{name:"Hủy",exact:true}).click();
  assert.equal(await page.getByRole("group",{name:"Thao tác hàng loạt"}).count(),0);
  const rowLock=firstRow.getByRole("button",{name:"Khóa chỉnh sửa Buildings",exact:true});
  assert.equal(await rowLock.getAttribute("data-lock-state"),"unlocked");
  const edit=firstRow.getByRole("button",{name:"Chỉnh sửa Buildings",exact:true}),select=firstRow.getByRole("button",{name:"Cho phép chọn Buildings",exact:true});
  await select.click();assert.equal(await select.getAttribute("aria-pressed"),"false");await select.click();
  await edit.click();assert.equal(await edit.getAttribute("aria-pressed"),"true");assert.ok(await rowLock.isDisabled());await edit.click();assert.equal(await edit.getAttribute("aria-pressed"),"false");
  await rowLock.click();assert.ok(await edit.isDisabled());assert.equal(await rowLock.getAttribute("data-lock-state"),"locked");
  await second.click({modifiers:["Control"]});
  const batch=page.getByRole("group",{name:"Thao tác hàng loạt"});
  await batch.getByRole("button",{name:"Cho phép chọn hàng loạt",exact:true}).click();
  const bulkLock=batch.getByRole("button",{name:"Khóa / mở khóa hàng loạt"});
  assert.equal(await bulkLock.getAttribute("aria-pressed"),"mixed");
  await bulkLock.click();assert.equal(await bulkLock.getAttribute("aria-pressed"),"true");
  await bulkLock.click();assert.equal(await rowLock.getAttribute("data-lock-state"),"unlocked");
  assert.equal(await firstRow.getByRole("button",{name:"Cho phép chọn Buildings"}).getAttribute("aria-pressed"),"false");
  assert.equal(await secondRow.getByRole("button",{name:"Cho phép chọn Second layer"}).getAttribute("aria-pressed"),"false");
  await batch.getByRole("button",{name:"Cho phép chọn hàng loạt",exact:true}).click();
  await first.click();assert.equal(await batch.count(),0);
  const narrowControls=await firstRow.evaluate(el=>{const b=el.getBoundingClientRect();return [...el.querySelectorAll(".qgis-row-toggle")].every(x=>{const r=x.getBoundingClientRect();return r.width>=20&&r.left>=b.left&&r.right<=b.right})});assert.ok(narrowControls);
  await firstRow.getByRole("button",{name:"Nhãn Buildings",exact:true}).click({button:"right"});
  const quick=page.getByRole("dialog",{name:"Nhãn nhanh",exact:true});await quick.waitFor();
  await quick.locator("select").selectOption({index:1});
  await quick.getByText("Nền nhãn",{exact:true}).click();
  await quick.getByRole("button",{name:"Thiết lập nhãn…"}).click();
  const styling=page.getByRole("complementary",{name:"Bảng kiểu lớp"});await styling.waitFor();
  const sw0=(await styling.boundingBox()).width;await drag(styling.getByRole("separator",{name:"Chiều rộng bảng kiểu lớp"}),-45,0);assert.ok((await styling.boundingBox()).width>=sw0+35);
  await styling.getByRole("button",{name:"Đóng bảng kiểu lớp"}).click();
  await page.getByRole("button",{name:"Thứ tự vẽ",exact:true}).click();
  const order=page.locator(".ovg-render-order");await order.getByRole("button",{name:"Đưa lên Second layer",exact:true}).click();
  assert.ok((await order.locator("div").first().innerText()).includes("Second layer"));
  await page.getByRole("button",{name:"Thứ tự vẽ",exact:true}).click();
  const base=page.getByRole("button",{name:/Bản đồ nền/}).filter({hasText:"Bản đồ nền"}).first();
  await base.click();assert.equal(await base.getAttribute("aria-expanded"),"false");await base.click();
  const basemapPanel=page.locator(".qgis-basemaps"),baseHandle=page.getByRole("separator",{name:"Chiều cao Bản đồ nền"}),bh0=(await basemapPanel.boundingBox()).height;
  await drag(baseHandle,0,-35);const bh1=(await basemapPanel.boundingBox()).height;assert.ok(bh1>=bh0+25,"basemap height must grow");
  await page.getByRole("button",{name:"Lọc trạng thái lớp",exact:true}).click();await page.getByRole("group",{name:"Trạng thái lớp",exact:true}).getByRole("button",{name:"Có nhãn",exact:true}).click();
  assert.equal(await firstRow.count(),1);assert.equal(await secondRow.count(),0);
  await page.getByRole("button",{name:"Lọc trạng thái lớp",exact:true}).click();await page.getByRole("group",{name:"Trạng thái lớp",exact:true}).getByRole("button",{name:"Tất cả",exact:true}).click();
  await page.reload({waitUntil:"domcontentloaded"});await first.waitFor();await second.waitFor();
  assert.ok(Math.abs((await dock.boundingBox()).width-w1)<=2,"dock width restored");
  assert.ok(Math.abs((await browserPanel.boundingBox()).height-h1)<=2,"browser height restored");
  assert.ok(Math.abs((await basemapPanel.boundingBox()).height-bh1)<=2,"basemap height restored");
  assert.equal(await firstRow.getByRole("button",{name:"Nhãn Buildings",exact:true}).getAttribute("aria-pressed"),"true");
  await page.getByRole("button",{name:"Thứ tự vẽ",exact:true}).click();
  assert.ok((await page.locator(".ovg-render-order div").first().innerText()).includes("Second layer"));
  assert.deepEqual(errors,[]);
  console.log("PASS SPEC 070: compact batch, lock states, label editor, dock and modal resizing, render order, basemap collapse, filters and persistence");
 }else if(process.env.OVG_COLUMNS_ONLY==="1"){
  const openTable=async()=>{await first.click();await focusCommandLine();const command=page.getByRole("textbox",{name:"Dòng lệnh GIS"});await command.fill("ATTR");await command.press("Enter");const t=page.locator("section.qgis-table");await t.waitFor();await t.getByLabel("Lớp của bảng thuộc tính").selectOption("layer1");await t.locator("tbody tr").first().waitFor();return t};
  const table=await openTable();await table.getByRole("button",{name:"Cột",exact:true}).click();
  const width=table.getByLabel("Độ rộng cột height_m");await width.fill("240");await width.press("Enter");
  assert.equal(await table.getByRole("columnheader",{name:"height_m",exact:true}).evaluate(e=>e.style.width),"240px");
  await table.getByRole("button",{name:"Đóng bảng thuộc tính",exact:true}).click();
  await page.reload({waitUntil:"domcontentloaded",timeout:45000});const reopened=await openTable();
  assert.equal(await reopened.getByRole("columnheader",{name:"height_m",exact:true}).evaluate(e=>e.style.width),"240px");
  const copy=reopened.getByRole("button",{name:"Sao chép vùng chọn",exact:true});assert.equal(await copy.isEnabled(),false);
  await reopened.locator("tbody tr").first().getByRole("checkbox").check();assert.equal(await copy.isEnabled(),true);
  console.log("PASS column width persisted through F5 and selected-copy guard (synthetic)");
 }else if(process.env.OVG_EXPORT_ONLY==="1"){
  await first.click();await focusCommandLine();const command=page.getByRole("textbox",{name:"Dòng lệnh GIS"});await command.fill("EXPORT");await command.press("Enter");
  const xp=page.getByRole("dialog",{name:"Xuất dữ liệu"});await xp.waitFor();
  await xp.getByRole("radio",{name:"Toàn bộ lớp",exact:true}).click();
  await xp.getByRole("radio",{name:/Shapefile/}).click();
  await xp.getByRole("button",{name:"Kiểm tra trước khi xuất"}).click();
  const confirm=xp.getByRole("button",{name:/⬇ Xuất/});await confirm.waitFor();
  assert.equal(await confirm.isEnabled(),false);
  await xp.getByLabel(/Chuyển đổi QA cần xác nhận/).check();await confirm.click();
  await xp.getByRole("status").filter({hasText:"Lỗi:"}).waitFor();assert.equal(binaryRequests.length,1);
  const [download]=await Promise.all([page.waitForEvent("download"),confirm.click()]);
  assert.ok(download.suggestedFilename().endsWith(".zip"));await xp.getByText(/Đã tải 1 tệp/).waitFor();
  assert.equal(binaryRequests.length,2);assert.deepEqual(binaryRequests[0],binaryRequests[1]);
  console.log("PASS binary export approval, exact operation retry and checksum-gated download (synthetic)");
 }else if(process.env.OVG_SHELL_ONLY==="1"){
  const cameraKey="ovg-workspace:v1:fixture:fixture-org:fixture-project:camera";
  const canvas=page.locator(".maplibregl-canvas").first();
  await canvas.waitFor();await page.waitForTimeout(400);
  // The map fills its document group; no extra global navigation toolbar.
  await expect(page.getByRole("button",{name:"Tìm địa chỉ / Chỉ đường",exact:true})).toHaveCount(0);
  await expect(page.locator('.ovg-gis-tools > .qgis-plugin-toolbar')).toHaveCount(0);
  const mapSlot=page.locator('[data-slot="map"]');
  await expect(mapSlot).toBeVisible();
  const mapGroup=page.getByRole('region',{name:'Bản đồ',exact:true});
  await expect(mapGroup).toBeVisible();
  await expect(mapGroup.getByRole('tablist')).toBeHidden();
  const layerSlot=page.locator('[data-slot="layers"]');
  await expect(layerSlot).toBeVisible();
  const layerGroup=page.getByRole('region',{name:'Lớp',exact:true});
  await expect(layerGroup.getByRole('tab',{name:'Lớp',exact:true})).toBeVisible();
  const mapBounds=await mapSlot.boundingBox(),groupBounds=await mapGroup.boundingBox();
  console.log("MAP_TOP",JSON.stringify({mapBounds,groupBounds}));
  assert.ok(Math.abs(mapBounds.y-groupBounds.y)<=2,"Map should fill the group from the top");
  console.log('PASS no redundant navigation row or single-map tab; Layers title remains');
  const camera=()=>page.evaluate(key=>JSON.parse(localStorage.getItem(key)),cameraKey);
  assert.equal((await camera()).zoom,14);assert.equal((await camera()).bearing,20);assert.equal((await camera()).pitch,30);
  const command=page.getByRole("textbox",{name:"Dòng lệnh GIS"});
  await checkPaletteShortcut();await focusCommandLine();
  assert.equal(await command.evaluate(e=>e===document.activeElement),true);
  await command.fill("layer: Second layer");
  await command.press("Enter");
  const locator=page.getByRole("dialog",{name:"Kết quả tra cứu"});
  await locator.waitFor();
  await locator.getByRole("button",{name:"Second layer · Lớp · Máy chủ",exact:true}).click();
  await locator.waitFor({state:"detached"});
  assert.ok(await second.evaluate(e=>e.closest("[data-layer-id]").classList.contains("active")));
  console.log("PASS SHELL-CMD-001 synthetic command search selects the matching layer");
  const compactHeader=page.locator('.ovg-project-header[data-header-layout="compact"]');
  await expect(compactHeader).toBeVisible();
  const headerSearch=compactHeader.getByRole("button",{name:"Tìm công cụ",exact:true});
  const headerActions=["Kết nối phần mềm","Công việc","Nhắc việc","Chat","Chợ ứng dụng"];
  for(const name of headerActions)await expect(compactHeader.getByRole("button",{name,exact:true})).toBeVisible();
  // Wave 20: AI Copilot is a rail system utility, never a second header entry.
  await expect(compactHeader.getByRole("button",{name:/^AI( Copilot)?$/})).toHaveCount(0);
  await expect(page.getByRole("group",{name:"Tiện ích toàn hệ thống"}).getByRole("button",{name:"AI",exact:true})).toBeVisible();
  // Wave 20: no dock toggles in the global header; they are registered toolbar commands, view chrome is one menu.
  for(const name of ["Trình duyệt / Lớp","Bảng","Hộp công cụ","Tập trung bản đồ"])await expect(compactHeader.getByRole("button",{name,exact:true})).toHaveCount(0);
  for(const name of ["Lớp & dữ liệu","Bảng thuộc tính (F6)"])await expect(page.getByRole("button",{name,exact:true})).toBeVisible();
  await expect(compactHeader.locator(".ovg-view-menu>summary")).toBeVisible();
  await expect(headerSearch).toBeVisible();
  const headerGeometry=async()=>compactHeader.evaluate(el=>{const rect=el.getBoundingClientRect(),top=el.querySelector('#ovg-workspace-topbar'),picker=el.querySelector('.ovg-workspace-picker'),search=el.querySelector('.ovg-workbench-search-button');const nodes=[...top.querySelectorAll('.ovg-header-icon-action')].filter(n=>n.getClientRects().length);return {height:rect.height,width:rect.width,pickerY:picker.getBoundingClientRect().y,searchY:search.getBoundingClientRect().y,overflow:nodes.filter(n=>{const r=n.getBoundingClientRect();return r.left<rect.left-1||r.right>rect.right+1}).length,rows:[...new Set(nodes.map(n=>Math.round(n.getBoundingClientRect().y)))],topWidth:top.getBoundingClientRect().width};});
  const headerDesktop=await headerGeometry();console.log("COMPACT_HEADER",JSON.stringify(headerDesktop));
  assert.equal(headerDesktop.overflow,0);assert.ok(Math.abs(headerDesktop.pickerY-headerDesktop.searchY)<12,"desktop header should use one row");
  assert.ok(headerDesktop.height<=48,"desktop header must leave space for map");
  if(process.env.OVG_COMPACT_HEADER_SCREENSHOT)await compactHeader.screenshot({path:process.env.OVG_COMPACT_HEADER_SCREENSHOT,type:"jpeg",quality:84});
  const attrs=page.getByRole("button",{name:"Bảng thuộc tính (F6)",exact:true});
  const beforeTable=await attrs.getAttribute("aria-pressed");await attrs.click();await expect(attrs).toHaveAttribute("aria-pressed",beforeTable==="true"?"false":"true");await attrs.click();await expect(attrs).toHaveAttribute("aria-pressed",beforeTable);
  console.log("PASS compact header controls and one-row desktop layout");
  // Workbench chrome must resolve the same semantic tokens across every
  // region, without changing the cartographic data colors or map renderer.
  const paletteProbe=async()=>page.evaluate(()=>{
    const root=document.querySelector('.ovg-workbench-frame');
    const probe=document.createElement('i');root.appendChild(probe);
    const resolve=token=>{probe.style.backgroundColor='var('+token+')';return getComputedStyle(probe).backgroundColor};
    const chrome=resolve('--ovg-wb-chrome'),surface=resolve('--ovg-wb-surface'),selected=resolve('--ovg-wb-selected'),ink=resolve('--ovg-ui-ink');
    probe.remove();
    const targets={header:'.ovg-project-header',ribbon:'.core-ribbon',toolbar:'.qgis-toolstrip',layerToolbar:'.qgis-layer-toolbar',dockTitle:'.qgis-dock-title',dockTabs:'.dv-tabs-and-actions-container',status:'.qgis-status',tree:'.qgis-tree',browser:'.qgis-browser',activeLayer:'.qgis-layer-row.active'};
    const actual=Object.fromEntries(Object.entries(targets).map(([id,selector])=>{const el=root.querySelector(selector);return [id,el?{bg:getComputedStyle(el).backgroundColor,fg:getComputedStyle(el).color}:null]}));
    const symbols=[...root.querySelectorAll('.qgis-symbol')].map(el=>getComputedStyle(el).getPropertyValue('--sym').trim());
    return {chrome,surface,selected,ink,actual,symbols,scheme:getComputedStyle(root).colorScheme};
  });
  const mapBefore=await canvas.elementHandle();
  const setMode=async(mode)=>page.evaluate(mode=>{document.documentElement.dataset.ovgTheme=mode;document.documentElement.style.colorScheme=mode;document.body.setAttribute('arco-theme',mode)},mode);
  const initialTheme=await page.evaluate(()=>document.body.getAttribute('arco-theme')||'light');
  const colors=[];
  const accountAction=page.getByRole('button',{name:'Menu tài khoản',exact:true});
  for(const mode of ['light','dark']){
    await accountAction.click();
    const account=page.getByRole('region',{name:'Tài khoản',exact:true});
    await expect(account).toBeVisible();
    await account.getByLabel('Giao diện sáng tối').selectOption(mode);
    await expect.poll(()=>page.evaluate(()=>document.documentElement.dataset.ovgTheme)).toBe(mode);
    const accountPalette=await paletteProbe();
    const accountActual=await account.evaluate(el=>{
      const bg=s=>getComputedStyle(s?el.querySelector(s):el).backgroundColor;
      const selects=[...el.querySelectorAll('.ovg-account-preferences select')].map(e=>({bg:getComputedStyle(e).backgroundColor,fg:getComputedStyle(e).color,height:e.getBoundingClientRect().height,shared:e.classList.contains('ovg-v2-input')}));
      return {bg:bg(),context:bg('.ovg-account-context'),selects};
    });
    assert.equal(accountActual.bg,accountPalette.surface,mode+' account surface');
    assert.equal(accountActual.context,accountPalette.chrome,mode+' account organization');
    assert.equal(accountActual.selects.length,4);
    for(const x of accountActual.selects){assert.equal(x.bg,accountPalette.surface);assert.equal(x.fg,accountPalette.ink);assert.ok(x.shared&&x.height>=28);}
    assert.equal(new Set(accountActual.selects.map(x=>x.height)).size,1);
    if(process.env.OVG_THEME_SCREENSHOT_DIR)await account.screenshot({path:process.env.OVG_THEME_SCREENSHOT_DIR+'/account-'+mode+'.jpg',type:'jpeg',quality:85});
    if(mode==='light'){
      await account.getByLabel('Tương phản giao diện').selectOption('high');
      await expect.poll(()=>page.evaluate(()=>document.documentElement.dataset.ovgContrast)).toBe('high');
      const contrast=await account.evaluate(el=>{const p=document.createElement('i');el.appendChild(p);p.style.color='var(--ovg-ui-ink)';p.style.borderColor='var(--ovg-ui-line)';const s=getComputedStyle(p);const x=[s.color,s.borderTopColor];p.remove();return x});
      assert.equal(contrast[0],contrast[1]);
      await account.getByLabel('Tương phản giao diện').selectOption('normal');
      await account.getByLabel('Chuyển động giao diện').selectOption('reduce');
      await expect.poll(()=>page.evaluate(()=>document.documentElement.dataset.ovgMotion)).toBe('reduce');
      await account.getByLabel('Chuyển động giao diện').selectOption('system');
    }
    await accountAction.click();await expect(account).toHaveCount(0);
    console.log('ACCOUNT_PALETTE',mode,JSON.stringify(accountActual));
    await expect.poll(async()=>{const c=await paletteProbe();return c.scheme}).toBe(mode);
    const c=await paletteProbe();colors.push(c);console.log('WORKBENCH_PALETTE',mode,JSON.stringify(c));
    for(const key of ['header','ribbon','toolbar','layerToolbar','dockTitle','dockTabs','status'])assert.equal(c.actual[key]?.bg,c.chrome,mode+' chrome mismatch: '+key);
    for(const key of ['tree','browser'])assert.equal(c.actual[key]?.bg,c.surface,mode+' surface mismatch: '+key);
    assert.equal(c.actual.activeLayer?.bg,c.selected,mode+' layer selection mismatch');
    const browserDock=page.locator('.qgis-dock .qgis-browser').first();
    const browserEdge=await browserDock.evaluate(el=>{const s=getComputedStyle(el);const p=document.createElement('i');el.appendChild(p);p.style.backgroundColor='var(--ovg-ui-line)';const line=getComputedStyle(p).backgroundColor;p.remove();return {border:s.borderBottomColor,line};});
    assert.equal(browserEdge.border,browserEdge.line,mode+' Browser/Layers divider must be neutral');
    const splitter=browserDock.getByRole('separator',{name:'Chiều cao Trình duyệt'});
    // Keyboard modality is required for :focus-visible; programmatic focus
    // after a pointer click is intentionally not a keyboard focus indicator.
    await page.keyboard.press('Tab');await splitter.focus();
    await expect(splitter).toBeFocused();
    assert.ok(await splitter.evaluate(e=>e.matches(':focus-visible')));
    assert.equal(await splitter.evaluate(e=>getComputedStyle(e).backgroundColor),c.selected,mode+' splitter focus color');
    await canvas.focus();
    const marketButton=compactHeader.getByRole('button',{name:'Chợ ứng dụng',exact:true});
    await marketButton.click();
    const market=page.getByRole('dialog',{name:'Chợ ứng dụng',exact:true});
    await expect(market).toBeVisible();
    await expect(market).toHaveClass(/ovg-workbench-window/);
    await expect(market.locator('.ovg-plugin-list button[aria-pressed=true]')).toBeVisible();
    const marketColors=await market.evaluate(el=>{
      const bg=s=>getComputedStyle(el.querySelector(s)).backgroundColor;
      return {surface:getComputedStyle(el).backgroundColor,title:bg('header'),body:bg('.live-modal-body'),mode:bg('.ovg-market-view button[aria-pressed=true]'),category:bg('.ovg-market-cats button[aria-selected=true]'),app:bg('.ovg-plugin-list button[aria-pressed=true]'),detail:bg('.ovg-plugin-details')};
    });
    console.log('WORKBENCH_MARKET',mode,JSON.stringify(marketColors));
    for(const k of ['surface','body','detail'])assert.equal(marketColors[k],c.surface,mode+' marketplace '+k);
    assert.equal(marketColors.title,c.chrome,mode+' window header');
    for(const k of ['mode','category','app'])assert.equal(marketColors[k],c.selected,mode+' marketplace selected '+k);
    await market.getByRole('button',{name:'Thẻ',exact:true}).click();
    await expect(market.locator('.ovg-market-grid .ovg-app').first()).toBeVisible();
    await market.getByRole('button',{name:'Danh sách',exact:true}).click();
    await expect(market.getByRole('group',{name:'Danh sách plugin'})).toBeVisible();
    await market.getByRole('button',{name:'Đóng',exact:true}).click();
    await expect(market).toHaveCount(0);

    const statusColors=await page.locator('.qgis-status-controls').evaluate(el=>[...el.querySelectorAll('input:not([type=checkbox]),button')].filter(e=>e.getClientRects().length).map(e=>({bg:getComputedStyle(e).backgroundColor,tag:e.tagName})));
    assert.ok(statusColors.length>0);
    for(const x of statusColors)assert.equal(x.bg,c.surface,mode+' status control '+x.tag);

    assert.equal(await mapBefore.evaluate(el=>el===document.querySelector('.maplibregl-canvas')),true,'Theme must not recreate map');
    await attrs.click();await expect(attrs).toHaveAttribute("aria-pressed",beforeTable==="true"?"false":"true");
    if(beforeTable!=="true"){
      await expect(page.locator('.qgis-table')).toBeVisible();
      const tableColors=await page.locator('.qgis-table').evaluate(el=>({panel:getComputedStyle(el).backgroundColor,header:getComputedStyle(el.querySelector('th')).backgroundColor}));
      assert.equal(tableColors.panel,c.surface,mode+' table panel');assert.equal(tableColors.header,c.chrome,mode+' table header');
    }
    await attrs.click();await expect(attrs).toHaveAttribute("aria-pressed",beforeTable);
    if(process.env.OVG_THEME_SCREENSHOT_DIR)await page.screenshot({path:process.env.OVG_THEME_SCREENSHOT_DIR+'/workbench-'+mode+'.jpg',type:'jpeg',quality:85});
  }
  assert.notEqual(colors[0].chrome,colors[1].chrome);assert.notEqual(colors[0].surface,colors[1].surface);
  assert.deepEqual(colors[0].symbols,colors[1].symbols);
  await accountAction.click();await page.getByRole('region',{name:'Tài khoản',exact:true}).getByLabel('Giao diện sáng tối').selectOption(initialTheme);await accountAction.click();
  console.log('PASS semantic light/dark Workbench chrome, tables and unchanged map symbols/renderer');


  // Refactoring Workbench ownership must not replace actual GIS tools with
  // panel launchers, remove arguments, or lose the old layer creation form.
  await focusCommandLine();await command.fill("DIST 106.7,10.8 106.701,10.8");await command.press("Enter");
  await page.locator(".core-sketch").waitFor();
  await page.keyboard.press("Escape");await page.locator(".core-sketch").waitFor({state:"detached"});
  await focusCommandLine();await command.fill("NEWLAYER");await command.press("Enter");
  const createLayer=page.getByRole("dialog",{name:"Tạo lớp rỗng",exact:true});await createLayer.waitFor();
  await createLayer.getByLabel("Tên lớp").fill("Không lưu");await page.keyboard.press("Escape");
  await createLayer.waitFor({state:"detached"});
  console.log("PASS old measurement command with arguments and layer creation form");

  const menuTrigger=page.locator(".core-ribbon").getByRole("button",{name:"Lớp",exact:true});await menuTrigger.click();
  const menu=page.getByRole("region",{name:"Menu Lớp",exact:true});await menu.waitFor();
  await page.waitForFunction(()=>!!document.activeElement?.closest(".core-ribbon-menu-fixed"));
  await page.keyboard.press("ArrowDown");
  assert.ok(await menu.locator(".core-menu-items button:focus").count());
  await page.keyboard.press("Escape");await menu.waitFor({state:"detached"});
  assert.equal(await menuTrigger.evaluate(e=>document.activeElement===e),true);
  const grip=page.getByRole("button",{name:"Di chuyển bộ công cụ Điều hướng",exact:true});
  await grip.focus();await grip.press("ArrowDown");
  await page.locator('[data-tool-slot="dock:1"] [data-toolgroup="map"]').waitFor();
  await page.waitForFunction(()=>document.activeElement?.closest('[data-toolgroup="map"]')!==null);
  await grip.press("Enter");await page.locator('.qgis-floating-palette [data-toolgroup="map"]').waitFor();
  await page.waitForFunction(()=>document.activeElement?.closest('[data-toolgroup="map"]')!==null);
  await grip.press("Enter");await page.locator('[data-tool-slot="dock:0"] [data-toolgroup="map"]').waitFor();
  await page.getByRole("button",{name:"Khôi phục thanh công cụ"}).click();
  const status=page.getByRole("button",{name:"Xem hiệu năng GIS"});
  await status.focus();await status.press("Enter");
  const perf=page.getByRole("dialog",{name:"Hiệu năng GIS · phiên hiện tại"});await perf.waitFor();
  await page.waitForFunction(()=>document.activeElement?.closest('[aria-label="Hiệu năng GIS · phiên hiện tại"]')!==null);
  // GIS performance is a modeless diagnostics window (surface contract, Wave 10): it takes focus when it
  // opens but does not trap it, so the menu and map stay reachable; Escape from inside closes it.
  assert.equal(await perf.getAttribute("aria-modal"),"false");
  await menuTrigger.evaluate(e=>e.focus());
  assert.ok(await menuTrigger.evaluate(e=>document.activeElement===e),"a modeless window must not pull focus back");
  const tabbable=perf.locator('button:not([disabled]):visible,a[href]:visible,input:not([disabled]):not([type=hidden]):visible,select:not([disabled]):visible,textarea:not([disabled]):visible,[tabindex]:not([tabindex="-1"]):visible');
  const firstControl=tabbable.first();assert.ok(await firstControl.count()>0);
  await firstControl.focus();await page.keyboard.press("Escape");await perf.waitFor({state:"detached"});
  await page.waitForFunction(()=>document.activeElement?.getAttribute("aria-label")==="Xem hiệu năng GIS");
  const sizes=[];
  for(const width of [1280,1440,1920,768,390,1280]){
   const start=performance.now();await page.setViewportSize({width,height:width===390?844:850});
   await page.waitForFunction(()=>{const c=document.querySelector(".maplibregl-canvas"),p=c?.closest(".maplibregl-map");if(!c||!p)return false;const r=c.getBoundingClientRect();return r.width>=100&&r.height>=100&&Math.abs(r.width-p.clientWidth)<2&&Math.abs(r.height-p.clientHeight)<2&&r.left>=-2&&Math.abs(r.right-innerWidth)<=2});
   const rect=await canvas.boundingBox();sizes.push({viewport:width,canvas:[Math.round(rect.width),Math.round(rect.height)],settle_ms:Math.round(performance.now()-start)});console.log("RESIZE",JSON.stringify(sizes.at(-1)));
  }
  console.log("SHELL_RESIZE "+JSON.stringify(sizes));
  await page.reload({waitUntil:"domcontentloaded",timeout:45000});await first.waitFor({timeout:45000});await canvas.waitFor();await page.waitForTimeout(400);
  assert.equal((await camera()).zoom,14);assert.equal((await camera()).bearing,20);assert.equal((await camera()).pitch,30);
  console.log("PASS shell camera resume beats default view, ribbon and toolbar keyboard, modal focus, responsive canvas resize");
  const shared=page.locator(".ovg-shared-tools");await shared.waitFor();
  await shared.evaluate(el=>el.dataset.qaIdentity="same");
  const modes=page.getByRole("navigation",{name:"Phân hệ nghiệp vụ"});
  await modes.getByRole("button",{name:"CAD",exact:true}).click();
  await page.getByRole("heading",{name:"Kho bản vẽ CAD của dự án"}).waitFor();
  assert.equal(await shared.getAttribute("data-qa-identity"),"same");
  await modes.getByRole("button",{name:"GIS",exact:true}).click();await canvas.waitFor();
  assert.equal(await shared.getAttribute("data-qa-identity"),"same");
  console.log("PASS synthetic shared header survives GIS/CAD mode switching");

 }else if(process.env.OVG_TOPOLOGY_ONLY==="1"){
  await first.click();
  const invoke=async(alias)=>{await focusCommandLine();const command=page.getByRole("textbox",{name:"Dòng lệnh GIS"});await command.fill(alias);await command.press("Enter")};
  await invoke("TOPOLOGY");
  const topo=page.getByRole("dialog",{name:"Topology · kiểm tra chất lượng"});await topo.waitFor();
  await topo.getByRole("button",{name:"Chạy kiểm tra"}).click();
  await topo.getByText("Chưa thể kết luận sạch lỗi").waitFor();
  await topo.getByText(/0\/1 đối tượng có hình học đã quét · 1 bỏ qua/).waitFor();
  await topo.getByRole("button",{name:"Đóng công cụ",exact:true}).click();
  const props=page.getByRole("dialog",{name:/Thuộc tính lớp/});
  async function editRules(){
   await invoke("LAYER");await props.waitFor();
   await props.getByRole("tab",{name:"Ký hiệu",exact:true}).click();
   await props.getByLabel("Kiểu ký hiệu").selectOption("rules");
   await props.getByRole("button",{name:"＋ Thêm quy tắc",exact:true}).click();
   await props.getByLabel("Tên quy tắc 1").fill("Cao hơn 20");
   await props.getByLabel("Điều kiện quy tắc 1").selectOption("gt");
   await props.getByLabel("Giá trị quy tắc 1").fill("20");
   await props.getByText("Quy tắc 1 · 1 đối tượng đã tải").waitFor();
   await props.getByLabel(/Xem trước màu ký hiệu trên bản đồ/).check();
   await props.getByRole("button",{name:"Xuất QML (QGIS)"}).waitFor();
   assert.equal(await props.getByRole("button",{name:"Xuất QML (QGIS)"}).isEnabled(),false);
  }
  const savedView=()=>page.evaluate(()=>JSON.parse(localStorage.getItem("ovg-workspace:v1:fixture:fixture-org:fixture-project")??"{}").layerViews?.layer1?.renderer??"default");
  await editRules();await page.waitForTimeout(400);assert.notEqual(await savedView(),"rules");
  await props.getByRole("button",{name:"Hủy",exact:true}).click();await props.waitFor({state:"detached"});assert.notEqual(await savedView(),"rules");
  await editRules();await props.getByRole("button",{name:"Áp dụng kiểu trên bản đồ"}).click();await props.waitFor({state:"detached"});
  assert.equal(await savedView(),"rules");
  await page.getByRole("button",{name:"Mở ký hiệu Buildings"}).click();
  await page.getByLabel("Hiển thị nhóm Cao hơn 20").waitFor();
  console.log("PASS synthetic topology skipped-count review and rule styling preview/cancel/apply/legend");
 }else if(process.env.OVG_RASTER_ONLY==="1"){
  await page.getByRole("button",{name:"Chi tiết raster QA DEM"}).click();
  await page.getByText(/NoData 1/).waitFor();
  await page.getByLabel("Nội suy QA DEM").selectOption("linear");
  assert.equal(await page.getByLabel("Nội suy QA DEM").inputValue(),"linear");
  await page.getByLabel("Hiển thị raster QA DEM").uncheck();
  await page.reload();await page.getByRole("button",{name:"Chi tiết raster QA DEM"}).click();
  assert.equal(await page.getByLabel("Nội suy QA DEM").inputValue(),"linear");
  assert.equal(await page.getByLabel("Hiển thị raster QA DEM").isChecked(),false);
  await page.getByRole("button",{name:"Đặt lại hiển thị"}).click();
  assert.equal(await page.getByLabel("Nội suy QA DEM").inputValue(),"nearest");
  await focusCommandLine();const command=page.getByRole("textbox",{name:"Dòng lệnh GIS"});await command.fill("NDVI");await command.press("Enter");
  const panel=page.getByRole("dialog",{name:"Phân tích Raster"});await panel.waitFor();
  await panel.getByLabel("Nguồn A").selectOption(raster.id);
  const save=panel.getByRole("button",{name:/Lưu thành layer dự án/});
  assert.equal(await save.isEnabled(),false);
  await panel.getByLabel("Band B").fill("1");assert.equal(await save.isEnabled(),true);
  await save.click();await panel.getByRole("alert").filter({hasText:"Chưa xác minh kết quả lưu"}).waitFor();
  assert.equal(await save.isEnabled(),false);assert.equal(rasterPosts,1);
  await panel.getByRole("button",{name:"Đóng phân tích raster"}).click();
  console.log("PASS raster metadata and display persistence, same-source band guard, ambiguous save blocked");
 }else{

 await page.locator(".qgis-crs").click();
 const crs=page.getByRole("dialog",{name:"Hệ tọa độ hiển thị"});await crs.waitFor();
 await crs.getByRole("option",{name:/WGS 84 \/ UTM múi 48N/}).first().click();
 await crs.getByRole("button",{name:"OK",exact:true}).click();
 assert.equal(await page.getByLabel("Tọa độ hiển thị · chỉ đọc",{exact:true}).getAttribute("readonly"),"");
 await page.locator(".qgis-crs").click();await crs.getByRole("option",{name:/WGS 84 \(kinh độ, vĩ độ\)/}).first().click();await crs.getByRole("button",{name:"OK",exact:true}).click();
 console.log("PASS synthetic Chromium: display CRS cannot be mistaken for coordinate input");

 await first.click();await first.press("ArrowDown");assert.equal(await second.evaluate(e=>e===document.activeElement),true);
 await second.press("Shift+ArrowUp");assert.equal(await page.locator('[data-layer-id][aria-selected="true"]').count(),2);
 await first.press("Shift+F10");const menu=page.getByRole("menu").filter({hasText:"Phóng tới lớp"});await menu.waitFor();
 assert.equal(await menu.getByRole("menuitem").first().evaluate(e=>e===document.activeElement),true);
 await page.keyboard.press("ArrowDown");assert.equal(await menu.getByRole("menuitem").nth(1).evaluate(e=>e===document.activeElement),true);
 await page.keyboard.press("Escape");await menu.waitFor({state:"detached"});assert.equal(await first.evaluate(e=>e===document.activeElement),true);
 await checkPaletteShortcut();await focusCommandLine();const command=page.getByRole("textbox",{name:"Dòng lệnh GIS"});assert.equal(await command.evaluate(e=>e===document.activeElement),true);
 await command.fill("a");await command.press("Space");assert.equal(await command.inputValue(),"a ");
 assert.equal(await page.evaluate(()=>document.body.dataset.ovgSpacePan??""),"");
 await command.fill("layer: Second layer");await command.press("Enter");
 const locator=page.getByRole("dialog",{name:"Kết quả tra cứu"});await locator.waitFor();
 await locator.getByRole("button",{name:"Second layer · Lớp · Máy chủ",exact:true}).click();await locator.waitFor({state:"detached"});
 assert.ok(await second.evaluate(e=>e.closest("[data-layer-id]").classList.contains("active")));
 locatorUnavailable=true;
 await focusCommandLine();await command.fill("layer: Second layer");await command.press("Enter");
 await expect(locator.getByRole("status")).toHaveText("Đang hiển thị kết quả từ dữ liệu đã tải trong dự án.");
 await locator.getByRole("button",{name:"Second layer · Lớp đã tải",exact:true}).click();await locator.waitFor({state:"detached"});
 await focusCommandLine();await command.fill("xy: 106.5, 10.6");await command.press("Enter");
 await locator.getByRole("button",{name:/106.5, 10.6 · EPSG:4326/}).click();await locator.waitFor({state:"detached"});
 await focusCommandLine();await command.fill("xy: 10.6,106.5");await command.press("Enter");
 await locator.getByText(/Tọa độ ngoài phạm vi/).waitFor();assert.equal(await locator.locator(".live-search-result").count(),0);
 await locator.getByRole("button",{name:"Đóng",exact:true}).click();
 console.log("PASS synthetic Chromium: scoped layer locator and explicit XY validation");
 await focusCommandLine();await command.fill("LAYER");await command.press("Enter");
 const properties=page.getByRole("dialog",{name:/Thuộc tính lớp/});await properties.waitFor();
 await properties.getByRole("tab",{name:"Nhãn",exact:true}).click();
 await properties.getByLabel("Kiểu nhãn",{exact:true}).selectOption("expression");
 const expression=properties.getByLabel("Biểu thức nhãn",{exact:true});
 await expression.fill("{missing|upper}");await properties.getByText("Trường không tồn tại: missing",{exact:true}).waitFor();
 const apply=properties.getByRole("button",{name:"Áp dụng kiểu trên bản đồ"});assert.equal(await apply.isEnabled(),false);
 await expression.fill("{height_m|round:1}");assert.equal(await apply.isEnabled(),true);
 await properties.getByRole("button",{name:"Hủy",exact:true}).click();await properties.waitFor({state:"detached"});
 console.log("PASS synthetic Chromium: expression validation and cancel");
 await focusCommandLine();await command.fill("ATTR");await command.press("Enter");
 const table=page.locator("section.qgis-table");await table.waitFor();
 await table.getByLabel("Lớp của bảng thuộc tính").selectOption("layer1");
 const dataRow=table.locator("tbody tr").first();await dataRow.click();
 assert.ok(await dataRow.getByRole("checkbox").isChecked());
 await dataRow.getByRole("checkbox").uncheck();assert.equal(await dataRow.evaluate(e=>e.classList.contains("selected")),false);
 await table.getByRole("button",{name:"Cột",exact:true}).click();
 const columnPicker=table.locator(".attribute-column-picker");await columnPicker.getByLabel("height_m",{exact:true}).uncheck();
 assert.equal(await table.getByRole("columnheader",{name:"height_m",exact:true}).count(),0);
 await table.getByRole("button",{name:"Đóng bảng thuộc tính",exact:true}).click();
 await focusCommandLine();await command.fill("ATTR");await command.press("Enter");await table.waitFor();
 await table.getByLabel("Lớp của bảng thuộc tính").selectOption("layer1");
 assert.equal(await table.getByRole("columnheader",{name:"height_m",exact:true}).count(),0);
 console.log("PASS synthetic Chromium: table selection and persisted column preference");
 await table.getByRole("button",{name:"Cột",exact:true}).click();
 await table.getByRole("button",{name:"Hiện tất cả cột",exact:true}).click();
 await table.getByRole("button",{name:"height_m",exact:true}).click();
 assert.equal(await table.getByRole("columnheader").filter({hasText:"height_m"}).getAttribute("aria-sort"),"ascending");
 await table.getByRole("columnheader").filter({hasText:"height_m"}).getByRole("button",{name:/^height_m(?:\s+[↑↓])?$/}).click();
 assert.equal(await table.getByRole("columnheader").filter({hasText:"height_m"}).getAttribute("aria-sort"),"descending");
 const sortedRow=table.getByRole("row").filter({has:page.getByRole("cell",{name:"building",exact:true})});
 await sortedRow.click();
 await expect(sortedRow).toHaveClass(/\bselected\b/);
 await table.getByRole("button",{name:"Biểu mẫu",exact:true}).click();
 await expect(columnPicker).toHaveCount(0);
 await table.getByLabel("Thông tin đối tượng",{exact:true}).waitFor();
 await table.getByText(/chỉ đọc/).waitFor();
 await table.getByRole("button",{name:"Bảng",exact:true}).click();
 await table.locator("tbody tr").first().waitFor();
 console.log("PASS synthetic Chromium: sortable typed headers and read-only feature form");
 await table.getByRole("button",{name:"Cột",exact:true}).click();
 await expect(columnPicker).toBeVisible();
 await table.getByRole("button",{name:"Truy vấn máy chủ",exact:true}).click();
 await table.getByRole("button",{name:"Chạy truy vấn",exact:true}).click();
 await table.getByText("Thiếu hình học",{exact:true}).waitFor();
 assert.equal(await table.getByRole("button",{name:"missing",exact:true}).isEnabled(),false);
 assert.equal(await table.getByRole("button",{name:"building",exact:true}).isEnabled(),true);
 await table.getByRole("button",{name:"Truy vấn máy chủ",exact:true}).click();
 await expect(columnPicker).toHaveCount(0);
 console.log("PASS synthetic Chromium: attribute-only result includes absent geometry");

 await table.locator("tbody tr").first().click();
 await focusCommandLine();await command.fill("ATTR_EDIT");await command.press("Enter");
 const editor=page.getByRole("dialog",{name:"Sửa thuộc tính đối tượng"});await editor.waitFor();
 const value=editor.getByLabel("Giá trị mới",{exact:true});assert.equal(await value.inputValue(),"25");
 await value.fill("2147483648");await editor.getByRole("checkbox",{name:/Tôi xác nhận/}).check();
 assert.equal(await editor.getByRole("button",{name:"Lưu changeset"}).isEnabled(),false);
 await value.fill("30");await editor.getByRole("checkbox",{name:/Tôi xác nhận/}).check();await editor.getByRole("button",{name:"Lưu changeset"}).click();
 await editor.getByRole("button",{name:"Thử lại lưu"}).waitFor();assert.equal(await value.isEnabled(),false);
 await editor.getByRole("button",{name:"Thử lại lưu"}).click();await editor.waitFor({state:"detached"});
 assert.equal(edits.length,2);assert.deepEqual(edits[0],edits[1]);assert.equal(edits[0].operations[0].properties.height_m,30);
 console.log("PASS synthetic Chromium: typed attribute edit and identical idempotent retry");
 await table.getByRole("button",{name:"Đóng bảng thuộc tính",exact:true}).click();
 await focusCommandLine();await command.fill("POLYGON 106.66,10.76 106.662,10.76 106.662,10.762 106.66,10.76");await command.press("Enter");
 await page.locator(".core-sketch").waitFor();await command.press("Enter");
 const create=page.getByRole("dialog",{name:"Tạo đối tượng GIS"});await create.waitFor();
 await create.getByLabel("NULL Height",{exact:true}).uncheck();
 await create.getByLabel("Height",{exact:true}).fill("2147483648");
 assert.equal(await create.getByRole("button",{name:"Lưu đối tượng",exact:true}).isEnabled(),false);
 await create.getByLabel("Height",{exact:true}).fill("32");
 await create.getByRole("button",{name:"Lưu đối tượng",exact:true}).click();
 await create.getByRole("button",{name:"Thử lại lưu",exact:true}).waitFor();
 assert.equal(await create.getByLabel("Height",{exact:true}).isEnabled(),false);
 await create.getByRole("button",{name:"Thử lại lưu",exact:true}).click();try{await create.waitFor({state:"detached"})}catch(e){console.error("CREATE DEBUG",edits.slice(2),await create.innerText(),await page.locator("body").innerText().then(t=>t.slice(-2000)));throw e}
 assert.equal(edits.length,4);assert.deepEqual(edits[2],edits[3]);assert.equal(edits[2].operations[0].properties.height_m,32);
 assert.equal(edits[2].operations[0].geometry.coordinates[0].length,4);
 console.log("PASS synthetic Chromium: explicit closed polygon, typed values and immutable create retry");

 await focusCommandLine();await command.fill("WORKSPACE");await command.press("Enter");
 const workspace=page.getByRole("dialog",{name:"Tùy chỉnh workspace"});await workspace.waitFor();
 await workspace.getByLabel("Phạm vi snapping").selectOption("selected");
 await workspace.getByRole("checkbox",{name:"Buildings",exact:true}).check();
 await workspace.getByRole("button",{name:"Xong",exact:true}).click();
 await focusCommandLine();await command.fill("WORKSPACE");await command.press("Enter");
 await workspace.waitFor();assert.equal(await workspace.getByLabel("Phạm vi snapping").inputValue(),"selected");
 assert.equal(await workspace.getByRole("checkbox",{name:"Buildings",exact:true}).isChecked(),true);
 await workspace.getByRole("button",{name:"Xong",exact:true}).click();
 console.log("PASS synthetic Chromium: snapping layer scope persistence");
 await focusCommandLine();await command.fill("DIST 106.5,10.5");await command.press("Enter");
 const sketch=page.locator(".core-sketch");await sketch.waitFor();
 await sketch.getByText("Khóa khoảng cách / phương vị",{exact:true}).click();
 await sketch.getByLabel("Khóa khoảng cách (m)",{exact:true}).fill("100");
 await sketch.getByLabel("Khóa phương vị (°)",{exact:true}).fill("90");
 await sketch.getByRole("button",{name:"Thêm đỉnh theo khóa",exact:true}).click();
 await sketch.getByText(/Phương vị cạnh cuối: 90.00°/).waitFor();
 assert.match(await sketch.locator(".core-sketch-measure").innerText(),/100/);
 await sketch.getByRole("button",{name:"Hủy vẽ",exact:true}).click();
 await sketch.waitFor({state:"detached"});
 console.log("PASS synthetic Chromium: exact spherical segment constraints");
 await focusCommandLine();await command.fill("BUFFER");await command.press("Enter");
 const processing=page.getByTestId("processing-workbench");await processing.waitFor();
 const inputLayer=processing.getByLabel("Lớp đầu vào",{exact:true});
 await inputLayer.selectOption("layer1");
 await processing.getByRole("button",{name:"Chạy tác vụ",exact:true}).click();
 await processing.getByRole("button",{name:"Xác minh / gửi lại tác vụ",exact:true}).waitFor();
 await page.getByRole("button",{name:"Đóng công cụ GIS",exact:true}).click();
 await processing.waitFor({state:"detached"});
 await focusCommandLine();await command.fill("BUFFER");await command.press("Enter");
 await processing.waitFor();
 await processing.getByRole("button",{name:"Xác minh / gửi lại tác vụ",exact:true}).click();
 await processing.getByText(/ID job-test/).waitFor();
 assert.equal(processingRequests.length,2);assert.deepEqual(processingRequests[0],processingRequests[1]);
 await page.getByRole("button",{name:"Đóng công cụ GIS",exact:true}).click();
 console.log("PASS synthetic Chromium: processing request survives workbench close with exact operation ID");
 await focusCommandLine();await command.fill("BUFFER");await command.press("Enter");await processing.waitFor();
 await processing.getByLabel("Lớp đầu vào",{exact:true}).selectOption("layer1");
 await processing.getByLabel("Tên lớp kết quả mới",{exact:true}).fill("Batch A");
 await processing.getByRole("button",{name:"Thêm vào batch",exact:true}).click();
 await processing.getByLabel("Tên lớp kết quả mới",{exact:true}).fill("Batch B");
 await processing.getByRole("button",{name:"Thêm vào batch",exact:true}).click();
 const batchPanel=processing.getByRole("region",{name:"Batch Processing"});await batchPanel.getByText("Batch B",{exact:true}).waitFor();
 await batchPanel.getByRole("button",{name:"Chạy batch",exact:true}).click();
 await batchPanel.getByRole("button",{name:"Xác minh / tiếp tục batch",exact:true}).waitFor();
 await batchPanel.getByText(/503/).waitFor();
 assert.equal(processingRequests.length,4);
 await page.getByRole("button",{name:"Đóng công cụ GIS",exact:true}).click();await processing.waitFor({state:"detached"});
 await focusCommandLine();await command.fill("BUFFER");await command.press("Enter");await processing.waitFor();
 await batchPanel.getByRole("button",{name:"Xác minh / tiếp tục batch",exact:true}).click();
 await batchPanel.getByText(/job-batch-5/).waitFor();
 assert.equal(processingRequests.length,5);assert.deepEqual(processingRequests[3],processingRequests[4]);assert.notEqual(processingRequests[2].operation_id,processingRequests[3].operation_id);
 await page.getByRole("button",{name:"Đóng công cụ GIS",exact:true}).click();
 console.log("PASS synthetic Chromium: batch row recovery without replaying received jobs");
 await verifyTileSelection();
 await second.click();
 await focusCommandLine();await command.fill("EXPORT");await command.press("Enter");
 const xp=page.getByRole("dialog",{name:"Xuất dữ liệu"});await xp.waitFor();
 await xp.getByRole("radio",{name:"Toàn bộ lớp",exact:true}).click();
 await xp.getByRole("radio",{name:/Excel \/ CSV/}).click();
 await xp.getByText(/Lớp chưa nạp đầy đủ/).waitFor();
 assert.equal(await xp.getByRole("button",{name:/⬇ Xuất/}).isEnabled(),false);
 await xp.getByRole("radio",{name:/GeoJSON/}).click();
 const [download]=await Promise.all([page.waitForEvent("download"),xp.getByRole("button",{name:/⬇ Xuất/}).click()]);
 assert.ok(download.suggestedFilename().endsWith(".geojson"));
 await xp.getByText(/Đã tải 1 tệp/).waitFor();
 await xp.getByRole("button",{name:"Đóng",exact:true}).last().click();
 console.log("PASS synthetic Chromium: incomplete whole-layer CSV blocked, server GeoJSON checksum verified");

 await focusCommandLine();await command.fill("MODELER");await command.press("Enter");
 // The Dockview group region shares the panel title but holds only its tab; the content landmark carries the heading.
 const modeler=page.getByRole("region",{name:"Processing Modeler"}).filter({has:page.getByRole("heading",{name:"Processing Modeler"})});await modeler.waitFor();
 await modeler.getByRole("button",{name:/Buffer · Vùng đệm/}).waitFor();
 assert.equal(await modeler.getByRole("button",{name:/Dissolve · Gộp vùng/}).count(),0);
 await modeler.getByRole("button",{name:/Buffer · Vùng đệm/}).click();
 await modeler.getByText(/Chọn đầu vào A của Buffer/).waitFor();
 assert.equal(await modeler.getByRole("button",{name:/Chạy mô hình/}).isEnabled(),false);
 console.log("PASS synthetic Chromium: modeler registry and explicit input validation");







 }
 assert.equal(errors.length,0,errors.join("\n"));
 console.log("PASS Chromium workspace without page errors");
}finally{await browser.close();server?.httpServer.close();server?.httpServer.closeAllConnections?.();server?.httpServer.unref()}
