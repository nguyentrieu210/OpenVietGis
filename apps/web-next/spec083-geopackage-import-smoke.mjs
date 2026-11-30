import {mkdtemp, readFile, rm} from "node:fs/promises";
import {tmpdir} from "node:os";
import {join} from "node:path";
import {DatabaseSync} from "node:sqlite";
import {chromium, expect} from "@playwright/test";
import {preview} from "vite";

// Run from apps/web-next against a disposable, seeded E07 project and its loopback API.
const {OVG_IMPORT_ORG: org, OVG_IMPORT_PROJECT: project, OVG_IMPORT_SESSION: session,
  OVG_IMPORT_EVIDENCE: evidence, OPENVIETGIS_API_PROXY_PORT: port} = process.env;
if (!org || !project || !session || !port) throw Error("Missing local E07 fixture context");
const scratch = await mkdtemp(join(tmpdir(), "ovg-import-"));
let server, browser;
try {
  const file = join(scratch, "multi.gpkg");
  const db = new DatabaseSync(file);
  try {
    db.exec(await readFile(new URL("../api-rust/src/transfers/geopackage/fixtures/members.sql", import.meta.url), "utf8"));
  } finally { db.close(); }
  server = await preview({preview: {host: "127.0.0.1", port: 0}});
  const origin = "http://127.0.0.1:" + server.httpServer.address().port;
  browser = await chromium.launch();
  const ctx = await browser.newContext({viewport: {width: 1280, height: 880}, serviceWorkers: "block"});
  await ctx.addCookies([{name: "ovg_session", value: session, url: origin, httpOnly: true}]);
  const page = await ctx.newPage();
  await page.goto(origin + "/app/organizations/" + org + "/projects/" + project + "/spatial");
  await expect(page.getByRole("button", {name: /Chợ ứng dụng/}).first()).toBeVisible({timeout: 35000});
  await page.keyboard.press("Control+l");
  await page.getByTestId("import-file-input").setInputFiles(file);
  await expect(page.getByText("Chọn lớp để xem trước · 2 lớp có thể nhập")).toBeVisible();

  const member = page.getByLabel("Lớp trong tệp");
  const source = page.getByLabel("CRS nguồn (EPSG)");
  const inspect = page.getByRole("button", {name: "Kiểm tra lại tệp"});
  const confirm = page.getByTestId("confirm-import-btn");
  await member.selectOption('Ranh "B"');
  await expect(source).toHaveValue("4326");
  await expect(source).toHaveAttribute("readonly", "");
  await member.selectOption("Khảo sát A");
  await expect(source).toHaveValue("");
  await inspect.click();
  await expect(page.getByText("Tệp thiếu thông tin hệ tọa độ. Chọn CRS nguồn rồi kiểm tra lại tệp.")).toBeVisible();
  await expect(confirm).toBeDisabled();
  await source.selectOption("4326");
  await expect(confirm).toBeDisabled();
  await inspect.click();
  await expect(page.getByTestId("import-inspection")).toContainText("2 đối tượng");

  const fields = page.locator(".import-fields");
  await fields.locator("summary").click();
  await expect(fields.getByRole("cell", {name: "Số hiệu", exact: true})).toBeVisible();
  await expect(fields.getByRole("cell", {name: "S_hi_u_2", exact: true})).toBeVisible();
  for (const width of [390, 1280]) {
    await page.setViewportSize({width, height: 880});
    await fields.scrollIntoViewIfNeeded();
    expect(await fields.evaluate(el => el.scrollWidth <= el.clientWidth + 1)).toBeTruthy();
    if (evidence) await page.screenshot({path: join(evidence, "field-table-" + width + ".png")});
  }
  await fields.locator("summary").click();
  await page.getByLabel("Tên lớp nhập").fill("Khảo sát kiểm tra");
  for (const box of await page.locator(".live-import input[type=checkbox]").all()) await box.check();
  await expect(confirm).toBeEnabled();
  const job = page.waitForResponse(r => r.url().endsWith("/imports/confirm") && r.request().method() === "POST");
  await confirm.click();
  const result = await job;
  expect(result.status()).toBe(200);
  expect(await result.json()).toMatchObject({status:"succeeded", result_report:{feature_count:2,stored_crs:4326}});
  console.log("PASS E07 GeoPackage member selection, explicit CRS, field mappings and import");
} finally {
  await browser?.close();
  if (server) await new Promise(resolve => server.httpServer.close(resolve));
  await rm(scratch,{recursive:true,force:true});
}
