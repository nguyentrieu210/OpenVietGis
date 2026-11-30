import {chromium, expect} from "@playwright/test";
import {createServer} from "vite";
import {join} from "node:path";

const {OVG_HN_ORG:org, OVG_HN_PROJECT:project, OVG_HN_SESSION:session,
  OVG_HN_DOWNLOADS:downloads, OPENVIETGIS_API_PROXY_PORT:port} = process.env;
if (!org || !project || !session || !downloads || !port) throw Error("Missing disposable E15 project");
const server = await createServer({server:{host:"127.0.0.1", port:0}});
let browser;
try {
  await server.listen();
  const origin = "http://127.0.0.1:" + server.httpServer.address().port;
  browser = await chromium.launch();
  const context = await browser.newContext({viewport:{width:1440,height:900}, serviceWorkers:"block"});
  await context.addCookies([{name:"ovg_session", value:session, url:origin, httpOnly:true}]);
  const page = await context.newPage();
  await page.goto(origin + "/app/organizations/" + org + "/projects/" + project + "/spatial",
    {waitUntil:"domcontentloaded"});
  await page.getByRole("button",{name:"Plugin",exact:true}).click({timeout:35000});
  await page.getByRole("button",{name:/Quản lý.*đánh số nhà/}).click();
  await page.getByRole("menuitemcheckbox",{name:"Mở không gian",exact:true}).click();
  await page.getByRole("button",{name:"Nghiệp vụ số nhà",exact:true}).click();
  await page.getByRole("button",{name:"Tra cứu & bàn giao",exact:true}).click();
  const form = page.getByRole("region",{name:"Xuất và bàn giao"});
  async function download(extension) {
    await form.getByRole("button",{name:"Tạo gói xuất"}).click();
    await expect(form.getByRole("status")).toContainText(extension === "zip" ? "1 điểm từ 1 bản ghi" : "1 bản ghi");
    const receipt = page.waitForEvent("download");
    await form.getByRole("link",{name:/Tải house-numbering-/}).click();
    const file = await receipt;
    if (!file.suggestedFilename().endsWith("." + extension)) throw Error("Unexpected file type");
    await file.saveAs(join(downloads, "browser." + extension));
  }
  await form.getByLabel("Định dạng tệp").selectOption("dxf");
  await download("dxf");
  await form.getByLabel("Định dạng tệp").selectOption("shapefile_zip");
  await form.getByLabel("Tên tuyến").uncheck();
  await download("zip");
  await form.getByLabel("Xuất dữ liệu hộ dân hạn chế").check();
  await expect(form.getByRole("link")).toHaveCount(0);
  await form.getByLabel("Định dạng tệp").selectOption("csv");
  await form.getByLabel("Mã công trình").uncheck();
  await form.getByLabel("Thông tin liên hệ").check();
  await form.getByLabel("Mục đích xuất dữ liệu hạn chế").fill("Bàn giao thử nghiệm");
  await download("csv");
  await page.getByRole("button",{name:"Nhập & đối soát",exact:true}).click();
  const importer = page.getByRole("region",{name:"Nhập nguồn chứng cứ"});
  await importer.getByLabel("Tệp chứng cứ").setInputFiles({
    name:"khao-sat.geojson", mimeType:"application/geo+json",
    buffer:Buffer.from(JSON.stringify({type:"FeatureCollection",features:[
      {type:"Feature",geometry:{type:"Point",coordinates:[120.5,42.25]},properties:{"Số khảo sát":"Cổng 12B"}},
      {type:"Feature",geometry:null,properties:{}}
    ]}))
  });
  const epsg = importer.getByLabel("Mã EPSG của tệp nguồn");
  await importer.getByLabel("Cột số nhà",{exact:true}).fill("Số khảo sát");
  const submit = importer.getByRole("button",{name:"Nhập vào dự án"});
  await submit.click();
  await expect(epsg).toBeFocused();
  await epsg.fill("999999999");
  await submit.click();
  await expect(importer.getByRole("alert")).toContainText("Không tìm thấy mã EPSG");
  await epsg.fill("3857");
  await submit.click();
  await expect(importer.getByRole("status")).toContainText("Đã nhập tệp. Đã đọc 2 dòng, nhận 1, loại 1.");
  await importer.getByText("Dòng cần sửa (1)",{exact:true}).click();
  await expect(importer.getByText("Đối tượng 2 · Thiếu số nhà",{exact:true})).toBeVisible();
  await submit.click();
  await expect(importer.getByRole("status")).toContainText("Tệp đã được nhập trước đó.");
  await importer.getByLabel("Tệp chứng cứ").setInputFiles({
    name:"ban-loi.xlsx", mimeType:"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    buffer:Buffer.from("Unrecognized workbook")
  });
  await submit.click();
  await expect(importer.getByRole("alert")).toContainText("Không đọc được bảng tính");
  await importer.getByLabel("Tệp chứng cứ").setInputFiles(
    "../../apps/api-rust/src/house_numbering/file_codec/fixtures/survey-sparse.xlsx");
  await expect(epsg).toHaveCount(0);
  await importer.getByLabel("Cột tham chiếu nguồn",{exact:true}).fill("Nguồn");
  await submit.click();
  await expect(importer.getByRole("status")).toContainText("Đã nhập tệp. Đã đọc 3 dòng, nhận 2, loại 1.");
  await importer.getByText("Dòng cần sửa (1)",{exact:true}).click();
  await expect(importer.getByText("Dòng 6 · Thiếu số nhà",{exact:true})).toBeVisible();
  await submit.click();
  await expect(importer.getByRole("status")).toContainText("Tệp đã được nhập trước đó.");
} finally {
  await browser?.close();
  await server.close();
}
