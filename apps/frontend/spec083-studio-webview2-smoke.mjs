import {measureAttributeEditor} from "./scripts/attribute-editor-metrics.mjs";
import { chromium, expect } from "@playwright/test";
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { access, mkdir, mkdtemp, readFile, readdir, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";

// Run a local acceptance build with a unique Tauri identifier and an empty
// project store. The separately generated QA identifier keeps user projects apart.
const exe = process.env.OVG_STUDIO_QA_EXE;
const identifier = process.env.OVG_STUDIO_QA_ID ?? "";
if (process.platform !== "win32" || !exe || !path.isAbsolute(exe) ||
    !/^cloud\.openvietgis\.qa\.ribbon\.[a-z0-9-]+$/.test(identifier)) {
  throw Error("Set OVG_STUDIO_QA_EXE and the isolated build's OVG_STUDIO_QA_ID");
}
const store = path.join(process.env.LOCALAPPDATA, identifier, "standalone");
const existing=await readdir(store).catch(error=>{if(error.code==="ENOENT")return [];throw error});
assert.equal(existing.length,0,"Use a QA build with an empty project store");
const profile = await mkdtemp(path.join(tmpdir(), "ovg-webview2-"));
const projectName = "Khảo sát Workbench";
const layerName = "Mốc nghiệm thu";
let savedPoint,formLayout;

async function withStudio(check, {offline = false} = {}) {
  const app = spawn(exe, [], {
    windowsHide: true,
    stdio: "ignore",
    env: { ...process.env, WEBVIEW2_USER_DATA_FOLDER: profile,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: "--remote-debugging-port=0 --remote-debugging-address=127.0.0.1" }
  });
  const exited = new Promise((resolve,reject) => {
    app.once("exit", resolve);
    app.once("error", reject);
  });
  let browser;
  try {
    await expect.poll(async () => {
      if (app.exitCode !== null) throw Error("Studio exited before loading its WebView");
      for (const root of [profile, path.join(profile,"EBWebView")]) {
        try {
          const [port, endpoint] = (await readFile(path.join(root,"DevToolsActivePort"),"utf8")).trim().split(/\r?\n/);
          if (!/^\d+$/.test(port) || !endpoint?.startsWith("/devtools/browser/")) continue;
          // After a process restart the old debugging endpoint can outlive its Studio window.
          const response=await fetch("http://127.0.0.1:"+port+"/json/list",{signal:AbortSignal.timeout(1200)});
          if(!response.ok)continue;
          const targets=await response.json();
          if(!targets.some(t=>t.type==="page"&&/^(https?:\/\/tauri\.localhost|tauri:\/\/localhost)/.test(t.url)))continue;
          browser = await chromium.connectOverCDP("ws://127.0.0.1:" + port + endpoint,{timeout:1500});
          return true;
        } catch { /* The WebView writes the endpoint during startup. */ }
      }
      return false;
    }, { timeout: 40000 }).toBe(true);
    const context = browser.contexts()[0];
    if (offline) await context.setOffline(true);
    const isStudio = page => ["tauri.localhost","localhost"].includes(new URL(page.url()).hostname);
    await expect.poll(() => context.pages().map(p=>p.url()), {timeout:15000}).toEqual(expect.arrayContaining([expect.stringMatching(/^(https?:\/\/tauri\.localhost|tauri:\/\/localhost)/)]));
    const page = context.pages().find(isStudio);
    await page.locator(".studio-home").waitFor();
    await access(store);
    await check(page);
  } finally {
    if (browser) await browser.close().catch(()=>{});
    if (app.exitCode === null) app.kill();
    await exited;
  }
}

async function command(page, value) {
  await page.getByRole('textbox',{name:'Dòng lệnh GIS'}).focus();
  const input = page.getByRole("textbox",{name:"Dòng lệnh GIS"});
  await expect(input).toBeFocused();
  await input.fill(value);
  await expect(page.getByRole("listbox",{name:"Lệnh khả dụng"}).getByRole("button",{name:new RegExp("^"+value+" ")})).toBeEnabled();
  await input.press("Enter");
}

async function readPoint(page) {
  const table=page.locator(".studio-attributes");
  const row=table.locator("tbody tr");
  await expect(row).toHaveCount(1);
  await row.press("Enter");
  const inspector=table.locator("details.ovg-feature-inspector");
  await expect(inspector).toBeVisible();
  if(!await inspector.evaluate(el=>el.open))await inspector.getByText("Thuộc tính và hình học",{exact:true}).click();
  const geometry=table.getByLabel("Tọa độ hình học GeoJSON");
  await expect(geometry).not.toHaveValue("");
  const raw=table.getByText("Thuộc tính dạng JSON",{exact:true});
  await raw.click();
  const label=await table.locator("details label").filter({hasText:/^Thuộc tính [0-9a-f-]{36}/}).innerText();
  const id=label.match(/^Thuộc tính ([0-9a-f-]{36})/i)?.[1];
  assert.ok(id,"feature UUID");
  const shape=JSON.parse(await geometry.inputValue());
  assert.equal(shape.type,"Point");
  assert.ok(shape.coordinates.length===2 && shape.coordinates.every(Number.isFinite));
  const attributes=JSON.parse(await table.getByRole("textbox",{name:/^Thuộc tính /}).inputValue());
  await raw.click();
  return {id,revision:await row.getByRole("cell").nth(1).innerText(),geometry:shape,attributes};
}

await withStudio(async page => {
  await expect(page.getByText("Không có dự án phù hợp.",{exact:true})).toBeVisible();
  await page.getByLabel("Tên dự án",{exact:true}).fill(projectName);
  await page.getByRole("button",{name:"Tạo dự án",exact:true}).click();
  await page.getByLabel("Tên lớp mới",{exact:true}).fill(layerName);
  await page.getByRole("button",{name:"Tạo lớp",exact:true}).click();
  await expect(page.getByLabel("Quản lý lớp",{exact:true}).getByRole("button",{name:layerName,exact:true})).toHaveAttribute("aria-pressed","true");
  const layerTree=page.getByRole("tree",{name:"Lớp dự án",exact:true});
  const searchLayers=page.getByRole("textbox",{name:"Lọc lớp theo tên"});
  await searchLayers.fill("moc nghiem");
  await expect(layerTree.getByRole("treeitem")).toHaveCount(1);
  await expect(layerTree.getByRole("button",{name:layerName,exact:true})).toBeVisible();
  await page.getByRole("button",{name:"Xóa lọc lớp",exact:true}).click();
  await expect(searchLayers).toBeFocused();
  const rootLayer=layerTree.getByRole("button",{name:"Lớp mặc định",exact:true});
  const namedLayer=layerTree.getByRole("button",{name:layerName,exact:true});
  const rootVisible=layerTree.getByRole("checkbox",{name:"Hiển thị Lớp mặc định",exact:true});
  const wasVisible=await rootVisible.isChecked();
  await rootVisible.click();
  await expect(rootVisible).toBeChecked({checked:!wasVisible});
  await rootVisible.click();
  await expect(rootVisible).toBeChecked({checked:wasVisible});
  const rootFirst=await layerTree.getByRole("treeitem").first().getAttribute("data-layer-id")==="root";
  await namedLayer.press(rootFirst?"Home":"End");
  await expect(rootLayer).toBeFocused();
  await expect(rootLayer).toHaveAttribute("aria-pressed","true");
  await rootLayer.press(rootFirst?"ArrowDown":"ArrowUp");
  await expect(namedLayer).toBeFocused();
  await expect(namedLayer).toHaveAttribute("aria-pressed","true");
  await page.getByRole("button",{name:"Vẽ điểm",exact:true}).click();
  await page.locator("canvas.maplibregl-canvas:visible").click();
  await page.getByRole("button",{name:"Ghi đối tượng",exact:true}).click();
  await page.getByRole("dialog",{name:"Tạo đối tượng GIS"}).getByRole("button",{name:"Tạo đối tượng",exact:true}).click();
  await expect(page.getByRole("dialog",{name:"Tạo đối tượng GIS"})).toHaveCount(0);
  await expect(page.getByRole("button",{name:"Vẽ điểm",exact:true})).toBeEnabled();
  await command(page,"ATTR");
  await expect(page.locator(".studio-attribute-host")).toBeVisible();
  const frame=page.locator(".ovg-workbench-frame");
  await expect(frame.locator("header .ovg-ws-trigger")).toContainText(projectName);
  await expect(page.locator(".studio-attributes tbody tr")).toHaveCount(1);
  await expect(page.locator(".studio-attributes").getByRole("button",{name:"Trang sau ›"})).toBeDisabled();
  if(process.env.OVG_STUDIO_FRAME_SCREENSHOT)await page.screenshot({path:process.env.OVG_STUDIO_FRAME_SCREENSHOT});
  await frame.getByLabel("Chế độ dự án: Offline").click();
  await expect(frame.getByText("Bản Desktop này lưu trên máy.",{exact:false})).toBeVisible();
  await frame.getByLabel("Chế độ dự án: Offline").click();
  const original=await readPoint(page);
  const table=page.locator(".studio-attributes");
  const attrs=table.getByRole("textbox",{name:"name",exact:true});
  const geometry=table.getByLabel("Tọa độ hình học GeoJSON");
  const save=table.getByRole("button",{name:"Ghi thay đổi đối tượng"});
  const editedAttrs={name:"Mốc đã kiểm tra",rank:2};
  const editedShape={type:"Point",coordinates:[106.75,11.125]};
  await table.getByText("Thêm thuộc tính",{exact:true}).click();
  await table.getByLabel("Tên thuộc tính",{exact:true}).fill("name");
  await table.getByRole("button",{name:"Thêm trường"}).click();
  await attrs.fill(editedAttrs.name);
  const filter=table.getByRole("textbox",{name:"Lọc bảng thuộc tính"});
  await filter.fill("khong-co-doi-tuong-083");
  await expect(table.getByRole("status")).toHaveText("Không có đối tượng phù hợp.");
  await expect(attrs).toHaveValue(editedAttrs.name);
  await filter.clear();
  await expect(table.locator("tbody tr")).toHaveCount(1);
  await expect(attrs).toHaveValue(editedAttrs.name);

  await table.getByLabel("Tên thuộc tính",{exact:true}).fill("rank");
  await table.getByLabel("Kiểu dữ liệu",{exact:true}).selectOption("integer");
  await table.getByRole("button",{name:"Thêm trường"}).click();
  const rank=table.getByRole("textbox",{name:"rank",exact:true});
  await rank.fill("2.5");
  await expect(table.getByRole("alert")).toContainText("Nhập số nguyên");
  await expect(save).toBeDisabled();
  await rank.fill("2");
  await geometry.fill(JSON.stringify({type:"Point",coordinates:[106,11,5]}));
  await save.click();
  await expect(page.getByText(/INVALID_GEOMETRY/).first()).toBeVisible();
  await expect(attrs).toHaveValue(editedAttrs.name);
  await geometry.fill(JSON.stringify(editedShape));
  await page.getByTestId("gis-ribbon").getByRole("button",{name:"Dự án",exact:true}).click();
  await page.getByRole("region",{name:"Menu Dự án",exact:true}).getByText("Lưu dự án",{exact:true}).click();
  await expect(geometry).toHaveCount(0);
  const changed=await readPoint(page);
  assert.equal(BigInt(changed.revision),BigInt(original.revision)+1n);
  assert.deepEqual(changed.geometry,editedShape);
  assert.deepEqual(changed.attributes,editedAttrs);
  await command(page,"UNDO");
  await expect(geometry).toHaveCount(0);
  const undone=await readPoint(page);
  assert.deepEqual(undone.geometry,original.geometry);
  assert.deepEqual(undone.attributes,original.attributes);
  await command(page,"REDO");
  await expect(geometry).toHaveCount(0);
  savedPoint=await readPoint(page);
  assert.equal(savedPoint.id,original.id);
  assert.deepEqual(savedPoint.geometry,editedShape);
  assert.deepEqual(savedPoint.attributes,editedAttrs);
  await command(page,"LAYERS");
  await page.getByRole("button",{name:"Lưu cấu hình dự án",exact:true}).click();
  // Close through the product menu to flush the project and release its handle.
  await page.getByTestId("gis-ribbon").getByRole("button",{name:"Dự án",exact:true}).click();
  await page.getByRole("region",{name:"Menu Dự án",exact:true}).getByText("Đóng dự án",{exact:true}).click();
  await expect(page.locator(".studio-document-body")).toHaveCount(0);
});
await withStudio(async page => {
  const recent = page.locator(".studio-recent button");
  await expect(recent).toHaveCount(1);
  // Reopen a pair of saved survey reports through the native project reader.
  const [project]=await page.evaluate(()=>window.__TAURI__.core.invoke("desktop_list"));
  const sparseId="00000000-0000-4000-8000-000000000001";
  const model="7".repeat(64);
  const surveyRoot=path.join(store,project.id);
  const sparseDir=path.join(surveyRoot,"photogrammetry-reconstruction",sparseId);
  await mkdir(sparseDir,{recursive:true});
  await writeFile(path.join(sparseDir,"sparse-receipt.json"),JSON.stringify({
    job_id:sparseId,input_sha256:"1".repeat(64),model_sha256:model,registered:3,total:3
  }),{flag:"wx"});
  const surveyPoints=[{id:"K01",delta_m:[0,0,0],distance_m:0},
    {id:"K02",delta_m:[0.03,0,-0.04],distance_m:0.05},{id:"K03",delta_m:[0,0,0],distance_m:0}];
  const runs=["00000000-0000-4000-8000-000000000002","00000000-0000-4000-8000-000000000003"];
  for(const [i,job_id] of runs.entries()){
    const dir=path.join(surveyRoot,"photogrammetry-alignments",job_id);
    await mkdir(dir,{recursive:true});
    await writeFile(path.join(dir,"receipt.json"),JSON.stringify({job_id,sparse_id:sparseId,model_sha256:model,
      epsg:32648,vertical_datum:"Mốc khảo sát",control_count:4,check_count:3,xy_rmse:0.03/Math.sqrt(3),
      z_rmse:0.04/Math.sqrt(3),max_3d:0.05,rejected_controls:[],checkpoint_residuals:i===0?surveyPoints:undefined}),{flag:"wx"});
  }
  // Exercise the same form with a closed, native schema on the saved layer.
  await page.evaluate(async name=>{
    const invoke=window.__TAURI__.core.invoke;
    const [project]=await invoke("desktop_list");
    const root=await invoke("desktop_open",{id:project.id});
    try{
      const layers=await invoke("desktop_list_layers",{handle:root.handle});
      const child=await invoke("desktop_open_layer",{handle:root.handle,layer:layers.find(l=>l.name===name).id});
      try{
        await invoke("desktop_set_schema",{handle:child.handle,confirmed:true,fields:[
          {name:"name",kind:"text",required:true,max_length:48},
          {name:"rank",kind:"integer",required:true,min:1,max:5},
          {name:"verified",kind:"boolean",required:false},
        ]});
      }finally{await invoke("desktop_close",{handle:child.handle})}
    }finally{await invoke("desktop_close",{handle:root.handle})}
  },layerName);
  await command(page,"OPEN");
  const picker=page.getByRole("dialog",{name:"Mở dự án"});
  await picker.getByRole("textbox",{name:"Tìm dự án"}).fill(projectName);
  await picker.getByRole("button",{name:new RegExp(projectName)}).click();
  await expect(page.getByLabel("Quản lý lớp",{exact:true}).getByRole("button",{name:layerName,exact:true})).toBeVisible();
  await page.getByLabel("Quản lý lớp",{exact:true}).getByRole("button",{name:layerName,exact:true}).click();
  const ribbon = page.getByTestId("gis-ribbon");
  await ribbon.getByRole("button",{name:"Lớp",exact:true}).click();
  await page.getByRole("region",{name:"Menu Lớp",exact:true}).getByText("Bảng thuộc tính",{exact:true}).click();
  await expect(page.locator(".studio-attribute-host")).toBeVisible();
  assert.deepEqual(await readPoint(page),savedPoint);
  const form=page.locator(".studio-attributes");
  await expect(form.getByText("Thêm thuộc tính",{exact:true})).toHaveCount(0);
  await form.getByRole("button",{name:"Sửa thuộc tính",exact:true}).click();
  const edit=page.getByRole("dialog",{name:"Sửa biểu mẫu đối tượng",exact:true});
  const rank=edit.getByRole("textbox",{name:"rank",exact:true});
  await rank.fill("6");
  await expect(rank).toHaveAttribute("aria-invalid","true");
  await expect(rank).toHaveAccessibleDescription("Giá trị lớn nhất là 5.");
  await expect(edit.getByRole("button",{name:"Lưu toàn bộ thuộc tính"})).toBeDisabled();
  await edit.getByRole("button",{name:"Đóng",exact:true}).click();
  await edit.getByRole("button",{name:"Tiếp tục sửa"}).click();
  await expect(rank).toHaveValue("6");
  await edit.getByRole("button",{name:"Đóng",exact:true}).click();
  await edit.getByRole("button",{name:"Bỏ thay đổi"}).click();
  await expect(edit).toHaveCount(0);
  await form.getByRole("button",{name:"Sửa thuộc tính",exact:true}).click();
  await expect(rank).toHaveValue("2");
  await rank.fill("3");
  await edit.getByLabel("NULL verified",{exact:true}).uncheck();
  await edit.getByLabel("verified",{exact:true}).selectOption("false");
  assert.ok(Math.abs((await edit.boundingBox()).width-640)<2);
  await edit.getByText("Thuộc tính dạng JSON",{exact:true}).click();
  const jsonPreview=edit.getByRole("textbox",{name:/^Thuộc tính /});
  assert.equal(await jsonPreview.evaluate(input=>input.readOnly),true);
  assert.deepEqual(JSON.parse(await jsonPreview.inputValue()),{name:"Mốc đã kiểm tra",rank:3,verified:false});
  await edit.getByText("Thuộc tính dạng JSON",{exact:true}).click();
  const unobscured=await edit.evaluate(dialog=>[dialog.querySelector("header h2"),dialog.querySelector("footer button")].every(el=>{
    const r=el.getBoundingClientRect();const hit=document.elementFromPoint(r.left+r.width/2,r.top+r.height/2);
    return hit&&el.contains(hit);
  }));
  assert.ok(unobscured,"The map or dock intercepted the attribute editor header or save control");
  formLayout=await measureAttributeEditor(edit);
  if(process.env.OVG_STUDIO_EDIT_SCREENSHOT)await edit.screenshot({path:process.env.OVG_STUDIO_EDIT_SCREENSHOT});
  await page.context().setOffline(true);
  try{
    await expect.poll(()=>page.evaluate(()=>navigator.onLine)).toBe(false);
    await edit.getByRole("button",{name:"Lưu toàn bộ thuộc tính"}).click();
    await expect(edit).toHaveCount(0);
  }finally{await page.context().setOffline(false)}
  savedPoint=await readPoint(page);
  assert.deepEqual(savedPoint.attributes,{name:"Mốc đã kiểm tra",rank:3,verified:false});
  if(process.env.OVG_STUDIO_ATTRIBUTE_SCREENSHOT){
    await form.getByRole("textbox",{name:"Lọc bảng thuộc tính"}).fill(savedPoint.attributes.name);
    await expect(form.getByRole("cell",{name:savedPoint.id,exact:true})).toBeVisible();
    await form.screenshot({path:process.env.OVG_STUDIO_ATTRIBUTE_SCREENSHOT});
    await form.getByRole("textbox",{name:"Lọc bảng thuộc tính"}).clear();
  }
  console.log("PASS native attribute forms: named fields, numeric bounds, nullable boolean and typed GeoPackage save");
  await page.getByRole("button",{name:"Vẽ điểm",exact:true}).click();
  await page.locator("canvas.maplibregl-canvas:visible").click();
  const review=page.getByRole("button",{name:"Ghi đối tượng",exact:true});
  await review.click();
  const create=page.getByRole("dialog",{name:"Tạo đối tượng GIS"});
  const write=create.getByRole("button",{name:"Tạo đối tượng",exact:true});
  await expect(write).toBeDisabled();
  await create.getByRole("textbox",{name:"name",exact:true}).fill("Mốc mới");
  await create.getByRole("textbox",{name:"rank",exact:true}).fill("6");
  await expect(create.getByRole("alert")).toContainText("Giá trị lớn nhất là 5.");
  await create.getByRole("button",{name:"Trở lại bản đồ"}).click();
  await expect(form.locator("tbody tr")).toHaveCount(1);
  await page.getByTestId("gis-ribbon").getByRole("button",{name:"Dự án",exact:true}).click();
  await page.getByRole("region",{name:"Menu Dự án",exact:true}).getByText("Lưu dự án",{exact:true}).click();
  await expect(create.getByRole("textbox",{name:"name",exact:true})).toHaveValue("Mốc mới");
  await expect(create.getByRole("textbox",{name:"rank",exact:true})).toHaveValue("6");
  const footerReachable=await create.getByRole("button",{name:"Trở lại bản đồ"}).evaluate(button=>{
    const rect=button.getBoundingClientRect();
    return button.contains(document.elementFromPoint(rect.x+rect.width/2,rect.y+rect.height/2));
  });
  assert.ok(footerReachable,"The user must be able to click the footer without scrolling the map dock");
  if(process.env.OVG_STUDIO_CREATE_SCREENSHOT)await page.screenshot({path:process.env.OVG_STUDIO_CREATE_SCREENSHOT});
  await create.getByRole("textbox",{name:"rank",exact:true}).fill("4");
  await write.click();
  await expect(create).toHaveCount(0);
  await expect(form.locator("tbody tr")).toHaveCount(2);
  console.log("PASS required attributes on a new point: draft retained across map review, single native create");
  await page.getByRole("navigation",{name:"Phân hệ nghiệp vụ"}).getByRole("button",{name:"Flycam",exact:true}).click();
  await page.getByRole("button",{name:"Báo cáo kiểm tra độ chính xác"}).click();
  await page.getByText(/Sai số từng điểm.*K02/).click();
  const errors=page.getByRole("table",{name:/Sai số điểm kiểm tra/});
  await expect(errors.getByRole("rowheader")).toHaveText(["K02","K01","K03"]);
  await expect(errors.getByRole("row").nth(1).getByRole("cell")).toHaveText(["0.030","0.000","-0.040","0.050"]);
  await page.getByLabel("Đối chiếu với").selectOption(runs[1]);
  await expect(page.getByText(/Báo cáo này chỉ lưu số liệu tổng hợp/)).toBeVisible();
  await errors.getByRole("row").nth(1).scrollIntoViewIfNeeded();
  // Flycam now fills the workbench, so "wider than the dock" no longer proves anything: the report must be a
  // top-layer window sized from the Studio window (min(52rem, 100vw - 24px)), not from the panel it was opened in.
  const windowSized=await errors.evaluate(table=>{const d=table.closest("dialog");if(!d?.matches(":modal"))return false;
    const want=Math.min(52*parseFloat(getComputedStyle(document.documentElement).fontSize),innerWidth-24);return Math.abs(d.getBoundingClientRect().width-want)<=2});
  assert.ok(windowSized,"The report must use the Studio window rather than the inspector's width");
  if(process.env.OVG_STUDIO_RESIDUAL_SCREENSHOT)await page.screenshot({path:process.env.OVG_STUDIO_RESIDUAL_SCREENSHOT});
  console.log("PASS native Flycam report: reopened named checkpoint errors from disk and compared a legacy receipt");
});
console.log("PASS Windows WebView2 with native Rust IPC: point created on map, identical UUID, revision and coordinates after save, process restart and reopen via ATTR and ribbon");
await withStudio(async page => {
  // The OS remains connected. Only this fresh QA process's WebView2 context has
  // network access emulated offline, before opening its saved local project.
  await expect.poll(()=>page.evaluate(()=>navigator.onLine)).toBe(false);
  await command(page,"OPEN");
  const picker=page.getByRole("dialog",{name:"Mở dự án"});
  await picker.getByRole("textbox",{name:"Tìm dự án"}).fill(projectName);
  await picker.getByRole("button",{name:new RegExp(projectName)}).click();
  const layers=page.getByLabel("Quản lý lớp",{exact:true});
  await expect(layers.getByRole("button",{name:layerName,exact:true})).toBeVisible();
  await layers.getByRole("button",{name:layerName,exact:true}).click();
  await command(page,"ATTR");
  const attributes=page.locator(".studio-attributes");
  await attributes.getByRole("textbox",{name:"Lọc bảng thuộc tính"}).fill(savedPoint.attributes.name);
  assert.deepEqual(await readPoint(page),savedPoint,
    "Offline reopen must preserve the saved typed feature, UUID, revision and geometry");
  await expect.poll(()=>page.evaluate(()=>navigator.onLine)).toBe(false);
  console.log("PASS fresh native process: saved typed GeoPackage reopened through Rust IPC with WebView2 offline before project open");
},{offline:true});

await withStudio(async page => {
  const {first, second, occupied}=await page.evaluate(async()=>{
    const invoke=window.__TAURI__.core.invoke;
    const first=(await invoke("unified_create")).id;
    const second=(await invoke("unified_create")).id;
    const occupied=(await invoke("unified_open",{id:second})).handle;
    return {first,second,occupied};
  });
  const modes=page.getByRole("navigation",{name:"Phân hệ nghiệp vụ"});
  await modes.getByRole("button",{name:"CAD",exact:true}).click();
  const picker=page.getByRole("dialog",{name:"Mở dự án"});
  const search=picker.getByRole("textbox",{name:"Tìm dự án"});
  async function choose(id){
    await search.fill(id);
    await expect(picker.locator(".ovg-ws-card")).toHaveCount(1);
    await search.press("Enter");
  }
  await command(page,"OPEN");await choose(first);
  await expect(picker).toHaveCount(0);
  await expect(page.getByTitle(first,{exact:true})).toBeVisible();
  await command(page,"OPEN");await choose(second);
  await expect(picker.getByRole("alert")).toContainText("RESOURCE_LIMIT");
  await search.press("Escape");
  await expect(page.getByTitle(first,{exact:true})).toBeVisible();
  await page.evaluate(handle=>window.__TAURI__.core.invoke("unified_close",{handle}),occupied);
  await command(page,"OPEN");await choose(second);
  await expect(page.getByTitle(second,{exact:true})).toBeVisible();
  // Opening the former project again must succeed once its UI session has closed.
  await modes.getByRole("button",{name:"Plugin",exact:true}).click();
  await command(page,"OPEN");await choose(first);
  await expect(picker).toHaveCount(0);
  const free=await page.evaluate(async id=>{
    const invoke=window.__TAURI__.core.invoke;
    const opened=await invoke("unified_open",{id});
    await invoke("unified_close",{handle:opened.handle});
    return opened.id;
  },second);
  assert.equal(free,second);
});
console.log("PASS Windows WebView2 SQLite project switch via CAD and Plugin, including occupied target and handle release");
await withStudio(async page=>{
  const {id,total}=await page.evaluate(async()=>{
    const invoke=window.__TAURI__.core.invoke;
    const {id}=await invoke("unified_create");
    const {handle}=await invoke("unified_open",{id});
    try{
      for(const name of ["Đường tỉnh","Mốc khảo sát"]){
        const {revision}=await invoke("unified_catalog",{handle});
        await invoke("unified_add_layer",{handle,name,expected:revision});
      }
      return {id,total:(await invoke("unified_catalog",{handle})).layers.length};
    }finally{await invoke("unified_close",{handle});}
  });
  await page.getByRole("navigation",{name:"Phân hệ nghiệp vụ"}).getByRole("button",{name:"Plugin",exact:true}).click();
  const market=page.getByRole("region",{name:"Chợ ứng dụng"});
  const catalogSearch=market.getByRole("searchbox",{name:"Tìm ứng dụng"});
  await market.getByRole("tab",{name:"Chưa cài",exact:true}).click();
  await catalogSearch.fill("khong co plugin nay");
  await expect(market.getByRole("group",{name:"Danh sách plugin"}).getByRole("button")).toHaveCount(0);
  await market.getByRole("button",{name:"Xóa bộ lọc"}).press("Enter");
  await expect(catalogSearch).toBeFocused();
  await expect(catalogSearch).toHaveValue("");
  await expect(market.getByRole("tab",{name:"Tất cả",exact:true})).toHaveAttribute("aria-selected","true");
  await catalogSearch.fill("kiem tra du an");
  await market.getByText("Quyền khai báo (1)",{exact:true}).click();
  await expect(market.getByText("ext.workspace_inspection.read",{exact:true})).toBeVisible();
  await market.getByRole("button",{name:"Mở dự án để chạy lệnh"}).click();
  const search=page.getByRole("dialog",{name:"Mở dự án"}).getByRole("textbox",{name:"Tìm dự án"});
  await search.fill(id);await expect(page.locator(".ovg-ws-card")).toHaveCount(1);await search.press("Enter");
  await market.getByRole("button",{name:"Thẻ",exact:true}).click();
  const schema=market.getByRole("button",{name:"Kiểm tra schema",exact:true});
  const consent=page.getByRole("dialog",{name:"Xác nhận",exact:true});
  await schema.click();await consent.getByRole("button",{name:"Hủy",exact:true}).click();
  await expect(market.getByRole("table"),"Dismissing consent must leave no schema table").toHaveCount(0);
  await schema.click();await consent.getByRole("button",{name:"Đồng ý",exact:true}).click();
  await expect(market.getByRole("table").getByRole("cell",{name:"Đường tỉnh",exact:true})).toBeVisible();
  await expect(market.getByRole("table").getByRole("cell",{name:"Mốc khảo sát",exact:true})).toBeVisible();
  await catalogSearch.fill("xyz-khong-co");
  await expect(market.getByRole("table"),"Filtering out the plugin must hide its result").toHaveCount(0);
  await market.getByRole("button",{name:"Xóa bộ lọc"}).press("Enter");
  await expect(catalogSearch).toBeFocused();
  await expect(market.getByRole("button",{name:"Thẻ",exact:true})).toHaveAttribute("aria-pressed","true");
  await expect(market.getByRole("table").getByRole("cell",{name:"Mốc khảo sát",exact:true})).toBeVisible();
  await market.getByRole("button",{name:"Danh sách",exact:true}).click();
  await market.getByRole("button",{name:"Tổng quan dự án",exact:true}).click();await consent.getByRole("button",{name:"Đồng ý",exact:true}).click();
  const result=market.getByRole("region",{name:"Tổng quan dự án"});
  await expect(result.getByText("Lớp dữ liệu",{exact:true})).toBeVisible();
  assert.equal(await result.locator("dd").first().innerText(),String(total));
});
console.log("PASS native Studio catalog before project open, permission disclosure, consent and actual SQLite schema in card and list views");
if (process.env.OVG_STUDIO_OGRINFO) {
  const [project] = await readdir(store,{withFileTypes:true});
  assert.ok(project?.isDirectory());
  const layerRoot=path.join(store,project.name,"layers");
  const layers=(await readdir(layerRoot,{withFileTypes:true})).filter(entry=>entry.isDirectory());
  assert.equal(layers.length,1);
  const folder=path.join(layerRoot,layers[0].name);
  assert.equal(JSON.parse(await readFile(path.join(folder,"layer.json"),"utf8")).name,layerName);
  const result=execFileSync(process.env.OVG_STUDIO_OGRINFO,
    ["-ro","-json","-features",path.join(folder,"workspace.gpkg"),"features"],{encoding:"utf8",windowsHide:true});
  const [layer]=JSON.parse(result).layers;
  assert.match(layer.geometryFields[0].coordinateSystem.wkt,/ID\["EPSG",4326\]\s*\]$/);
  assert.equal(layer.features.length,2);
  const feature=layer.features.find(f=>f.properties.stable_id===savedPoint.id);
  const created=layer.features.find(f=>f.properties.stable_id!==savedPoint.id);
  const raw=created.properties.attributes;
  assert.deepEqual(typeof raw==="string"?JSON.parse(raw):raw,{name:"Mốc mới",rank:4});
  assert.equal(String(created.properties.revision),"1");
  assert.equal(created.geometry.type,"Point");
  assert.equal(feature.properties.stable_id,savedPoint.id);
  assert.equal(String(feature.properties.revision),savedPoint.revision);
  const attributes=feature.properties.attributes;
  assert.deepEqual(typeof attributes==="string"?JSON.parse(attributes):attributes,savedPoint.attributes);
  assert.equal(feature.geometry.type,"Point");
  assert.equal(feature.geometry.coordinates.length,2);
  feature.geometry.coordinates.forEach((v,i)=>assert.ok(Math.abs(v-savedPoint.geometry.coordinates[i])<1e-11));
  if(process.env.OVG_STUDIO_POINT_FIXTURE)await writeFile(process.env.OVG_STUDIO_POINT_FIXTURE,JSON.stringify({type:"Feature",id:savedPoint.id,properties:savedPoint.attributes,geometry:feature.geometry,formLayout}));
  console.log("PASS independent OGR read of native GeoPackage: EPSG:4326, feature UUID, revision and point coordinates");
}
