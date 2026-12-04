// Run after building apps/frontend. All requests are handled locally, including writes.
import assert from "node:assert/strict";
import {readFile} from "node:fs/promises";
import {chromium,expect} from "@playwright/test";
import {verifyMapTools} from "../src/features/gis/map-tools/map-tools.browser.mjs";
import {verifyGeometryTools,verifyBulkAttributes} from "../src/features/gis/geometry-tools.browser.mjs";
import {exerciseSpatialParity} from "../src/features/processing/spatial-parity.browser.mjs";
import {verifyProjectBridges} from "./platform-parity.browser.mjs";

const org="00000000-0000-4000-8000-000000000001", pid="00000000-0000-4000-8000-000000000002";
const actor="tester", origin="https://workbench.test";
const orgPath="/api/v1/organizations/"+org, root=orgPath+"/projects/"+pid;
const scope={organization_id:org,project_id:pid}, crs={authority:"EPSG",code:4326};
const source={...scope,id:"source",name:"Roads",lifecycle:"active",validation_state:"ready",stored_crs:crs,
  schema:{geometry_family:"LineString",fields:[{field_id:"observed",name:"Observed",type:"timestamp",nullable:true},
    {field_id:"amount",name:"Amount",type:"integer",nullable:true}]},schema_revision:"s1",content_revision:"c1",catalog_revision:1,feature_count_state:"known",feature_count:3};
const layer={...scope,id:"roads",name:"Roads",source_id:source.id,source,lifecycle:"active",layer_revision:1,
  capabilities:["metadata_read","render","feature_read","style","edit","query","export"].map(name=>({name,available:true,actor_authorized:true,technical_supported:true}))};
const viewpoint={longitude:106,latitude:16,zoom:15,bearing:0,pitch:0,crs:4326};
const map={...scope,map_id:"map1",configuration_revision:1,configuration:{basemap:"grid",default_viewpoint:viewpoint,
  layers:[{layer_id:layer.id,visible:true,style:{color:"#1971c2",width:4,radius:4,opacity:1}}]}};
const geometry=(id)=>({type:"LineString",coordinate_reference:crs,coordinates:id==="C" ? [[107,17],[107.001,17.001]] :
  [[106,16],[106.001,16.001],[106.002,id==="A"?16:16.002]]});
const feature=(id,withGeometry)=>({feature_id:id,geometry_state:"present",attributes:{observed:id==="B"?"2026-12-02T10:00:00Z":"2026-12-01T10:00:00Z",amount:2},geometry:withGeometry?geometry(id):null});
let allowExport=true, restricted=false;
const orphan={...source,id:"orphan",name:"Unused"};
const mapWrites=[], unexpectedWrites=[], errors=[];
async function api(route,url) {
  const path=url.pathname, method=route.request().method();
  const respond=json=>route.fulfill({json});
  if(method==="PATCH" && path===root+"/spatial/sources/orphan"){
    assert.equal(route.request().headers()["x-openvietgis-csrf"],"fixture");
    assert.deepEqual(route.request().postDataJSON(),{expected_revision:1,name:"New name"});
    orphan.name="New name";orphan.catalog_revision++;
    return respond({...scope,resource_type:"data_source",resource_id:"orphan",change_id:"change1",
      prior_revision:{catalog_revision:1},new_revision:{catalog_revision:2}});
  }
  if(method==="PUT" && path===root+"/map"){
    assert.equal(route.request().headers()["x-openvietgis-csrf"],"fixture");
    const input=route.request().postDataJSON();mapWrites.push(input);
    map.configuration_revision++;map.configuration.default_viewpoint=input.default_viewpoint.value ?? null;
    return respond({map_id:map.map_id,operation_id:input.operation_id,configuration_revision:map.configuration_revision});
  }
  if(method!=="GET"){unexpectedWrites.push([method,path]);return route.fulfill({status:403});}
  if(path===root+"/map/history"){
    const rev=url.searchParams.has("after_revision")?1:2;
    assert.equal(url.searchParams.get("limit"),"10");
    if(rev===1)assert.equal(url.searchParams.get("after_revision"),"2");
    return respond({items:[{map_id:"map1",operation_id:"op"+rev,configuration_revision:rev,prior_revision:rev-1,
      actor_display_snapshot:"Tester",created_at:"2026-12-03T10:00:00Z",after_configuration:map.configuration}],
      next_after_revision:rev===2?2:null});
  }
  if(path==="/api/v1/me")return respond({id:actor,status:"active",display_name:"Tester"});
  if(path==="/api/v1/auth/csrf")return respond({token:"fixture"});
  if(path==="/api/v1/me/organizations")return respond([{id:org,status:"active",name:"Test",role:"owner"}]);
  if(path===orgPath+"/projects")return respond([{id:pid,organization_id:org,status:"active",name:"Test map"}]);
  if(path===orgPath+"/effective-permissions")return respond({permissions:["project.read","project.edit"]});
  if(path===root+"/access/mine")return respond({restricted});
  if(path===root+"/map")return respond(map);
  if(path===root+"/spatial/sources")return respond({...scope,items:[source,orphan],next_after_id:null});
  if(path===root+"/layers")return respond({...scope,items:[layer],next_after_id:null});
  if(path===root+"/layers/roads")return respond({...layer,capabilities:layer.capabilities.filter(c=>allowExport||c.name!=="export")});
  if(path===root+"/editing/capabilities")return respond({lease_token:true,feature_revision_preconditions:true});
  if(path.startsWith(root+"/layers/roads/features")){
    const withGeometry=url.searchParams.get("include_geometry")==="true";
    const context={...scope,layer_id:"roads",source_id:source.id,content_revision:"c1",schema_revision:"s1",
      geometry_included:withGeometry,response_crs:withGeometry?crs:null};
    if(path.endsWith("/features")){
      if(withGeometry && Number(url.searchParams.get("limit"))===1000)return respond({context,items:["A","B","C"].map(id=>feature(id,true)),next_after_feature_id:null});
      const more=url.searchParams.get("after_feature_id")==="B";
      return respond({context,items:(more?["C"]:["A","B"]).map(fid=>feature(fid,withGeometry)),next_after_feature_id:more?null:"B"});
    }
    return respond({context,feature:feature(path.split("/").at(-1),withGeometry)});
  }
  return route.fulfill({status:404,json:{detail:"No fixture for this resource"}});
}
const browser=await chromium.launch({args:["--use-angle=swiftshader","--enable-unsafe-swiftshader","--disable-logging"]});
try {
  const page=await browser.newPage({viewport:{width:1500,height:880},locale:"vi-VN"});
  page.setDefaultTimeout(7000);
  page.on("pageerror",error=>errors.push(error.message));
  await page.addInitScript(({actor,org,pid})=>{
    for(const scope of [[actor,org,pid],[actor,null,null]])localStorage.setItem("ovg:basemap:v1:"+JSON.stringify(scope),"none");
  },{actor,org,pid});
  await page.route("**/*",async route=>{
    const url=new URL(route.request().url());
    if(url.origin!==origin)return route.abort();
    if(url.pathname.startsWith("/api/"))return api(route,url);
    const path=url.pathname.startsWith("/app/") || url.pathname==="/workbench"?"index.html":url.pathname.slice(1);
    const ext=path.split(".").at(-1);
    const mime={js:"text/javascript",mjs:"text/javascript",css:"text/css",html:"text/html",webp:"image/webp",svg:"image/svg+xml",wasm:"application/wasm"};
    try{return await route.fulfill({contentType:mime[ext]??"application/octet-stream",body:await readFile(new URL("../dist/"+path,import.meta.url))});}
    catch{return route.fulfill({status:404});}
  });
  await page.goto(origin+"/app/organizations/"+org+"/projects/"+pid+"/spatial");
  const canvas=page.locator(".desk-map-host canvas.maplibregl-canvas");
  await expect(canvas).toBeVisible();
  const mapTab=page.locator(".dv-tab").filter({has:page.locator(".ovg-workbench-tab-title").filter({hasText:/^Bản đồ$/})});
  await expect(mapTab).toBeHidden();
  await expect(page.locator(".dv-tab").filter({hasText:"Lớp dữ liệu"}).first()).toBeVisible();
  await expect(page.locator(".ovg-workbench-camera-control input").first()).toHaveValue("15.00");
  // QGIS layout regression: the outer columns span the root, bottom results
  // are restricted to the center column, irrespective of open order.
  const dockBounds=title=>page.locator(".dv-groupview").filter({has:page.locator(".ovg-workbench-tab-title").filter({hasText:new RegExp("^"+title+"$")})}).boundingBox();
  const layerToolbar=page.getByRole("toolbar",{name:"Công cụ lớp",exact:true});
  await expect(layerToolbar.getByRole("button")).toHaveCount(8);
  const initialMap=await canvas.boundingBox();
  const left=await dockBounds("Lớp dữ liệu"), browserLeft=await dockBounds("Trình duyệt nguồn");
  assert.ok(left.width>=300,`Layer dock too narrow: ${left.width}`);
  assert.ok(Math.abs(left.width-browserLeft.width)<=2);
  assert.ok(Math.abs(left.x-browserLeft.x)<=2);
  await page.locator('[data-layer-id="roads"] .qgis-layer-name').click();
  assert.equal((await canvas.boundingBox()).width,initialMap.width,"Selecting a layer must not open another dock");
  await layerToolbar.getByRole("button",{name:"Tạo nhóm cho lớp đang chọn",exact:true}).click();
  await page.getByRole("textbox",{name:"Tên nhóm lớp",exact:true}).fill("Transport");
  await page.getByRole("button",{name:"Tạo nhóm",exact:true}).click();
  await expect(page.locator('.desk-tree-group')).toContainText("Transport");
  await layerToolbar.getByRole("button",{name:"Thu gọn tất cả nhóm",exact:true}).click();
  await expect(page.locator('[data-layer-id="roads"]')).toHaveCount(0);
  await layerToolbar.getByRole("button",{name:"Mở rộng tất cả nhóm",exact:true}).click();
  await expect(page.locator('[data-layer-id="roads"]')).toBeVisible();
  await layerToolbar.getByRole("button",{name:"Ẩn lớp đang chọn khỏi bản đồ",exact:true}).click();
  await expect(page.locator('[data-layer-id="roads"] input[type="checkbox"]')).not.toBeChecked();
  await page.locator('[data-layer-id="roads"] input[type="checkbox"]').check();
  await layerToolbar.getByRole("button",{name:"Lọc cây lớp",exact:true}).click();
  await page.getByText("Lọc theo tên lớp",{exact:true}).click();
  await page.getByRole("textbox",{name:"Lọc lớp theo tên",exact:true}).fill("not found");
  await expect(page.locator('[data-layer-id="roads"]')).toHaveCount(0);
  await page.getByRole("textbox",{name:"Lọc lớp theo tên",exact:true}).fill("");
  await expect(page.locator('[data-layer-id="roads"]')).toBeVisible();
  const openDock=async kind=>{await page.getByRole("button",{name:/Thao tác lớp Roads|Layer actions.*Roads/i}).click();await page.getByText(kind==="bottom"?"Mở bảng thuộc tính":"Thuộc tính và ký hiệu",{exact:true}).last().click();};
  async function assertQgisGeometry(){
    await expect.poll(async()=>{const r=await dockBounds("Thuộc tính lớp"),b=await dockBounds("Bảng thuộc tính"),m=await canvas.boundingBox(),root=await page.locator('.ovg-workbench-body').boundingBox();return Math.max(Math.abs(r.y-root.y),Math.abs(r.height-root.height),Math.abs(b.x-m.x),Math.abs(b.width-m.width),Math.abs(b.y+b.height-(root.y+root.height)));}).toBeLessThanOrEqual(3);
  }
  for(const order of [["bottom","right"],["right","bottom"]]){
    for(const kind of order)await openDock(kind);
    await assertQgisGeometry();
    await page.getByRole("button",{name:"Đóng Thuộc tính lớp",exact:true}).click();
    await page.getByRole("button",{name:"Đóng Bảng thuộc tính",exact:true}).click();
  }
  // The fixture's write checks below start with the unchanged map, without the
  // unsaved toolbar edits or the test's custom persisted presentation.
  await page.evaluate(()=>{for(const k of Object.keys(localStorage))if(k.includes('gis-studio-v4-qgis'))localStorage.removeItem(k);});
  await page.reload();await expect(canvas).toBeVisible();
  await expect(page.locator(".ovg-workbench-camera-control input").first()).toHaveValue("15.00");
  console.log("QGIS layer toolbar and both dock opening orders passed.");
  const original=await canvas.elementHandle();
  const camera=page.locator(".ovg-workbench-camera-control").first();
  const coordinates=page.getByTitle(/Kinh độ, vĩ độ tại tâm bản đồ|Longitude, latitude at map center/);
  async function onMap(lng,lat) {
    const bounds=await canvas.boundingBox();
    const [centerLng,centerLat]=(await coordinates.locator("strong").innerText()).replaceAll(",",".").split(" · ").map(Number);
    const world=512*2**Number(await camera.locator("input").inputValue());
    const mercY=a=>Math.log(Math.tan(Math.PI/4+a*Math.PI/360));
    return {x:bounds.x+bounds.width/2+(lng-centerLng)*world/360,
      y:bounds.y+bounds.height/2-(mercY(lat)-mercY(centerLat))*world/(2*Math.PI)};
  }
  await canvas.focus();
  const box=await canvas.boundingBox();
  const x=box.x+box.width/2,y=box.y+box.height/2;
  await page.mouse.move(x,y);
  const before=await coordinates.innerText();
  await page.keyboard.down("Space");await page.mouse.move(x+50,y+30,{steps:5});await page.keyboard.up("Space");
  await expect(coordinates).not.toHaveText(before);
  assert.equal(await page.evaluate(()=>document.body.dataset.ovgSpacePan),undefined);
  await expect(camera).toBeVisible();
  await page.getByText(/Danh mục nguồn đã đăng ký|Registered source catalog/,{exact:true}).click();
  const catalog=page.locator(".desk-source-catalog");
  await catalog.getByRole("button",{name:/Tải danh mục nguồn|Load source catalog/}).click();
  await catalog.getByRole("combobox",{name:/^(Nguồn|Source)\b/u}).selectOption("orphan");
  await catalog.getByRole("textbox").fill("New name");
  await catalog.getByRole("button",{name:/Lưu tên nguồn|Save source name/}).click();
  await expect(catalog.getByRole("status")).toHaveText(/Đã đổi tên nguồn|Source renamed/);
  await catalog.getByRole("button",{name:/Tải danh mục nguồn|Load source catalog/}).click();
  await expect(catalog.getByRole("option",{name:"New name"})).toHaveCount(1);
  const openLayerMenu=async()=>page.getByRole("button",{name:/Thao tác lớp Roads|Layer actions.*Roads/i}).click();
  const ribbon=page.getByRole("toolbar",{name:"Thanh công cụ GIS 1",exact:true});
  const toolbar2=page.getByRole("toolbar",{name:"Thanh công cụ GIS 2",exact:true});
  await expect(ribbon).toBeVisible();await expect(toolbar2).toBeVisible();
  const distance=ribbon.getByRole("button",{name:"Đo khoảng cách",exact:true});
  await expect(distance).toBeEnabled();
  await expect(toolbar2.getByRole("button",{name:"Biên tập đối tượng",exact:true})).toBeEnabled();
  await expect(ribbon.getByRole("button",{name:"Lưu bản đồ",exact:true})).toBeDisabled();
  await page.locator('#desk-trigger-cad').click();
  await expect(page.locator('#desk-menu-cad').getByRole('button',{name:'Không gian CAD',exact:true})).toBeEnabled();
  await page.keyboard.press('Escape');
  await expect(page.locator('#desk-menu-cad')).toHaveCount(0);
  await page.locator('.ovg-toolbar-settings summary').click();
  const prefs=page.locator('.ovg-toolbar-settings-menu');
  await prefs.getByRole('checkbox',{name:'Đo đạc',exact:true}).uncheck();
  await expect(ribbon.locator('[data-toolbar-group="measure"]')).toHaveCount(0);
  await prefs.getByRole('checkbox',{name:'Đo đạc',exact:true}).check();
  await expect(distance).toBeVisible();
  await prefs.getByRole('button',{name:'Đưa lên Đo đạc',exact:true}).click();
  await expect.poll(()=>ribbon.locator('[data-toolbar-group]').evaluateAll(els=>els.map(e=>e.dataset.toolbarGroup))).toEqual(['project','views','navigation','measure','selection']);
  const savedPrefs=await page.evaluate(account=>JSON.parse(localStorage.getItem('ovg:workbench:toolbar:v1:'+account)),actor);
  assert.ok(savedPrefs.order.indexOf('measure')<savedPrefs.order.indexOf('selection'));
  await prefs.getByRole('button',{name:'Đặt lại toolbar',exact:true}).click();
  await page.locator('.ovg-toolbar-settings summary').click();
  const directWidth=(await canvas.boundingBox()).width;
  const toolDock=page.getByRole("button",{name:/Đóng Công cụ bản đồ|Close Map tools/});
  const editorDock=page.getByRole("button",{name:/Đóng Biên tập đối tượng|Close Feature editor/});
  const unchangedMap=async()=>{
    assert.equal((await canvas.boundingBox()).width,directWidth,"Direct action must not shrink map");
    assert.equal(await original.evaluate(el=>el===document.querySelector(".desk-map-host canvas")),true);
  };
  await distance.click();
  const toolPanel=page.getByRole("group",{name:"Công cụ bản đồ",exact:true});
  await expect(toolPanel).toBeVisible();
  await expect(page.locator('[data-map-hud="tools"]')).toBeVisible();
  await expect(toolDock).toHaveCount(0);
  await unchangedMap();
  await expect(distance).toHaveAttribute('aria-pressed','true');
  for(const [lng,lat] of [[106,16],[106.001,16.001]]){const p=await onMap(lng,lat);await page.mouse.click(p.x,p.y);}
  await expect(toolPanel.locator('output')).toContainText(/[\d,.]+ m$/);
  await ribbon.getByRole('button',{name:'Chọn đối tượng',exact:true}).click();
  await expect(distance).toHaveAttribute('aria-pressed','false');
  await expect(page.locator('[data-map-hud="tools"]')).toBeHidden();
  // Identify is also map-local, and selecting a feature never opens an editor.
  await ribbon.getByRole("button",{name:"Nhận dạng đối tượng",exact:true}).click();
  await expect(toolPanel).toBeVisible();
  await expect(toolDock).toHaveCount(0);
  await expect.poll(async()=>{const p=await onMap(106.0015,16.0015);await page.mouse.click(p.x,p.y);return toolPanel.getByRole("button",{name:"Roads · B",exact:true}).count();}).toBe(1);
  await toolPanel.getByRole("button",{name:"Roads · B",exact:true}).click();
  await expect(editorDock).toHaveCount(0);
  await unchangedMap();
  await ribbon.getByRole('button',{name:'Chọn đối tượng',exact:true}).click();
  await expect(page.locator('[data-map-hud="tools"]')).toBeHidden();
  const vertexAction=toolbar2.getByRole("button",{name:"Sửa đỉnh",exact:true});
  await expect(vertexAction).toBeEnabled();
  await vertexAction.click();
  const editorHud=page.locator('[data-map-hud="editor"]');
  await expect(editorHud).toBeVisible();
  await expect(editorHud.getByRole("group",{name:/Chỉnh đỉnh/})).toBeVisible();
  await expect(editorDock).toHaveCount(0);
  await unchangedMap();
  await editorHud.getByRole("button",{name:/Hủy bản nháp/}).click();
  await editorHud.getByRole("button",{name:"Ẩn công cụ biên tập",exact:true}).click();
  await expect(editorHud).toBeHidden();
  const clearSelection=ribbon.getByRole("button",{name:"Bỏ chọn đối tượng",exact:true});
  if(await clearSelection.isEnabled())await clearSelection.click();
  // Digitizing starts immediately on the same map and keeps form controls hidden
  // until the user finishes the sketch. No backend write before confirmation.
  await toolbar2.getByRole("button",{name:"Vẽ đường",exact:true}).click();
  await expect(editorHud).toBeVisible();
  await expect(editorHud.locator('.gis-hud-capture')).toBeVisible();
  await expect(editorDock).toHaveCount(0);
  await unchangedMap();
  for(const [lng,lat] of [[106,16],[106.001,16.001]]){const p=await onMap(lng,lat);await page.mouse.click(p.x,p.y);}
  await expect(editorHud.locator('.gis-hud-capture')).toContainText('2 đỉnh');
  await canvas.focus();await page.keyboard.press("Enter");
  await expect(editorHud.getByRole("button",{name:"Xác nhận ghi hình học",exact:true})).toBeVisible();
  await expect(editorDock).toHaveCount(0);
  await unchangedMap();
  // Moving the editor to an explicit dock must retain its unsaved coordinates.
  const sketchText=await editorHud.getByLabel(/Tọa độ LineString/).inputValue();
  await toolbar2.getByRole("button",{name:"Biên tập đối tượng",exact:true}).click();
  await expect(editorDock).toBeVisible();
  const dockEditor=page.locator('[data-tool-slot="editor-dock"]');
  await expect(dockEditor.getByLabel(/Tọa độ LineString/)).toHaveValue(sketchText);
  await dockEditor.getByLabel(/Tọa độ LineString/).fill("");
  await dockEditor.locator("details").filter({has:page.locator(":scope > summary",{hasText:"Tạo và biến đổi hình học"})}).locator(":scope > summary").click();
  await editorDock.click();
  await expect(editorDock).toHaveCount(0);
  await expect.poll(async()=>(await canvas.boundingBox()).width).toBe(directWidth);
  // Advanced tools remain accessible through an explicitly opened dock.
  await page.locator('#desk-trigger-map').click();
  await page.locator('#desk-menu-map').getByRole('button',{name:'Công cụ bản đồ',exact:true}).click();
  await expect(toolDock).toBeVisible();
  await verifyMapTools(page,onMap);
  await page.getByRole("button",{name:/Đóng Công cụ bản đồ|Close Map tools/}).click();
  await openLayerMenu();
  await page.getByText(/Mở bảng thuộc tính|Open attribute table/,{exact:true}).last().click();
  await expect.poll(async()=>{
    const target=await onMap(106.0015,16.0015);
    await page.keyboard.down("Shift");await page.mouse.click(target.x,target.y);await page.keyboard.up("Shift");
    return page.getByRole("checkbox",{name:"Chọn B",exact:true}).isChecked();
  }).toBe(true);
  const target=await onMap(106.0015,16.0015);
  await page.keyboard.down("Alt");await page.mouse.click(target.x,target.y);await page.keyboard.up("Alt");
  await expect(page.getByRole("checkbox",{name:"Chọn B",exact:true})).not.toBeChecked();
  const corner=await onMap(106,16);
  await page.keyboard.down("Shift");await page.mouse.move(corner.x-8,corner.y-8);await page.mouse.down();
  await page.mouse.move(corner.x+12,corner.y+12,{steps:4});await page.mouse.up();await page.keyboard.up("Shift");
  await expect(page.getByRole("button",{name:"Bỏ chọn (2)"})).toBeVisible();
  await page.getByRole("button",{name:"Bỏ chọn (2)"}).click();
  await page.getByRole("checkbox",{name:"Chọn A",exact:true}).check();
  await page.getByRole("checkbox",{name:"Chọn B",exact:true}).check();
  await expect(page.getByRole("button",{name:"Bỏ chọn (2)"})).toBeVisible();
  await page.getByLabel("Chỉ mục đã chọn trên trang").check();
  await page.getByRole("checkbox",{name:"Chọn B",exact:true}).click();
  await expect(page.getByRole("checkbox",{name:"Chọn B",exact:true})).toHaveCount(0);
  await page.getByLabel("Chỉ mục đã chọn trên trang").uncheck();
  await page.getByRole("button",{name:/Trang sau/}).click();
  await page.getByRole("checkbox",{name:"Chọn C",exact:true}).check();
  await page.getByRole("button",{name:/Trang trước/}).click();
  await expect(page.getByRole("checkbox",{name:"Chọn A",exact:true})).toBeChecked();
  await verifyBulkAttributes(page);
  await page.getByRole("button",{name:"Truy vấn và lọc trên máy chủ"}).click();
  const exportButton=page.getByRole("button",{name:"Xuất vùng chọn GeoJSON (WGS84)"});
  allowExport=false;await exportButton.click();
  await expect(page.getByText("Quyền xuất, lớp hoặc vùng chọn đã thay đổi.")).toBeVisible();
  allowExport=true;
  const download=page.waitForEvent("download");
  await exportButton.click();
  const selected=JSON.parse(await readFile(await (await download).path(),"utf8"));
  assert.deepEqual(selected.features.map(f=>f.id),["A","C"]);
  assert.deepEqual(selected.features[0].geometry.coordinates,geometry("A").coordinates);
  await page.getByRole("cell",{name:"A",exact:true}).click();
  await verifyGeometryTools(page);
  await toolbar2.getByRole("button",{name:"Sửa đỉnh",exact:true}).click();
  const xy=page.getByRole("group",{name:/Chỉnh đỉnh/}).getByLabel("Kinh độ, vĩ độ",{exact:true});
  await xy.fill("106.001,16.0005");await page.getByRole("button",{name:"Chèn tọa độ sau đỉnh"}).click();
  await expect(page.getByLabel("Đỉnh",{exact:true})).toHaveAttribute("max","4");
  await canvas.focus();await page.keyboard.press("Control+z");
  await expect(page.getByLabel("Đỉnh",{exact:true})).toHaveAttribute("max","3");
  await page.keyboard.press("Control+Shift+z");
  await expect(page.getByLabel("Đỉnh",{exact:true})).toHaveAttribute("max","4");
  await toolbar2.getByRole("button",{name:"Bật/tắt bắt điểm",exact:true}).click();
  await expect(page.getByLabel(/Bắt đỉnh\/cạnh khi kéo/)).toBeChecked();
  await expect(page.getByRole("group",{name:/Chỉnh đỉnh/})).toHaveAttribute("aria-busy","false");
  const from=await onMap(106,16), endpoint=await onMap(106.002,16.002);
  await page.mouse.move(from.x,from.y);await page.mouse.down();
  await page.mouse.move(endpoint.x+3,endpoint.y-3,{steps:8});await page.mouse.up();
  await expect(page.getByText("Bắt điểm · Đỉnh",{exact:true})).toBeVisible();
  const snapped=(await xy.inputValue()).split(",").map(Number);
  assert.ok(Math.abs(snapped[0]-106.002)<0.000001 && Math.abs(snapped[1]-16.002)<0.000001);
  const frame=await canvas.boundingBox(), preResizeCamera=await coordinates.innerText();
  const divider=await page.locator('.dv-sash:visible').evaluateAll((all,x)=>all.map(el=>el.getBoundingClientRect())
    .filter(r=>r.height>r.width && Math.abs(r.x+r.width/2-x)<8)
    .map(r=>({x:r.x+r.width/2,y:r.y+r.height/2}))[0],frame.x);
  assert.ok(divider,"left map divider");
  await page.mouse.move(divider.x,divider.y);await page.mouse.down();
  await page.mouse.move(divider.x+45,divider.y,{steps:6});await page.mouse.up();
  await expect.poll(async()=>(await canvas.boundingBox()).x).toBeGreaterThan(frame.x+20);
  await expect(coordinates).toHaveText(preResizeCamera);
  await expect(page.getByLabel("Đỉnh",{exact:true})).toHaveAttribute("max","4");
  assert.equal(await original.evaluate(el=>el===document.querySelector(".desk-map-host canvas")),true);
  await openLayerMenu();
  await page.getByText(/Thuộc tính và ký hiệu|Layer properties and style/,{exact:true}).last().click();
  await page.getByRole("button",{name:/Dùng góc nhìn hiện tại|Use current view/}).click();
  await expect(page.getByText(/Góc nhìn chờ lưu|View pending save/)).toBeVisible();
  await page.getByRole("button",{name:"Lưu cấu hình bản đồ"}).click();
  await expect(page.locator(".desk-main").getByText("Đã xác nhận revision 2",{exact:true})).toBeVisible();
  await expect(page.locator(".ovg-statusbar").getByText("Đã xác nhận revision 2",{exact:true})).toBeVisible();
  assert.equal(mapWrites.length,1);
  assert.equal(mapWrites[0].expected_revision,1);assert.equal(mapWrites[0].default_viewpoint.mode,"set");
  assert.notEqual(mapWrites[0].default_viewpoint.value.longitude,106);
  const history=page.locator(".gis-map-history");
  await history.locator("summary").click({timeout:5000});
  await expect(history.getByText(/v2 · Tester/)).toBeVisible();
  await history.getByRole("button",{name:"Phiên bản cũ hơn"}).click();
  await expect(history.getByText(/v1 · Tester/)).toBeVisible();
  restricted=true;
  await history.getByRole("button",{name:"Đọc lại lịch sử"}).click();
  await expect(history.getByRole("alert")).toBeVisible();
  await expect(history.locator("li")).toHaveCount(0);
  restricted=false;
  await history.locator("summary").click();
  // Closing one tab preserves both columns. Closing its group gives the map the freed space.
  const beforeClose=await canvas.boundingBox();
  await page.getByRole("button",{name:/Đóng Thuộc tính lớp|Close Layer properties/}).click();
  await expect(page.getByLabel("Đỉnh",{exact:true})).toHaveAttribute("max","4");
  let after=await canvas.boundingBox();
  assert.equal(after.x,beforeClose.x);assert.equal(after.width,beforeClose.width);
  await page.getByRole("button",{name:/Đóng Biên tập đối tượng|Close Feature editor/}).click();
  await expect.poll(async()=>(await canvas.boundingBox()).width).toBeGreaterThan(beforeClose.width);
  after=await canvas.boundingBox();assert.equal(after.x,beforeClose.x);
  for(const width of [1640,1350,1500]){
    const priorWidth=(await canvas.boundingBox()).width;
    await page.setViewportSize({width,height:880});
    await expect.poll(async()=>Math.abs((await canvas.boundingBox()).width-priorWidth)).toBeGreaterThan(90);
    await expect.poll(async()=>Math.abs((await canvas.boundingBox()).x-beforeClose.x)).toBeLessThanOrEqual(2);
    await expect(coordinates).toHaveText(preResizeCamera);
    assert.equal(await original.evaluate(el=>el===document.querySelector(".desk-map-host canvas")),true);
  }
  assert.equal(await original.evaluate(el=>el===document.querySelector(".desk-map-host canvas")),true);
  await expect(coordinates).toHaveText(preResizeCamera);
  await page.setViewportSize({width:820,height:680});
  await expect.poll(async()=>(await canvas.boundingBox()).width).toBeLessThan(after.width);
  assert.equal(await original.evaluate(el=>el===document.querySelector(".desk-map-host canvas")),true);
  await expect(coordinates).toHaveText(preResizeCamera);
  await page.setViewportSize({width:1500,height:880});
  restricted=true;
  const accessRefresh=page.waitForResponse(r=>new URL(r.url()).pathname===root+"/access/mine");
  await page.evaluate(scope=>{
    const signal=new BroadcastChannel("ovg-project-access-v1");
    signal.postMessage({version:1,scope,nonce:crypto.randomUUID()});signal.close();
  },{account:actor,org,project:pid});
  assert.deepEqual(await (await accessRefresh).json(),{restricted:true});
  await expect(page.locator(".desk-source-catalog")).toHaveCount(0);
  await page.goto(origin+"/workbench");
  await page.getByRole("button",{name:/Mở bản đồ nền|Open basemap/,exact:true}).click();
  await expect(canvas).toBeVisible();
  await expect(page.locator(".dv-dockview")).toHaveCount(1);
  const basemapBox=await canvas.boundingBox();
  await canvas.focus();
  const baseCenter=await coordinates.innerText();
  const baseX=basemapBox.x+basemapBox.width/2,baseY=basemapBox.y+basemapBox.height/2;
  await page.mouse.move(baseX,baseY);await page.keyboard.down("Space");
  await page.mouse.move(baseX+35,baseY+8,{steps:4});await page.keyboard.up("Space");
  await expect(coordinates).not.toHaveText(baseCenter);
  restricted=false;
  await page.goto(origin+"/app/organizations/"+org+"/projects/"+pid+"/spatial");
  await expect(camera.locator("input")).toHaveValue("15.00");
  await exerciseSpatialParity(page,root);
  await page.goto(origin+"/app/organizations/"+org+"/projects/"+pid+"/spatial");
  await expect(camera.locator("input")).toHaveValue("15.00");
  await verifyProjectBridges(page,{actor,root});
  // MVT v2, layer "features", one horizontal LineString with feature_id "A" in each tile.
  const vectorTile=Buffer.from("1a340a086665617475726573121208011202000018022208090080200a8040001a0a666561747572655f696422030a01412880207802","hex");
  let tileRequests=0, detailRequests=0;
  source.feature_count=2000;
  await page.route("**"+root+"/pro/tiles/roads/**",route=>{
    const query=new URL(route.request().url()).searchParams;
    assert.equal(query.get("content_revision"),"c1");assert.equal(query.get("schema_revision"),"s1");
    tileRequests++;
    return route.fulfill({contentType:"application/vnd.mapbox-vector-tile",body:vectorTile});
  });
  page.on("request",r=>{if(new URL(r.url()).pathname===root+"/layers/roads/features/A")detailRequests++;});
  await page.goto(origin+"/app/organizations/"+org+"/projects/"+pid+"/spatial");
  await expect(camera.locator("input")).toHaveValue("15.00");
  const tiles=page.getByRole("checkbox",{name:"Hiển thị bằng tile vector"});
  await tiles.check();
  await expect.poll(()=>tileRequests).toBeGreaterThan(0);
  await expect.poll(async()=>{
    const box=await canvas.boundingBox();
    const centerLat=(await coordinates.locator("strong").innerText()).replaceAll(",",".").split(" · ").map(Number)[1];
    const n=2**15, pos=n*(1-Math.asinh(Math.tan(centerLat*Math.PI/180))/Math.PI)/2;
    await page.mouse.click(box.x+box.width/2,box.y+box.height/2+(Math.floor(pos)+0.5-pos)*512);
    return detailRequests;
  }).toBeGreaterThan(0);
  await expect(editorDock).toHaveCount(0);
  await toolbar2.getByRole("button",{name:"Biên tập đối tượng",exact:true}).click();
  await expect(page.getByRole("button",{name:"Bắt đầu sửa",exact:true})).toBeVisible();
  assert.equal(mapWrites.length,1);
  assert.deepEqual(unexpectedWrites,[]);assert.deepEqual(errors,[]);
  console.log("Chromium passed map tools, selection, vector editing and attributes, spatial workflows, platform bridges, dock resize and explicit project map save.");
} finally {await browser.close();}
