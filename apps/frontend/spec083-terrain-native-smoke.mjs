import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {readFile} from "node:fs/promises";
import {chromium, expect} from "@playwright/test";
import {preview} from "vite";

// Run against a seeded local API with a single-band raster in an authorized project.
const api = new URL(process.env.OVG_TERRAIN_API);
assert.equal(api.hostname,"127.0.0.1");
const [org,project,layer] = ["ORG","PROJECT","LAYER"].map(key=>process.env["OVG_TERRAIN_"+key]);
const server=await preview({build:{outDir:process.env.OVG_TEST_DIST??"dist"},
  preview:{host:"127.0.0.1",port:0,proxy:{"/api":{target:api.origin,ws:true}}}});
const origin="http://127.0.0.1:"+server.httpServer.address().port;
const browser=await chromium.launch({headless:true,args:["--no-sandbox","--use-angle=swiftshader","--enable-unsafe-swiftshader"]});
try{
  const page=await browser.newPage({viewport:{width:1440,height:960}});
  await page.context().addCookies([{url:origin,name:process.env.OVG_TERRAIN_COOKIE_NAME,value:process.env.OVG_TERRAIN_SESSION}]);
  await page.route("**/*",route=>new URL(route.request().url()).hostname==="127.0.0.1"?route.continue():route.abort());
  await page.goto(origin+"/app/organizations/"+org+"/projects/"+project+"/spatial");
  await page.locator(".ovg-map-3d-options").evaluate(e=>{e.open=true});
  await page.getByRole("button",{name:"Địa hình kỹ thuật · DEM / TIN",exact:true}).click();
  const dialog=page.getByRole("dialog",{name:"Địa hình kỹ thuật"});
  await dialog.getByLabel("DEM đã nhập").selectOption(layer);
  await dialog.getByLabel("Tên mốc cao độ").fill("Mốc thực nghiệm");
  await dialog.getByRole("checkbox",{name:/Xác nhận cao độ/}).check();
  const response=page.waitForResponse(r=>r.url().endsWith("/"+layer+"/terrain-preview")&&r.request().method()==="POST");
  await dialog.getByRole("button",{name:"Tạo lưới phân tích"}).click();
  const r=await response;
  assert.equal(r.status(),200);
  const grid=await r.json();
  assert.equal(grid.source_id,layer);
  assert.equal(grid.reference_label,"Mốc thực nghiệm");
  assert.ok(grid.valid_count>0&&grid.nodata_count>0);
  await expect(dialog.getByText(`${grid.width}×${grid.height} · ${grid.valid_count} mẫu hợp lệ · ${grid.nodata_count} NoData · ${grid.reference_label}`,{exact:true})).toBeVisible();
  await expect(dialog.getByText(/Cao độ .*–.* m/)).toBeVisible();
  console.log("PASS Workbench DEM grid through authenticated API, PostGIS and native GDAL",grid.width,grid.height,grid.valid_count,grid.nodata_count);
  if(process.env.OVG_TEST_GEOREF_TIFF){
    await dialog.getByRole("button",{name:"Đóng địa hình kỹ thuật"}).click();
    await page.getByRole('textbox',{name:'Dòng lệnh GIS'}).focus();
    const command=page.getByRole("textbox",{name:"Dòng lệnh GIS"});
    await command.fill("GEOREF");await command.press("Enter");
    const editor=page.getByRole("dialog",{name:"Georeferencer"});
    const file=await readFile(process.env.OVG_TEST_GEOREF_TIFF);
    await editor.getByLabel("Ảnh TIFF").setInputFiles({name:"source.tif",mimeType:"image/tiff",buffer:file});
    const inspecting=page.waitForResponse(r=>r.url().endsWith("/raster/georeference")&&r.request().method()==="POST");
    await editor.getByRole("button",{name:"Đọc ảnh và kích thước"}).click();
    const inspected=await inspecting;
    assert.equal(inspected.status(),200);
    const result=await inspected.json();
    assert.equal(result.source_sha256,createHash("sha256").update(file).digest("hex"));
    await editor.getByLabel("GCP 1 pixel",{exact:true}).fill("2");
    await editor.getByLabel("GCP 1 line",{exact:true}).fill("2");
    const marker=editor.getByRole("button",{name:"Điểm khống chế 1 trên ảnh"});
    await marker.click();await marker.press("ArrowRight");
    await expect(editor.getByLabel("GCP 1 pixel",{exact:true})).toHaveValue("3");
    await expect(editor.getByLabel("GCP 1 line",{exact:true})).toHaveValue("2");
    console.log("PASS Workbench native georeferencing preview and accessible marker positioning",result.width,result.height);
  }
}finally{await browser.close();await server.close();}
