import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {readFile} from "node:fs/promises";
import {expect} from "@playwright/test";
import {verifyRasterFrames} from "./raster-frames.browser.mjs";

/** The surrounding project-browser fixture owns authentication and the layer. */
export async function verifyMapTools(page,onMap){
  const tools=page.getByRole("group",{name:"Công cụ bản đồ",exact:true});
  const choose=name=>tools.getByRole("button",{name,exact:true}).click();
  const canvas=page.locator(".desk-map-host canvas.maplibregl-canvas");
  const original=await canvas.elementHandle();
  async function at(lng,lat){
    const p=await onMap(lng,lat);
    await page.mouse.click(p.x,p.y);
  }
  await choose("Đo khoảng cách");
  await at(106,16);await at(106.001,16.001);
  await expect(tools.locator("output")).toContainText(/[\d,.]+ m$/);
  await choose("Bỏ điểm cuối");
  await expect(tools.locator("output")).toHaveText("Chưa đủ điểm để đo");
  await choose("Đo diện tích");
  await at(106,16);await at(106.001,16.001);await at(106.001,16);
  await expect(tools.locator("output")).toContainText("m²");
  await choose("Nhận dạng tại điểm");
  await expect.poll(async()=>{
    await at(106.0015,16.0015);
    return tools.getByRole("button",{name:"Roads · B",exact:true}).count();
  }).toBe(1);
  await choose("So sánh bản đồ");
  await expect(tools.locator(".ovg-secondary-canvas canvas")).toBeVisible();
  await expect(tools.locator(".ovg-secondary-status")).toHaveText(/[1-9]\d* đối tượng vector/);
  const add=tools.getByRole("button",{name:"Thêm khung so sánh"}),views=tools.locator(".ovg-secondary-canvas canvas");
  const firstView=await views.first().elementHandle();
  await add.click();await add.click();await expect(views).toHaveCount(3);await expect(add).toBeDisabled();
  const first=tools.getByRole("group",{name:"Khung so sánh 1",exact:true});
  const second=tools.getByRole("group",{name:"Khung so sánh 2",exact:true});
  const projectParts=page.url().match(/organizations\/([^/]+)\/projects\/([^/]+)/);
  const cameraKey="ovg:desk:comparison:"+JSON.stringify(["tester",projectParts[1],projectParts[2],false])+":2";
  const secondaryZoom=()=>page.evaluate(key=>JSON.parse(localStorage.getItem(key)??"null")?.camera?.zoom,cameraKey);
  const primaryZoom=page.locator(".ovg-workbench-camera-control input").first();
  const originalZoom=Number(await primaryZoom.inputValue());
  await second.locator(".maplibregl-ctrl-zoom-in").click();
  await expect.poll(secondaryZoom).toBeGreaterThan(originalZoom);
  assert.equal(Number(await primaryZoom.inputValue()),originalZoom);
  await second.getByRole("checkbox",{name:"Theo góc nhìn chính"}).check();
  await expect.poll(secondaryZoom).toBe(originalZoom);
  await primaryZoom.fill(String(originalZoom+0.5));await primaryZoom.press("Enter");
  await expect.poll(secondaryZoom).toBe(originalZoom+0.5);
  await primaryZoom.fill(String(originalZoom));await primaryZoom.press("Enter");
  await expect.poll(secondaryZoom).toBe(originalZoom);
  const secondCanvas=await second.locator(".ovg-secondary-canvas canvas").elementHandle();
  const beforeSize=await canvas.boundingBox();
  const centerLabel=page.getByTitle(/Kinh độ, vĩ độ tại tâm bản đồ|Longitude, latitude at map center/);
  const beforeCenter=await centerLabel.innerText();
  async function moveDivider(delta){
    const box=await canvas.boundingBox();
    const sash=await page.locator(".dv-sash:visible").evaluateAll((all,x)=>all.map(e=>e.getBoundingClientRect())
      .filter(r=>r.height>r.width && Math.abs(r.x+r.width/2-x)<8)
      .map(r=>[r.x+r.width/2,r.y+r.height/2])[0],box.x);
    assert.ok(sash);
    await page.mouse.move(...sash);await page.mouse.down();
    await page.mouse.move(sash[0]+delta,sash[1],{steps:5});await page.mouse.up();
  }
  await moveDivider(42);
  await expect.poll(async()=>(await canvas.boundingBox()).width).toBeLessThan(beforeSize.width);
  assert.equal(await secondCanvas.evaluate(el=>el.isConnected),true);
  assert.equal(await firstView.evaluate(el=>el.isConnected),true);
  assert.equal(await secondaryZoom(),originalZoom);
  await expect(centerLabel).toHaveText(beforeCenter);
  await moveDivider(-42);
  await second.getByRole("button",{name:"Thứ tự lớp"}).click();
  await second.getByRole("checkbox",{name:"Roads",exact:true}).uncheck();
  await first.getByRole("button",{name:"Thứ tự lớp"}).click();
  await expect(first.getByRole("checkbox",{name:"Roads",exact:true})).toBeChecked();
  await second.getByRole("button",{name:"Bỏ khung so sánh 2"}).click();await expect(views).toHaveCount(2);
  assert.equal(await firstView.evaluate(el=>el.isConnected),true);
  await add.click();await second.getByRole("button",{name:"Thứ tự lớp"}).click();
  await expect(second.getByRole("checkbox",{name:"Roads",exact:true})).not.toBeChecked();
  assert.equal(await original.evaluate(el=>el===document.querySelector(".desk-map-host canvas")),true);
  await choose("Chuỗi thời gian vector và raster");
  await tools.getByLabel("Lớp vector").selectOption("roads");
  await tools.getByLabel("Trường timestamp").selectOption("observed");
  await expect(tools.locator(".ovg-secondary-status")).toContainText("2 đối tượng vector");
  await tools.getByRole("slider",{name:"Khung thời gian UTC"}).press("ArrowRight");
  await expect(tools.locator(".ovg-secondary-status")).toContainText("1 đối tượng vector");
  await verifyRasterFrames(page,tools);
  await choose("Địa điểm và chỉ đường");
  const scope=page.url().match(/organizations\/([^/]+)\/projects\/([^/]+)/);
  assert.ok(scope);
  const bookmarksUrl="**/api/v1/organizations/"+scope[1]+"/projects/"+scope[2]+"/me/navigation-bookmarks";
  let bookmarks={scope:{account_id:"tester",organization_id:scope[1],project_id:scope[2]},crs:"EPSG:4326",revision:0,items:[]};
  await page.route(bookmarksUrl,async route=>{
    if(route.request().method()==="PUT"){
      const body=route.request().postDataJSON();
      assert.deepEqual(body.scope,bookmarks.scope);assert.equal(body.revision,bookmarks.revision);
      assert.equal(route.request().headers()["x-openvietgis-csrf"],"fixture");
      bookmarks={...body,revision:bookmarks.revision+1};
    }
    return route.fulfill({json:bookmarks});
  });
  const matrixUrl="**/api/v1/routing/matrix?*";
  await page.route(matrixUrl,route=>route.fulfill({json:{crs:"EPSG:4326",source:"fixture",attribution:"fixture",
    durations_s:[[0,120],[60,0]],distances_km:[[0,1],[1,0]]}}));
  const result={crs:"EPSG:4326",source:"fixture",attribution:"fixture",
    route:{trip:{summary:{time:120,length:1.2},legs:[{shape:"__qo]_gvdiEo}@o}@",maneuvers:[]}]}}};
  const routes=[
    ["**/api/v1/search/suggest?*",{items:[{label:"Điểm khảo sát",point:[106,16],source:"OSM fixture"}],crs:"EPSG:4326",attribution:"fixture"}],
    ["**/api/v1/geocode/reverse?*",{items:[{label:"Địa chỉ khảo sát",point:[106,16],source:"OSM fixture"}],crs:"EPSG:4326",attribution:"fixture"}],
    ["**/api/v1/routing/route?*",result],
    ["**/api/v1/routing/isochrone?*",{...result,areas:{type:"FeatureCollection",features:[{type:"Feature",properties:{minutes:10},
      geometry:{type:"Polygon",coordinates:[[[106,16],[106.001,16],[106,16.001],[106,16]]]}}]}}],
    ["**/api/v1/routing/optimize?*",{...result,shape_format:"polyline6",visit_order:[0,2,1,3]}]
  ];
  for(const [pattern,json] of routes)await page.route(pattern,route=>route.fulfill({json}));
  const forward="**/api/v1/search?*";
  let forwardCalls=0;
  await page.route(forward,route=>{
    forwardCalls++;
    assert.deepEqual([...new URL(route.request().url()).searchParams], [["q","Hà Nội"]]);
    return route.fulfill({json:{crs:"EPSG:4326",attribution:"OSM fixture",items:[{label:"Hà Nội",source:"Nominatim",point:[105.84,21.02]}]}});
  });
  let uploads=0;
  const uploadUrl="**/api/v1/organizations/"+scope[1]+"/projects/"+scope[2]+"/imports/upload";
  await page.route(uploadUrl,async route=>{
    uploads++;
    assert.equal(route.request().method(),"POST");assert.equal(route.request().headers()["x-openvietgis-csrf"],"fixture");
    const form=await new Response(route.request().postDataBuffer(),{headers:{"Content-Type":route.request().headers()["content-type"]}}).formData();
    const file=form.get("file");
    assert.equal(file.name,"openvietgis-route.geojson");
    const bytes=Buffer.from(await file.arrayBuffer()),json=JSON.parse(bytes);
    assert.deepEqual(json.features[0].geometry,{type:"LineString",coordinates:[[106,16],[106.001,16.001]]});
    assert.equal(json.features[0].properties.source,"fixture");
    const sha=createHash("sha256").update(bytes).digest("hex");
    return route.fulfill({json:{asset:{id:"import-test",organization_id:scope[1],project_id:scope[2],byte_size:bytes.length,sha256:sha,detected_format:"geojson"},
      inspection:{asset_sha256:sha,inspection_fingerprint:"a".repeat(64),detected_format:"geojson",selected_member:"route",
        members:[{name:"route",eligible:true,geometry_family:"LineString",detected_crs:4326}],resolved_source_crs:4326,target_crs:4326,
        feature_count:1,geometry_family:"LineString",dimensions:"XY",fields:[],findings:[],conversions:[],confirmable:true}}});
  });
  try{
    await tools.getByLabel("Tìm địa chỉ, địa danh").fill("khảo sát");
    await expect(tools.getByRole("button",{name:"Điểm khảo sát",exact:true})).toBeVisible();
    await tools.getByLabel("Tìm địa chỉ, địa danh").fill("106, 16");
    await choose("Vị trí này là đâu?");
    await expect(tools.getByRole("button",{name:"Địa chỉ khảo sát",exact:true})).toBeVisible();
    await choose("Lưu địa điểm");
    await expect(tools.getByText("Đã cập nhật địa điểm đã lưu.")).toBeVisible();
    assert.equal(bookmarks.items.length,1);
    await choose("Địa điểm đã lưu");
    await expect(tools.getByRole("list",{name:"Địa điểm đã lưu"})).toBeVisible();
    await choose("Chỉ đường");
    await tools.getByLabel("A · Điểm xuất phát").fill("106, 16");
    await tools.getByLabel("B · Điểm đến").fill("106.001, 16.001");
    const matrix=tools.getByRole("button",{name:"Tính ma trận hành trình"});
    if(!await matrix.isVisible())await tools.getByText("Phân tích mạng",{exact:false}).first().click();
    await matrix.click();
    await expect(tools.getByRole("region",{name:"Ma trận hành trình"})).toContainText("2 phút · 1 km");
    await choose("Tìm đường");
    await expect(tools.getByRole("button",{name:"Xuất tuyến GeoJSON"})).toBeVisible();
    await choose("Vẽ vùng tiếp cận từ A");
    const download=page.waitForEvent("download");
    await choose("Xuất vùng tiếp cận GeoJSON");
    const areaFile=await download,areaBytes=await readFile(await areaFile.path());
    const area=JSON.parse(areaBytes).features[0];
    assert.equal(area.geometry.type,"Polygon");assert.equal(area.properties.minutes,10);assert.equal(area.properties.source,"fixture");
    await choose("Thêm điểm dừng");await tools.getByLabel("Điểm dừng 1",{exact:true}).fill("106.0004, 16.0004");
    await choose("Thêm điểm dừng");await tools.getByLabel("Điểm dừng 2",{exact:true}).fill("106.0006, 16.0006");
    await choose("Tối ưu thứ tự điểm dừng");
    await expect(tools.getByText("Đã sắp xếp điểm dừng theo tuyến tối ưu.")).toBeVisible();
    await expect(tools.getByLabel("Điểm dừng 1",{exact:true})).toHaveValue("106.0006, 16.0006");
    const locator=page.locator("#desk-project-layer-locator");
    await locator.fill("place: Hà Nội");
    await expect(page.getByText("Nhấn Enter để gửi địa chỉ đến dịch vụ tìm kiếm.")).toBeVisible();
    assert.equal(forwardCalls,0);
    await locator.press("Enter");
    await page.getByRole("option",{name:/Hà Nội/}).click();
    assert.equal(forwardCalls,1);
    // Return the integration fixture to its default zoom, keeping a user camera movement.
    await page.getByRole("button",{name:"Về góc nhìn đã lưu"}).click();
    await canvas.focus();
    const box=await canvas.boundingBox(),x=box.x+box.width/2,y=box.y+box.height/2;
    await page.mouse.move(x,y);await page.keyboard.down("Space");await page.mouse.move(x+20,y+8,{steps:4});await page.keyboard.up("Space");
    const camera=page.getByTitle(/Kinh độ, vĩ độ tại tâm bản đồ|Longitude, latitude at map center/);
    // Space-pan flushes the final pointer delta on keyup. Wait for the actual
    // 20 x 8 pixel move to reach the React status bar before recording it.
    // Otherwise a fast fixture can read the penultimate (15 x 6) delta.
    const expectedLon=106-20*360/(512*2**15);
    const expectedLat=Math.atan(Math.sinh(Math.asinh(Math.tan(16*Math.PI/180))+8*2*Math.PI/(512*2**15)))*180/Math.PI;
    await expect.poll(async()=>{
      const [lon,lat]=(await camera.locator("strong").innerText()).replaceAll(",",".").split(" · ").map(Number);
      return Math.max(Math.abs(lon-expectedLon),Math.abs(lat-expectedLat));
    }).toBeLessThan(0.000006);
    await expect.poll(async()=>{const p=await onMap(106.0015,16.0015);return p.x>box.x && p.x<box.x+box.width;}).toBe(true);
    await page.keyboard.down("Shift");await at(106.0015,16.0015);await page.keyboard.up("Shift");
    const beforeTransfer=await camera.innerText();
    await choose("Tạo lớp từ tuyến");
    await expect(page.getByRole("group",{name:"GeoJSON từ bản đồ"})).toBeVisible();
    assert.equal(uploads,0);
    await page.getByRole("button",{name:"Nhận tệp để kiểm tra"}).click();
    assert.equal(uploads,0);
    await page.getByRole("button",{name:"Gửi tới máy chủ và kiểm tra"}).click();
    await expect(page.getByRole("button",{name:"Xác nhận nhập"})).toBeEnabled();
    assert.equal(uploads,1);
    await page.getByLabel(/Tệp vector · tối đa 25 MiB/).setInputFiles({name:areaFile.suggestedFilename(),mimeType:"application/geo+json",buffer:areaBytes});
    await expect(page.getByRole("button",{name:"Xác nhận nhập"})).toHaveCount(0);
    await expect(page.getByRole("button",{name:"Gửi tới máy chủ và kiểm tra"})).toBeEnabled();
    assert.equal(uploads,1);
    await page.getByRole("button",{name:/Đóng Nhập \/ xuất dữ liệu|Close Data transfer/}).click();
    await expect(camera).toHaveText(beforeTransfer);
    await page.getByRole("button",{name:/Thao tác lớp Roads|Layer actions.*Roads/i}).click();
    await page.getByText(/Mở bảng thuộc tính|Open attribute table/,{exact:true}).last().click();
    await expect(page.getByRole("checkbox",{name:"Chọn B",exact:true})).toBeChecked();
  }finally{
    await page.unroute(bookmarksUrl);await page.unroute(matrixUrl);
    await page.unroute(forward);
    await page.unroute(uploadUrl);
    for(const [pattern] of routes)await page.unroute(pattern);
  }
  assert.equal(await original.evaluate(el=>el===document.querySelector(".desk-map-host canvas")),true);
}
