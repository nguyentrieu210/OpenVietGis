import {chromium, expect} from "@playwright/test";
import {preview} from "vite";

const server = await preview({preview: {host: "127.0.0.1", port: 0, strictPort: true}});
const address = server.httpServer.address();
if (!address || typeof address === "string" || address.address !== "127.0.0.1") {
  throw Error("Expected a loopback preview");
}
const origin = "http://127.0.0.1:" + address.port;
const browser = await chromium.launch({
  headless: true,
  args: ["--use-angle=swiftshader", "--enable-unsafe-swiftshader"],
});

try {
  const page = await browser.newPage({viewport: {width: 1440, height: 900}, serviceWorkers: "block"});
  const org = "fixture-org";
  const projectId = "fixture-project";
  const project = {id: projectId, organization_id: org, name: "Project fixture", status: "active"};
  const place = {label: "Điểm kiểm thử", point: [106.7, 11], source: "fixture"};
  const area = {label: "Phạm vi kiểm thử", point: [106.72, 11.01], extent: [106.7, 11.2, 107, 11], source: "Photon fixture"};
  const places = {items: [place], crs: "EPSG:4326", attribution: "Fixture"};
  const routeBody = {
    route: {trip: {summary: {length: 2, time: 120}, legs: [{shape: "??_ibE_ibE", maneuvers: []}]}},
    attribution: "Fixture",
  };
  let allowRoutes = false;
  const delayedRequests: string[] = [];
  let releaseRoute = () => {};
  const delayedRoute = new Promise<void>(resolve => {releaseRoute = resolve});

  await page.route("**/*", route => new URL(route.request().url()).origin === origin
    ? route.continue()
    : route.abort());
  await page.route("**/api/v1/**", async route => {
    const url = new URL(route.request().url());
    const path = url.pathname;
    if (path.endsWith("/routing/route")) {
      delayedRequests.push(route.request().url());
      const stale = !allowRoutes;
      if (stale) await delayedRoute;
      const trip = routeBody.route.trip;
      await route.fulfill({json: stale ? {...routeBody, route: {trip: {...trip, summary: {length: 99, time: 60}}}} : routeBody});
      return;
    }
    if (path.endsWith("/search/suggest")) {
      return route.fulfill({json: url.searchParams.get("q") === "phạm vi" ? {...places, items:[area]} : places});
    }
    if (path.endsWith("/me")) return route.fulfill({json: {id: "fixture", display_name: "Fixture", status: "active"}});
    if (path.endsWith("/me/organizations")) return route.fulfill({json: [{id: org, name: "Fixture", role: "owner", status: "active"}]});
    if (path.endsWith("/projects")) return route.fulfill({json: [project]});
    if (path.endsWith("/projects/" + projectId)) return route.fulfill({json: project});
    if (path.endsWith("/map")) return route.fulfill({json: {configuration_revision: 1, configuration: {layers: [], basemap: "grid", default_viewpoint: null}}});
    if (path.endsWith("/access/mine")) return route.fulfill({json: {restricted: false, rules: []}});
    if (path.endsWith("/effective-permissions")) return route.fulfill({json: {permissions: ["project.read"]}});
    if (path.endsWith("/avatar")) return route.fulfill({json: {data_url: null}});
    if (path.endsWith("/layers") || path.includes("/extensions/")) return route.fulfill({json: {items: [], next_after_id: null}});
    if (path.endsWith("/auth/providers")) return route.fulfill({json: []});
    return route.fulfill({status: 404, json: {}});
  });

  await page.goto(origin + "/app", {waitUntil: "domcontentloaded"});
  const toggle = page.getByRole("button", {name: "Tìm địa chỉ / Chỉ đường", exact: true});
  await expect(toggle).toBeEnabled({timeout: 25000});
  await toggle.click();
  const panel = page.getByRole("complementary", {name: "Tìm địa điểm và chỉ đường"});
  const search = panel.getByRole("textbox", {name: "Tìm địa chỉ, địa danh"});
  await search.fill("địa điểm");
  const suggestion = panel.getByRole("button", {name: place.label, exact: true});
  await expect(suggestion).toBeVisible();
  await search.press("ArrowDown");
  await expect(suggestion).toBeFocused();
  await suggestion.press("Enter");
  await expect(search).toHaveValue(place.label);
  await expect(page.locator(".ovg-navigation-pin")).toHaveCount(1);

  await panel.getByRole("button", {name: "Chỉ đường đến đây", exact: true}).click();
  const from = panel.getByRole("textbox", {name: "A · Điểm xuất phát"});
  const to = panel.getByRole("textbox", {name: "B · Điểm đến"});
  await expect(to).toHaveValue(place.label);
  await from.fill("106.6, 11");
  const calculate = panel.getByRole("button", {name: "Tìm đường", exact: true});
  await calculate.click();
  await expect.poll(() => delayedRequests.length).toBe(1);
  await from.fill("106.5, 11");
  await expect(calculate).toBeEnabled();
  allowRoutes = true;
  releaseRoute();
  await calculate.click();
  await expect(panel.getByText("2.0 km · 2 phút", {exact: true})).toBeVisible();
  await expect(page.locator(".ovg-navigation-pin")).toHaveText(["A", "B"]);
  await expect(panel.getByText("99.0 km · 1 phút", {exact: true})).toHaveCount(0);
  await expect.poll(() => delayedRequests.length).toBe(2);
  const second = new URL(delayedRequests[1]!).searchParams;
  expect(second.get("from_lon")).toBe("106.5");
  expect(second.get("to_lon")).toBe("106.7");

  await page.setViewportSize({width: 600, height: 760});
  const bounds = await panel.boundingBox();
  expect(bounds).not.toBeNull();
  expect(bounds!.x + bounds!.width).toBeLessThanOrEqual(600);
  const close=panel.getByRole("button", {name: "Đóng tìm địa điểm và chỉ đường"});
  const hitTarget=await close.boundingBox();
  expect(hitTarget).not.toBeNull();
  expect(Math.min(hitTarget!.width,hitTarget!.height)).toBeGreaterThanOrEqual(40);
  await close.click();
  await expect(panel).toHaveCount(0);
  await expect(page.locator(".ovg-navigation-pin")).toHaveCount(0);
  console.log("PASS SPEC070 map navigation: keyboard search, changed endpoint, route overlays and narrow close");

  await page.setViewportSize({width: 1440, height: 900});
  const minimizeChat = page.getByRole("button", {name: "Thu nhỏ chat", exact:true});
  if (await minimizeChat.isVisible()) await minimizeChat.click();
  const modes = page.getByRole("group", {name: "Chế độ bản đồ"});
  await modes.getByRole("button", {name: "Địa cầu", exact: true}).click();
  const hud = page.getByLabel("Thông số camera 3D");
  await expect(hud).toBeVisible({timeout: 30000});
  const globeToggle = modes.getByRole("button", {name: "Tìm địa điểm 3D"});
  await globeToggle.click();
  const globeSearch = page.getByRole("complementary", {name: "Tìm địa điểm trên địa cầu"});
  const globeInput = globeSearch.getByRole("textbox", {name: "Tìm địa chỉ, địa danh"});
  await globeInput.fill("địa điểm");
  await globeSearch.getByRole("button", {name: place.label, exact: true}).click();
  await expect.poll(async () =>
    Math.abs(Number(await hud.getAttribute("data-longitude")) - 106.7)
    + Math.abs(Number(await hud.getAttribute("data-latitude")) - 11),
    {timeout:15000},
  ).toBeLessThan(.005);
  await globeInput.fill("phạm vi");
  await globeSearch.getByRole("button", {name: area.label, exact: true}).click();
  await expect(globeSearch.getByText(area.source, {exact:true})).toBeVisible();
  await expect.poll(async () =>
    Math.abs(Number(await hud.getAttribute("data-longitude")) - 106.85)
    + Math.abs(Number(await hud.getAttribute("data-latitude")) - 11.1),
    {timeout:15000},
  ).toBeLessThan(.025);
  await modes.getByRole("button", {name: "2D", exact:true}).click();
  await expect(globeSearch).toHaveCount(0);
  await expect(hud).toHaveCount(0);
  console.log("PASS SPEC070 globe navigation: point, provider extent and 3D session cleanup");
} finally {
  await browser.close();
  server.httpServer.close();
  server.httpServer.closeAllConnections?.();
  server.httpServer.unref();
}
