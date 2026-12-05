import {chromium, expect} from "@playwright/test";
import {createServer} from "vite";
import {readFile} from "node:fs/promises";

// The E10 differential harness supplies an authenticated disposable project.
const {OVG_IMPORT_ORG:org, OVG_IMPORT_PROJECT:project, OVG_IMPORT_SESSION:session,
  OVG_CAD_INPUT:file, OPENVIETGIS_API_PROXY_PORT:port} = process.env;
if (!org || !project || !session || !file || !port) throw Error("Missing local CAD fixture");
const server=await createServer({server:{host:"127.0.0.1",port:0}});
let browser;
try {
  await server.listen();
  const origin="http://127.0.0.1:"+server.httpServer.address().port;
  browser=await chromium.launch();
  const context=await browser.newContext({viewport:{width:1280,height:900},serviceWorkers:"block"});
  await context.addCookies([{name:"ovg_session",value:session,url:origin,httpOnly:true}]);
  const page=await context.newPage();
  await page.goto(origin+"/app/organizations/"+org+"/projects/"+project+"/spatial",{waitUntil:"domcontentloaded"});
  const command=page.getByRole("textbox",{name:"Dòng lệnh GIS"});
  await command.fill("DXF",{timeout:35000});
  await command.press("Enter");
  const panel=page.getByRole("region",{name:"Kiểm tra và nhập DXF"});
  const choose=panel.getByLabel(/Tệp DXF/);
  const crs=panel.getByLabel(/Tôi đã xác minh/);
  const inspect=panel.getByRole("button",{name:"Kiểm tra bản vẽ"});
  await choose.setInputFiles(file);
  await panel.getByLabel("Đơn vị bản vẽ").selectOption("meter");
  await panel.getByLabel(/CRS mặt phẳng/).selectOption("3857");
  await crs.check();
  await panel.getByLabel("Tên lớp dữ liệu mới").fill("Mốc DXF nghiệm thu");
  await inspect.click();
  const publish=panel.getByRole("button",{name:"Xác nhận nhập và tạo lớp mới"});
  await expect(publish).toBeDisabled();
  await panel.getByText("Đối tượng bị loại hoặc xấp xỉ (26)",{exact:true}).click();
  await expect(panel.getByRole("table")).toContainText("Chú thích");
  await expect(panel.getByRole("table").getByRole("row")).toHaveCount(26);
  await panel.getByRole("button",{name:"Sau",exact:true}).click();
  await expect(panel.getByRole("table").getByRole("row")).toHaveCount(2);
  await expect(panel.getByText("26–26 / 26",{exact:true})).toBeVisible();
  await panel.getByLabel(/Tôi chấp nhận/).check();
  await expect(publish).toBeEnabled();
  await choose.setInputFiles({name:"Mốc-thay-thế.dxf",mimeType:"application/dxf",buffer:await readFile(file)});
  await expect(crs).not.toBeChecked();
  await expect(inspect).toBeDisabled();
  await expect(publish).toHaveCount(0);
  await crs.check();
  await inspect.click();
  await expect(publish).toBeDisabled();
  await panel.getByLabel(/Tôi chấp nhận/).check();
  const submitted=page.waitForResponse(r=>r.url().endsWith("/cad/import")&&r.request().method()==="POST");
  await publish.click();
  const response=await submitted;
  expect(response.status()).toBe(201);
  const result=await response.json();
  await expect(panel.getByRole("status")).toContainText("Đã tạo lớp");
  const endpoint=origin+"/api/v1/organizations/"+org+"/projects/"+project+"/layers/"+result.layer_id;
  const meta=await (await context.request.get(endpoint)).json();
  const read=await context.request.get(endpoint+"/features",{params:{content_revision:meta.source.content_revision,schema_revision:meta.source.schema_revision,limit:10}});
  expect(read.status()).toBe(200);
  const features=await read.json();
  const items=features.features??features.items;
  expect(items.map(f=>f.id??f.feature_id).sort()).toEqual(["dxf_1","dxf_2"]);
  console.log("PASS Chromium DXF inspection, paged omitted handles, file-change reset, explicit acknowledgement and published features");
} finally {
  await browser?.close();
  await server.close();
}
