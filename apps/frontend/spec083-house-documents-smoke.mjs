import {chromium, expect} from "@playwright/test";
import {createServer} from "vite";
import {join} from "node:path";
import {createHash} from "node:crypto";
import {readFile} from "node:fs/promises";

const {OVG_HN_ORG:org, OVG_HN_PROJECT:project, OVG_HN_SESSION:session,
  OVG_HN_BUILDING:building, OVG_HN_SECOND_BUILDING:second, OVG_HN_DOWNLOADS:downloads} = process.env;
if (![org,project,session,building,second,downloads,process.env.OPENVIETGIS_API_PROXY_PORT].every(Boolean)) {
  throw Error("Missing disposable document fixture");
}
const server=await createServer({server:{host:"127.0.0.1",port:0}});
let browser;
try {
  await server.listen();
  const origin="http://127.0.0.1:"+server.httpServer.address().port;
  browser=await chromium.launch();
  const context=await browser.newContext({acceptDownloads:true,serviceWorkers:"block"});
  await context.addCookies([{name:"ovg_session",value:session,url:origin,httpOnly:true}]);
  const page=await context.newPage();
  await page.goto(origin+"/app/organizations/"+org+"/projects/"+project+"/spatial",{waitUntil:"domcontentloaded"});
  await page.getByRole("button",{name:"Plugin",exact:true}).click({timeout:35000});
  await page.getByRole("button",{name:/Quản lý.*đánh số nhà/}).click();
  await page.getByRole("menuitemcheckbox",{name:"Mở không gian",exact:true}).click();
  await page.getByRole("button",{name:"Nghiệp vụ số nhà",exact:true}).click();
  await page.getByRole("button",{name:"Hồ sơ & biển số",exact:true}).click();
  const form=page.getByRole("region",{name:"Hồ sơ, biểu mẫu và biển số"});
  const picker=form.getByRole("combobox",{name:/^Công trình/});
  await picker.selectOption(building);
  const template="Nghiệm thu 01";
  await form.getByLabel("Phiên bản biểu mẫu").fill(template);
  await form.getByLabel("Biểu mẫu đã xác minh").check();
  async function issue(type,format,filename) {
    await form.getByLabel("Loại hồ sơ").selectOption(type);
    const select=form.getByLabel("Định dạng");
    if (type==="plate") {
      await expect(select).toBeDisabled();
      await expect(select).toHaveValue("pdf");
    } else { await select.selectOption(format); }
    const response=page.waitForResponse(r=>r.request().method()==="POST" && r.url().endsWith("/documents"));
    await form.getByRole("button",{name:"Tạo hồ sơ",exact:true}).click();
    const issued=await response;
    expect(issued.status(),await issued.text()).toBe(201);
    const doc=await issued.json();
    expect(doc.status).toBe("official");
    expect(doc.building_id).toBe(building);
    expect(doc.doc_type).toBe(type);
    const link=form.locator('a[href$="/documents/'+doc.id+'/download"]');
    const event=page.waitForEvent("download");
    await link.click();
    const download=await event;
    expect(download.suggestedFilename()).toBe(type+"-"+building+"."+format);
    const path=join(downloads,filename);
    await download.saveAs(path);
    expect(createHash("sha256").update(await readFile(path)).digest("hex")).toBe(doc.artifact.sha256);
  }
  await issue("certificate","pdf","dossier.pdf");
  await issue("house_form","docx","dossier.docx");
  await issue("plate","pdf","plaque.pdf");
  // Hold a real response for the approved building until the operator opens the other dossier.
  await picker.selectOption(second);
  await expect(form.getByText("Công trình chưa có hồ sơ.")).toBeVisible();
  const route="**/buildings/"+building+"/documents";
  let release,arrived,finished;
  const hold=new Promise(resolve=>{release=resolve;});
  const intercepted=new Promise(resolve=>{arrived=resolve;});
  const sent=new Promise(resolve=>{finished=resolve;});
  await page.route(route,async request=>{
    const original=await request.fetch();
    arrived();await hold;
    await request.fulfill({response:original});finished();
  },{times:1});
  await picker.selectOption(building);
  await intercepted;
  await picker.selectOption(second);
  await expect(form.getByText("Công trình chưa có hồ sơ.")).toBeVisible();
  release();await sent;
  await expect(form.getByRole("link")).toHaveCount(0);
  await form.getByRole("button",{name:"Tạo hồ sơ",exact:true}).click();
  await expect(form.getByRole("alert")).toContainText("Bạn có thể tạo phiếu kiểm tra trước.");
  await expect(form.getByRole("link")).toHaveCount(0);
  await form.getByLabel("Loại hồ sơ").selectOption("inspection");
  await form.getByLabel("Định dạng").selectOption("docx");
  await form.getByRole("button",{name:"Tạo hồ sơ",exact:true}).click();
  await expect(form.getByRole("table")).toContainText("Dự thảo");
  console.log("E15 Workbench documents PASS (three verified downloads, PDF-only sign, late history, unapproved sign and draft inspection)");
} finally {await browser?.close();await server.close();}
