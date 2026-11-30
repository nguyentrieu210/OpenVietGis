import {chromium, expect} from "@playwright/test";
import {createServer} from "vite";
import {join} from "node:path";
import {execFileSync} from "node:child_process";

const {OVG_HN_ORG:org, OVG_HN_PROJECT:project, OVG_HN_SESSION:session,
  OVG_HN_DOWNLOADS:downloads, OPENVIETGIS_API_PROXY_PORT:port} = process.env;
if (!org || !project || !session || !downloads || !port) throw Error("Missing disposable E15 project");
const server = await createServer({server:{host:"127.0.0.1", port:0}});
let browser;
try {
  await server.listen();
  const origin = "http://127.0.0.1:" + server.httpServer.address().port;
  browser = await chromium.launch({args:["--use-angle=swiftshader","--enable-unsafe-swiftshader"]});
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

  await importer.getByLabel("Tệp chứng cứ").setInputFiles({
    name:"so-khao-sat.csv", mimeType:"text/csv",
    buffer:Buffer.from('\uFEFFSố khảo sát;Nguồn\r\n\r\n0009;"Phiếu khảo sát; A\r\nTổ 3"\r\n;Thiếu số nhà\r\n')
  });
  await expect(epsg).toHaveCount(0);
  await submit.click();
  await expect(importer.getByRole("status")).toContainText("Đã nhập tệp. Đã đọc 2 dòng, nhận 1, loại 1.");
  await importer.getByText("Dòng cần sửa (1)",{exact:true}).click();
  await expect(importer.getByText("Dòng 5 · Thiếu số nhà",{exact:true})).toBeVisible();
  await submit.click();
  await expect(importer.getByRole("status")).toContainText("Tệp đã được nhập trước đó.");

  await importer.getByLabel("Tệp chứng cứ").setInputFiles({
    name:"goi-loi.zip", mimeType:"application/zip", buffer:Buffer.from("invalid ZIP")
  });
  await epsg.fill("3857");
  await submit.click();
  await expect(importer.getByRole("alert")).toContainText("Kiểm tra gói ZIP");
  await importer.getByLabel("Tệp chứng cứ").setInputFiles(join(downloads,"browser.zip"));
  await importer.getByLabel("Nguồn",{exact:true}).selectOption("survey");
  await importer.getByLabel("Cột số nhà",{exact:true}).fill("HOUSE_NUMB");
  await importer.getByLabel("Cột tham chiếu nguồn",{exact:true}).fill("PARCEL_NUM");
  await submit.click();
  await expect(epsg).toBeFocused();
  await epsg.fill("3857");
  await submit.click();
  await expect(importer.getByRole("status")).toContainText("Đã nhập tệp. Đã đọc 1 dòng, nhận 1, loại 0.");
  await submit.click();
  await expect(importer.getByRole("status")).toContainText("Tệp đã được nhập trước đó.");

  await importer.getByLabel("Tệp chứng cứ").setInputFiles({name:"broken.dxf",mimeType:"application/dxf",buffer:Buffer.from("broken DXF")});
  await epsg.fill("3857");
  await submit.click();
  await expect(importer.getByRole("alert")).toContainText("Không đọc được bản vẽ DXF");
  await importer.getByLabel("Tệp chứng cứ").setInputFiles(join(downloads,"browser.dxf"));
  await expect(importer.getByText(/Với TEXT và MTEXT/)).toBeVisible();
  await epsg.fill("3857");
  await importer.getByLabel("Nguồn",{exact:true}).selectOption("cad");
  await importer.getByLabel("Cột số nhà",{exact:true}).fill("raw_number");
  await importer.getByLabel("Cột tham chiếu nguồn",{exact:true}).fill("_x");
  await submit.click();
  await expect(importer.getByRole("status")).toContainText("Đã đọc 1 dòng, nhận 1, loại 0.");
  await submit.click();
  await expect(importer.getByRole("status")).toContainText("Tệp đã được nhập trước đó.");

  const proposalId = process.env.OVG_HN_PROPOSAL;
  const otherId = process.env.OVG_HN_OTHER_PROPOSAL;
  if (!proposalId || !otherId) throw Error("Missing proposal fixture");
  const workbench = page.getByRole("dialog",{name:"Nghiệp vụ số nhà"});
  await workbench.getByRole("button",{name:"Phương án",exact:true}).click();
  const queueRow=workbench.getByRole("row").filter({hasText:proposalId.slice(0,8)});
  const openProposal=queueRow.getByRole("button",{name:"Mở để xử lý"});
  await openProposal.click();
  const register=workbench.getByRole("link",{name:"Xuất danh sách số nhà Excel"});
  await expect(register).toHaveAttribute("href",new RegExp(proposalId+"/packets/register$"));
  const received=page.waitForEvent("download");
  await register.click();
  const workbook=await received;
  expect(workbook.suggestedFilename()).toBe("numbering-register.xlsx");
  await workbook.saveAs(join(downloads,workbook.suggestedFilename()));
  for (const [label, filename] of [
    ["In dự thảo quyết định PDF","decision-draft.pdf"],
    ["Tải phụ lục PDF · hồ sơ 1–1","numbering-appendix.pdf"],
    ["Tải tem QR PDF","qr-plates.pdf"],
  ]) {
    const saved = page.waitForEvent("download");
    await workbench.getByRole("link",{name:label,exact:true}).click();
    const pdf = await saved;
    expect(pdf.suggestedFilename()).toBe(filename);
    await pdf.saveAs(join(downloads,filename));
  }

  // A delayed, denied read must not expose the previous proposal's packet links.
  const detail="**/proposals/"+proposalId;
  let releaseDenied;
  const denied=new Promise(resolve=>{releaseDenied=resolve});
  await page.route(detail,async route=>{
    await denied;
    await route.fulfill({status:403,json:{code:"FORBIDDEN",message:"Không có quyền đọc phương án"}});
  },{times:1});
  const firstRead=page.waitForRequest(req=>req.url().endsWith("/proposals/"+proposalId));
  await openProposal.click();
  await firstRead;
  await expect(workbench.getByText("Đang mở phương án…")).toBeVisible();
  await expect(register).toHaveCount(0);
  const otherRow = workbench.getByRole("row").filter({hasText:otherId.slice(0,8)});
  await otherRow.getByRole("button",{name:"Mở để xử lý"}).click();
  const otherRegister = new RegExp(otherId+"/packets/register$");
  await expect(register).toHaveAttribute("href",otherRegister);
  const oldReply=page.waitForResponse(r=>r.url().endsWith("/proposals/"+proposalId)&&r.status()===403);
  releaseDenied();
  await oldReply;
  await expect(workbench.getByRole("alert")).toHaveCount(0);
  await expect(register).toHaveAttribute("href",otherRegister);

  await page.route(detail, route => route.fulfill({status:403,json:{code:"FORBIDDEN"}}), {times:1});
  await openProposal.click();
  await expect(workbench.getByRole("alert")).toBeVisible();
  await expect(register).toHaveCount(0);

  const projectApi = origin + "/api/v1/organizations/" + org + "/projects/" + project;
  const batches = () => context.request.get(projectApi + "/modules/house-numbering/imports");
  const initial = await batches();
  expect(initial.ok()).toBe(true);
  const before = (await initial.json()).items;
  expect(before.length).toBeGreaterThanOrEqual(2);
  await page.getByRole("dialog",{name:"Nghiệp vụ số nhà"}).getByRole("button",{name:"Đóng",exact:true}).click();
  await page.getByRole("button",{name:"Đóng plugin",exact:true}).click();
  const manager = page.getByRole("dialog",{name:"Chợ ứng dụng"});
  async function openManager() {
    await page.locator(".core-ribbon").getByRole("button",{name:"Plugin",exact:true}).click();
    await page.getByRole("region",{name:"Menu Plugin"}).getByRole("button",{name:/Plugin & công cụ mở rộng/}).click();
    await expect(manager).toBeVisible();
  }
  await openManager();
  await manager.getByRole("tab",{name:"Tất cả",exact:true}).focus();
  await page.keyboard.press("ArrowRight");
  await expect(manager.getByRole("tab",{name:"Đã cài",exact:true})).toHaveAttribute("aria-selected","true");
  await manager.getByRole("button",{name:"Thẻ",exact:true}).click();
  const core = manager.locator("article").filter({hasText:"GIS Core"});
  await expect(core.locator(".ovg-app-badge")).toHaveText("Có sẵn");
  await expect(manager.getByRole("button",{name:"Ngừng sử dụng"})).toBeVisible();

  // Model an older installed version only in the read response. All mutations,
  // access checks and persisted records below go through the disposable Rust API.
  const activationRoute = "**/extensions/activations";
  await page.route(activationRoute, async route => {
    if (route.request().method() !== "GET") return route.continue();
    const response = await route.fetch();
    const body = await response.json();
    for (const item of body.items) {
      if (item.extension_key === "house_numbering" && item.status === "active") {
        item.manifest_version = "1.0.0";
        item.runtime_compatible = false;
      }
    }
    await route.fulfill({response,json:body});
  });
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  await manager.getByRole("tab",{name:"Tất cả",exact:true}).click();
  await manager.getByRole("searchbox",{name:"Tìm ứng dụng"}).fill("so nha");
  for (const view of ["Danh sách","Thẻ"]) {
    await manager.getByRole("button",{name:view,exact:true}).click();
    await expect(manager.getByText(/Phiên bản trên dự án: v1\.0\.0/)).toBeVisible();
    await expect(manager.getByRole("button",{name:"Mở",exact:true})).toHaveCount(0);
    await expect(manager.getByRole("button",{name:"Gỡ khỏi dự án"})).toBeEnabled();
  }
  await manager.getByRole("button",{name:"Gỡ khỏi dự án"}).click();
  await page.getByRole("button",{name:"Gỡ",exact:true}).click();
  const install = manager.getByRole("button",{name:"Cài vào dự án"});
  await expect(install).toBeEnabled();
  expect([403,404]).toContain((await batches()).status());
  await manager.getByText("Quyền khai báo (8)",{exact:true}).click();
  await expect(manager.getByText("Xuất dữ liệu nhạy cảm",{exact:true})).toBeVisible();
  await manager.getByText("Lệnh của plugin (5)",{exact:true}).click();
  await expect(manager.getByText("Kiểm tra vị trí",{exact:true})).toBeVisible();
  await page.unroute(activationRoute);
  await install.click();
  await expect(manager.getByRole("button",{name:"Ngừng sử dụng"})).toBeVisible();
  const restored = await batches();
  expect(restored.ok()).toBe(true);
  expect((await restored.json()).items).toEqual(before);
  await manager.getByRole("button",{name:"Mở",exact:true}).click();
  await expect(manager).toHaveCount(0);
  console.log("Official marketplace PASS: keyboard filters, Core status, incompatible version recovery, permissions and persisted import history");
  if (process.env.OVG_HN_QR_SCANNER) {
    const output=join(downloads,"printed-qr");
    execFileSync("pdftoppm",["-f","1","-l","1","-r","180","-singlefile","-png",join(downloads,"qr-plates.pdf"),output]);
    const href=execFileSync(process.env.OVG_HN_QR_SCANNER,["-c",
      "from PIL import Image; import sys,zxingcpp; r=zxingcpp.read_barcodes(Image.open(sys.argv[1])); assert len(r)==1; print(r[0].text)",
      output+".png"],{encoding:"utf8"}).trim();
    const printed=new URL(href);
    expect(printed.origin+printed.pathname).toBe("https://openvietgis.cloud/app");
    expect(Object.fromEntries(printed.searchParams)).toEqual({hn_org:org,hn_project:project,hn_source:process.env.OVG_HN_QR_SOURCE,hn_feature:"survey-1"});
    // Use the local service with the decoded target; the scanner never contacts production.
    const scanned=await context.newPage();
    await page.close();
    await scanned.goto(origin+printed.pathname+printed.search);
    const outcome=scanned.getByText(/Đã mở công trình từ QR|Không tìm thấy lớp nhà|Không thể .*QR/);
    await expect(outcome).toHaveText("Đã mở công trình từ QR theo quyền truy cập GIS.",{timeout:30000})
      .catch(async error=>{
        console.error("Scanned map state:",await scanned.evaluate(()=>({
          path:location.pathname, pendingFocus:sessionStorage.getItem("ovg:house-qr-focus:v1"),
          mapCanvas:!!document.querySelector(".maplibregl-canvas"),
          status:document.querySelector(".qgis-footer-warning")?.parentElement?.innerText,
        })));
        throw error;
      });
    const inspector=scanned.getByTestId("map-inspector");
    await expect(inspector.locator("header small")).toHaveText("Công trình QR");
    await expect(inspector.locator(".insp-id td[title]")).toHaveAttribute("title","survey-1");
    console.log("E15 printed QR PASS (decoded PDF, authenticated project, selected layer and feature ID)");
  }
} finally {
  await browser?.close();
  await server.close();
}
