import assert from "node:assert/strict";
import {mkdir,readFile} from "node:fs/promises";
import {join} from "node:path";
import {createServer} from "vite";
import {chromium, expect} from "@playwright/test";

// Real Studio editor with a synthetic three-camera calibration target and local IPC fixture.
const fixture = `
import React from 'react';
import {createRoot} from 'react-dom/client';
import Editor from '/src/desktop/PhotoGcpEditor.tsx';
import Pipeline from '/src/desktop/PhotoPipeline.tsx';
import '/src/style.css';
import '/src/design-system.css';
import '/src/desktop/desktop.css';
import '/src/desktop/studio.css';
const cameras=[1,2,3].map(id=>({id,name:'Flight-'+id+'.jpg',width:800,height:600}));
const model='7'.repeat(64);
const marks=['G01','K01'].map((id,i)=>({id,role:i?'checkpoint':'control',target:[500000+i,1200000+i,10],sigma_m:0.03,
  images:[1,2,3].map(view_id=>({view_id,pixel:[200+i*200,150+i*150],sigma_px:1}))}));
let draft={version:1,model_sha256:model,epsg:'32648',datum:'Mốc thử',threshold:'0.1',marks};
if(location.search==='?quality')draft.marks.push({...structuredClone(marks[0]),id:'G02',images:marks[0].images.slice(1)},
 {...structuredClone(marks[1]),id:'K07',images:marks[1].images.slice(2)});
if(location.search==='?export')draft.marks=Array.from({length:6},(_,i)=>({...structuredClone(marks[i%2]),id:'M'+i,role:i<3?'control':'checkpoint'}));
const canvas=document.createElement('canvas');canvas.width=800;canvas.height=600;
const ctx=canvas.getContext('2d');ctx.fillStyle='#c4c7c6';ctx.fillRect(0,0,800,600);
for(let row=0;row<12;row++)for(let col=0;col<16;col++){
  if((row+col)%2===0){ctx.fillStyle='#697270';ctx.fillRect(col*50,row*50,50,50);}
}
const bytes=await (await new Promise(resolve=>canvas.toBlob(resolve,'image/jpeg'))).arrayBuffer();
window.__TAURI__={core:{invoke:async(command,args)=>{
  if(command==='desktop_capabilities')return {photo_sparse:true,photo_dense:false};
  if(command==='desktop_photo_sparse_list')return [{job_id:'flight',model_sha256:model,registered:3,total:4},{job_id:'other',model_sha256:'8'.repeat(64),registered:2,total:5}];
  if(command==='desktop_photo_products')return [];
  if(command==='desktop_photo_alignments'){
   const residuals=[['K05',[0,0,0.010]],['K07',[0.048,0,-0.063]],['K06',[0.003,0.004,0]]]
    .map(([id,delta_m])=>({id,delta_m,distance_m:Math.hypot(...delta_m)}));
   const run={job_id:'alignment',sparse_id:'flight',model_sha256:model,epsg:32648,vertical_datum:'Mốc thử',control_count:4,check_count:3,
    xy_rmse:Math.hypot(0.048,0.003,0.004)/Math.sqrt(3),z_rmse:Math.hypot(0.010,0.063)/Math.sqrt(3),
    max_3d:residuals[1].distance_m,checkpoint_residuals:residuals,rejected_controls:['G02','G08','K01']};
   return [run,{...run,job_id:'second',checkpoint_residuals:undefined,check_count:5,xy_rmse:0.024,vertical_datum:'Mốc khác',rejected_controls:[]},
    {...run,job_id:'stale',model_sha256:'9'.repeat(64)}];
  }
  if(command==='desktop_photo_gcp_draft')return location.search==='?new'?null:structuredClone(draft);
  if(command==='desktop_photo_cameras')return cameras;
  if(command==='desktop_photo_camera_image')return bytes;
  if(command==='desktop_photo_save_gcp_draft'){draft=structuredClone(args.draft);window.savedDraft=draft;return;}
  throw Error(command);
}}};
const noop=()=>{};
createRoot(document.getElementById('root')).render(location.search==='?quality'
  ?React.createElement(Pipeline,{handle:'survey',hasDataset:true,blocked:false,onBusy:noop,onPreview:noop})
  :React.createElement(Editor,{handle:'survey',sparse:{job_id:'flight',model_sha256:model}}));
`;
const server=await createServer({server:{host:"127.0.0.1",port:Number(process.env.OVG_PHOTO_TEST_PORT??0),strictPort:true},
  plugins:[{name:"photo-marker-fixture",resolveId(id){if(id==="/photo-fixture.js")return "\0photo-fixture";},
    load(id){if(id==="\0photo-fixture")return fixture;},configureServer(s){s.middlewares.use("/survey.html",(_req,res)=>{
      res.setHeader("Content-Type","text/html; charset=utf-8");
      res.end('<!doctype html><html lang="vi"><meta charset="utf-8"><title>Điểm đo ảnh · Studio</title><body class="ovg-desktop"><main id="root"></main><script type="module" src="/photo-fixture.js"></script></body></html>');
    });}}]});
await server.listen();
const origin="http://127.0.0.1:"+server.httpServer.address().port;
if(process.env.OVG_PHOTO_TEST_SERVE)console.log(origin+"/survey.html");
else {
 const browser=await chromium.launch({headless:true});
 try {
  const page=await browser.newPage({viewport:{width:1366,height:850}});
  await page.goto(origin+"/survey.html");
  await page.getByRole("button",{name:"Mở trình xem ảnh và GCP"}).click();
  await expect(page.getByAltText("Ảnh đã khử méo")).toBeVisible();
  const capture=async name=>{if(process.env.OVG_PHOTO_SCREENSHOTS){await mkdir(process.env.OVG_PHOTO_SCREENSHOTS,{recursive:true});
    await page.screenshot({path:join(process.env.OVG_PHOTO_SCREENSHOTS,name+".png")});}};
  const check=page.getByRole("button",{name:"Kiểm tra độc lập K01 trên ảnh"});
  await check.click();
  await expect(page.getByLabel("Điểm đang sửa")).toHaveValue("1");
  await check.press("ArrowRight");
  await check.press("Shift+ArrowDown");
  await expect(page.getByLabel("Vị trí trên ảnh")).toHaveText("X 401.00 · Y 310.00 px");
  await capture("photo-markers");
  await page.getByRole("button",{name:"Ảnh sau"}).click();
  await expect(page.getByLabel("Vị trí trên ảnh")).toHaveText("X 400.00 · Y 300.00 px");
  page.once("dialog",d=>d.dismiss());
  await page.getByRole("button",{name:"Bỏ dấu trên ảnh này"}).click();
  await expect(check).toBeVisible();
  page.once("dialog",d=>d.accept());
  await page.getByRole("button",{name:"Bỏ dấu trên ảnh này"}).click();
  await expect(check).toHaveCount(0);
  await expect(page.getByText("2 ảnh đã đánh dấu · Cần thêm 1 ảnh")).toBeVisible();
  await page.getByLabel("Điểm đang sửa").selectOption("0");
  await page.getByLabel("Tìm tên ảnh").fill("Flight-1");
  await page.getByRole("button",{name:/Flight-1.jpg/}).click();
  await page.getByRole("button",{name:"Xuất JSON GCP"}).click();
  await expect(page.getByText("Cần thêm 2 điểm kiểm tra độc lập.")).toBeVisible();
  await page.getByRole("button",{name:"K01 · Cần đánh dấu thêm 1 ảnh."}).click();
  await expect(page.getByLabel("Điểm đang sửa")).toHaveValue("1");
  await expect(page.getByLabel("Điểm đang sửa")).toBeFocused();
  await expect(page.getByRole("button",{name:/Flight-2.jpg/})).toHaveAttribute("aria-pressed","true");
  await expect(page.getByRole("button",{name:"Đặt dấu tại tâm ảnh"})).toBeEnabled();
  await page.getByRole("checkbox",{name:"Chỉ ảnh đã đánh dấu K01"}).check();
  await expect(page.getByRole("button",{name:/Flight-2.jpg/})).toHaveCount(0);
  await page.getByRole("button",{name:"Lưu bản nháp"}).click();
  const draft=await page.evaluate(()=>window.savedDraft);
  assert.deepEqual(draft.marks[0].images.map(i=>i.view_id),[1,2,3]);
  assert.deepEqual(draft.marks[1].images.map(i=>i.view_id),[1,3]);
  assert.deepEqual(draft.marks[1].images[0].pixel,[401,310]);
  await page.getByText("Nhập bảng mốc từ sổ đo",{exact:true}).click();
  const templateDownload=page.waitForEvent("download");
  await page.getByRole("link",{name:"Tải bảng mẫu (.tsv)"}).click();
  const template=await templateDownload;
  assert.equal(template.suggestedFilename(),"mau-moc-khao-sat.tsv");
  assert.ok((await readFile(await template.path(),"utf8")).startsWith("\uFEFFid\trole\tE\tN\tZ\tsigma_m\n"));
  const table=page.getByLabel("Bảng mốc (tab)");
  const header="id\trole\tE\tN\tZ\tsigma_m\n";
  const first="K01\tcheckpoint\t500010\t1200020\t16.8\t0.04";
  const apply=page.getByRole("button",{name:"Áp dụng bảng vào bản nháp"});
  await table.fill(header+first+"\n"+first);
  await expect(page.getByRole("alert")).toContainText("Dòng 3");
  await expect(apply).toBeDisabled();
  await table.fill(header+first+"\nK02\tcontrol\t500030\t1200030\t\t0.02");
  await expect(apply).toBeDisabled();
  await table.fill(header+first+"\nK02\tcontrol\t500030\t1200030\t18\t0.02");
  await expect(page.getByText("1 mốc mới · 1 mốc cập nhật")).toBeVisible();
  await capture("photo-reference-import");
  await apply.click();
  await page.getByRole("button",{name:"Lưu bản nháp"}).click();
  const imported=await page.evaluate(()=>window.savedDraft);
  assert.deepEqual(imported.marks[0],draft.marks[0]);
  assert.deepEqual(imported.marks[1],{...draft.marks[1],target:[500010,1200020,16.8],sigma_m:0.04});
  assert.deepEqual(imported.marks[2],{id:"K02",role:"control",target:[500030,1200030,18],sigma_m:0.02,images:[]});
  const book=process.env.OVG_PHOTO_MOBILE_BOOK?JSON.parse(await readFile(process.env.OVG_PHOTO_MOBILE_BOOK,"utf8")):
    {type:"FeatureCollection",features:[
      {type:"Feature",geometry:{type:"Point",coordinates:[105.0002,10.85]},properties:{name:"K01",altitude_m:81,accuracy_m:6.5,photo_ref_version:1,photo_id:"K01",photo_role:"checkpoint",photo_epsg:32648,photo_datum:"Mốc thử",photo_e:500021.125,photo_n:1200031.25,photo_z:17.125,photo_sigma_m:0.025}},
      {type:"Feature",geometry:{type:"Point",coordinates:[105.0002,10.85]},properties:{name:"GPS only"}}]};
  const file=page.getByLabel("Mở GeoJSON từ Mobile");
  const selectBook=async b=>file.setInputFiles({name:"khao-sat.geojson",mimeType:"application/geo+json",buffer:Buffer.from(JSON.stringify(b))});
  const mixed=structuredClone(book);
  if(!mixed.features.some(f=>f.properties.photo_ref_version===undefined))
    mixed.features.push({type:"Feature",geometry:{type:"Point",coordinates:[105,11]},properties:{name:"GPS only"}});
  const wrong=structuredClone(mixed);
  wrong.features.find(f=>f.properties.photo_ref_version).properties.photo_datum="Mốc khác";
  await selectBook(wrong);
  await expect(page.getByRole("alert")).toContainText("Mốc khác");
  await expect(apply).toBeDisabled();
  const wrongZone=structuredClone(book);
  wrongZone.features.find(f=>f.properties.photo_ref_version).properties.photo_epsg=32649;
  await selectBook(wrongZone);
  await expect(page.getByRole("alert")).toContainText("EPSG:32649");
  await expect(apply).toBeDisabled();
  const gpsOnly=structuredClone(book);
  const props=gpsOnly.features.find(f=>f.properties.photo_ref_version).properties;
  delete props.photo_sigma_m;
  props.accuracy_m=6.5;
  await selectBook(gpsOnly);
  await expect(page.getByRole("alert")).toContainText("độ lệch chuẩn");
  await expect(apply).toBeDisabled();
  await selectBook(mixed);
  await expect(page.getByText("1 đối tượng ngoài sổ mốc được bỏ qua.")).toBeVisible();
  await selectBook(book);
  await expect(page.getByText("0 mốc mới · 1 mốc cập nhật")).toBeVisible();
  await page.getByText("Xem số liệu từng mốc",{exact:true}).click();
  await expect(page.getByText("Z 17.125 m · σ 0.025 m")).toBeVisible();
  await capture("photo-mobile-book");
  await apply.click();
  await page.getByRole("button",{name:"Lưu bản nháp"}).click();
  const fromMobile=await page.evaluate(()=>window.savedDraft);
  assert.deepEqual(fromMobile.marks[1],{...imported.marks[1],target:[500021.125,1200031.25,17.125],sigma_m:0.025});
  console.log("PASS Mobile GeoJSON survey reference with independent height, uncertainty, role and preserved image observations");
  console.log("PASS atomic reference table import and preservation of measured photo coordinates");
  console.log("PASS selection, nudging, observation filters, removal and saved draft on three synthetic cameras");
  await page.goto(origin+"/survey.html?quality");
  const report=page.getByRole("button",{name:"Báo cáo kiểm tra độ chính xác",exact:true});
  await report.click();
  await expect(page.getByText("0.079 m",{exact:true})).toBeVisible();
  const worst=page.getByText(/Sai số từng điểm.*K07/);
  await worst.click();
  const points=page.getByRole("table",{name:/Sai số điểm kiểm tra/});
  await expect(points.getByRole("rowheader")).toHaveText(["K07","K05","K06"]);
  await expect(points.getByRole("row").nth(1).getByRole("cell")).toHaveText(["0.048","0.000","-0.063","0.079"]);
  await points.getByRole("button",{name:"Xem điểm kiểm tra K07 trong bản nháp"}).click();
  await expect(page.getByLabel("ID",{exact:true})).toHaveValue("K07");
  await expect(page.getByRole("button",{name:/Flight-3.jpg/})).toHaveAttribute("aria-pressed","true");
  await expect(page.getByRole("button",{name:"Kiểm tra độc lập K07 trên ảnh"})).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByText("G08",{exact:true})).toBeVisible();
  const reviewControl=id=>page.getByRole("button",{name:"Xem mốc "+id+" trong bản nháp",exact:true});
  await reviewControl("G08").click();
  await expect(page.getByText(/Bản nháp hiện tại không có mốc G08/)).toBeVisible();
  await reviewControl("K01").click();
  await expect(page.getByText(/K01 hiện là điểm kiểm tra độc lập/)).toBeVisible();
  await expect(page.getByRole("dialog",{name:"Trình xem ảnh khảo sát"})).toHaveCount(0);
  await page.getByRole("button",{name:"Đóng báo cáo"}).click();
  await page.getByRole("button",{name:"Mở trình xem ảnh và GCP"}).click();
  await page.getByLabel("Tìm tên ảnh").fill("Flight-1");
  await page.getByRole("button",{name:"Đóng",exact:true}).click();
  await report.click();
  const rejected=reviewControl("G02");
  await rejected.focus();await rejected.press("Enter");
  await expect(page.getByLabel("Điểm đang sửa")).toBeFocused();
  await expect(page.getByLabel("ID",{exact:true})).toHaveValue("G02");
  await expect(page.getByLabel("Chỉ ảnh đã đánh dấu G02")).toBeChecked();
  await expect(page.getByRole("button",{name:/Flight-1.jpg/})).toHaveCount(0);
  await expect(page.getByRole("button",{name:/Flight-2.jpg/})).toHaveAttribute("aria-pressed","true");
  const onPhoto=page.getByRole("button",{name:"Khống chế G02 trên ảnh"});
  await expect(onPhoto).toBeVisible();
  const savePoint=page.getByRole("button",{name:"Lưu bản nháp"});
  await expect(savePoint).toBeDisabled();
  await onPhoto.press("ArrowRight");
  await savePoint.click();
  const corrected=await page.evaluate(()=>window.savedDraft.marks.find(m=>m.id==="G02").images);
  assert.deepEqual(corrected.map(({view_id,pixel})=>[view_id,...pixel]),[[2,201,150],[3,200,150]]);
  await page.keyboard.press("Escape");
  await expect(rejected).toBeFocused();
  const compare=page.getByLabel("Đối chiếu với");
  await expect(compare.locator("option")).toHaveCount(2);
  await compare.selectOption("second");
  const results=page.getByRole("table",{name:"Độ chính xác theo lần căn chỉnh"});
  const values=title=>results.getByRole("row").filter({has:page.getByRole("rowheader",{name:title,exact:true})}).getByRole("cell");
  await expect(values("Điểm kiểm tra độc lập")).toHaveText(["3","5"]);
  await expect(values("RMSE mặt bằng (XY)")).toHaveText(["0.028 m","0.024 m"]);
  await expect(page.getByText(/second · Báo cáo này chỉ lưu số liệu tổng hợp/)).toBeVisible();
  await expect(values("Hệ tọa độ · mốc cao độ")).toHaveText(["EPSG:32648 · Mốc thử","EPSG:32648 · Mốc khác"]);
  await page.setViewportSize({width:360,height:820});
  assert.ok(await results.evaluate(t=>t.parentElement.getBoundingClientRect().right<=window.innerWidth));
  await page.setViewportSize({width:1366,height:850});
  await capture("photo-quality");
  const downloading=page.waitForEvent("download");
  await page.getByRole("button",{name:"Tải báo cáo lần đang chọn"}).click();
  const download=await downloading;
  const quality=JSON.parse(await readFile(await download.path(),"utf8"));
  assert.equal(quality.unit,"metre");
  assert.equal(quality.alignment.model_sha256,quality.sparse.model_sha256);
  assert.equal(quality.alignment.sparse_id,quality.sparse.job_id);
  assert.ok(Math.abs(quality.alignment.max_3d-Math.hypot(0.048,0.063))<1e-12);
  assert.deepEqual(quality.alignment.checkpoint_residuals[1].delta_m,[0.048,0,-0.063]);
  assert.deepEqual(quality.alignment.rejected_controls,["G02","G08","K01"]);
  await compare.selectOption("");
  await expect(values("Điểm kiểm tra độc lập")).toHaveText(["3"]);
  await page.getByRole("button",{name:"Đóng báo cáo"}).click();
  await expect(report).toBeFocused();
  await page.getByLabel("Mô hình thưa").selectOption("other");
  await expect(report).toHaveCount(0);
  await expect(page.getByRole("button",{name:"Tạo sản phẩm",exact:true})).toBeDisabled();
  console.log("PASS rejected control review, one-image draft correction, same-model report comparison and single-run JSON export");
  await page.goto(origin+"/survey.html?export");
  await page.getByRole("button",{name:"Mở trình xem ảnh và GCP"}).click();
  await expect(page.getByLabel("Điểm đang sửa").locator("option")).toHaveCount(6);
  const fileReady=page.waitForEvent("download");
  await page.getByRole("button",{name:"Xuất JSON GCP"}).click();
  const payload=JSON.parse(await readFile(await (await fileReady).path(),"utf8"));
  assert.equal(payload.marks.length,6);
  assert.equal(payload.marks.filter(m=>m.role==="checkpoint").length,3);
  assert.equal(payload.epsg,32648);
  console.log("PASS marker diagnostics, focus recovery and export of a complete six-marker reference file");
  await page.goto(origin+"/survey.html?new");
  await page.getByRole("button",{name:"Mở trình xem ảnh và GCP"}).click();
  await page.getByText("Hệ tọa độ và ngưỡng kiểm tra",{exact:true}).click();
  const epsg=page.getByLabel("EPSG",{exact:true});
  await expect(epsg).toHaveValue("");
  await expect(page.getByRole("button",{name:"Lưu bản nháp"})).toBeDisabled();
  await page.getByText("Nhập bảng mốc từ sổ đo",{exact:true}).click();
  await page.getByLabel("Bảng mốc (tab)").fill(header+first);
  await page.getByLabel("Datum cao độ").fill("Mốc khảo sát");
  await expect(apply).toBeDisabled();
  await epsg.fill("32755");
  await expect(apply).toBeEnabled();
  await apply.click();
  await page.getByRole("button",{name:"Lưu bản nháp"}).click();
  assert.equal((await page.evaluate(()=>window.savedDraft)).epsg,"32755");
  console.log("PASS new survey requires a supplied metric frame before importing reference coordinates");
 } finally {await browser.close();await server.close();}
}
