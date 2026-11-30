import {chromium, expect} from "@playwright/test";
import {preview} from "vite";
import {readFile} from "node:fs/promises";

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
  await page.context().grantPermissions(["clipboard-read","clipboard-write"], {origin});
  const org = "fixture-org";
  const projectId = "fixture-project";
  const project = {id: projectId, organization_id: org, name: "Project fixture", status: "active"};
  const place = {label: "Điểm kiểm thử", point: [106.7, 11], source: "fixture", osm_id:42, osm_type:"node"};
  const area = {label: "Phạm vi kiểm thử", point: [106.72, 11.01], extent: [106.7, 11.2, 107, 11], source: "Photon fixture"};
  const places = {items: [place], crs: "EPSG:4326", attribution: "Fixture"};
  const routeBody = {
    route: {trip: {summary: {length: 2, time: 120}, legs: [{shape: "??_ibE_ibE", maneuvers: []}]}},
    attribution: "Fixture",
  };
  let allowRoutes = false;
  let allowEdit = false;
  const uploads: Array<{assetId:string; filename:string; data:{features:Array<{geometry:{type:string};properties:unknown}>}}> = [];
  const confirmations: Array<{source_asset_id:string; inspection_fingerprint:string; selected_member:string; declared_source_crs:number;target_crs:number;layer_name:string}> = [];
  const scopePath = "/api/v1/organizations/" + org + "/projects/" + projectId;
  const fingerprint = "a".repeat(64);
  let layerReads = 0;
  const delayedRequests: string[] = [];
  let releaseRoute = () => {};
  const delayedRoute = new Promise<void>(resolve => {releaseRoute = resolve});

  await page.route("**/*", route => new URL(route.request().url()).origin === origin
    ? route.continue()
    : route.abort());
  await page.route("**/api/v1/**", async route => {
    const url = new URL(route.request().url());
    const path = url.pathname;
    if (path.endsWith("/auth/csrf")) return route.fulfill({json:{token:"fixture-csrf"}});
    if (path.endsWith("/imports/upload")) {
      expect(path).toBe(scopePath + "/imports/upload");
      expect(allowEdit).toBe(true);
      expect(route.request().headers()["x-openvietgis-csrf"]).toBe("fixture-csrf");
      const body = route.request().postDataBuffer();
      const form = await new Response(body, {headers:{"content-type":route.request().headers()["content-type"]!}}).formData();
      const file = form.get("file");
      expect(file).toBeInstanceOf(File);
      const data = JSON.parse(await (file as File).text());
      const assetId = "asset-" + uploads.length;
      uploads.push({assetId, filename:(file as File).name, data});
      return route.fulfill({status:201,json:{
        asset:{id:assetId},
        inspection:{
          detected_format:"geojson",feature_count:1,geometry_family:data.features[0].geometry.type,
          selected_member:"features",resolved_source_crs:4326,target_crs:4326,confirmable:true,
          inspection_fingerprint:fingerprint,findings:[],conversions:[],
        },
      }});
    }
    if (path.endsWith("/imports/confirm")) {
      expect(path).toBe(scopePath + "/imports/confirm");
      expect(allowEdit).toBe(true);
      expect(route.request().headers()["x-openvietgis-csrf"]).toBe("fixture-csrf");
      const body = route.request().postDataJSON();
      expect(body.operation_id).toMatch(/^[a-f0-9-]{36}$/);
      expect(body.approved_conversions).toEqual([]);
      confirmations.push(body);
      return route.fulfill({json:{status:"succeeded",target_layer_id:"created-layer-"+ confirmations.length}});
    }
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
    if (path.endsWith("/effective-permissions")) return route.fulfill({json: {permissions: allowEdit?["project.read","project.edit"]:["project.read"]}});
    if (path.endsWith("/avatar")) return route.fulfill({json: {data_url: null}});
    if (path.endsWith("/layers")) {
      layerReads++;
      return route.fulfill({json: {items: [], next_after_id: null}});
    }
    if (path.includes("/extensions/")) return route.fulfill({json: {items: [], next_after_id: null}});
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
  await expect(panel.getByRole("button",{name:"Tạo lớp từ địa điểm"})).toHaveCount(0);
  await panel.getByRole("button",{name:"Sao chép tọa độ"}).click();
  await expect(panel.getByText("Đã sao chép tọa độ EPSG:4326.")).toBeVisible();
  expect(await page.evaluate(()=>navigator.clipboard.readText())).toBe("106.7, 11");
  const placeDownload = page.waitForEvent("download");
  await panel.getByRole("button",{name:"Xuất địa điểm GeoJSON"}).click();
  const pointFile = await placeDownload;
  expect(pointFile.suggestedFilename()).toBe("openvietgis-place.geojson");
  const pointData = JSON.parse(await readFile(await pointFile.path(),"utf8"));
  expect(pointData.features[0]).toEqual({
    type:"Feature", geometry:{type:"Point", coordinates:place.point},
    properties:{name:place.label,source:place.source,attribution:places.attribution,osm_id:"42",osm_type:"node"},
  });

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
  await expect(panel.getByRole("button",{name:"Tạo lớp từ tuyến"})).toHaveCount(0);
  const routeDownload = page.waitForEvent("download");
  await panel.getByRole("button",{name:"Xuất tuyến GeoJSON"}).click();
  const routeFile = await routeDownload;
  expect(routeFile.suggestedFilename()).toBe("openvietgis-route.geojson");
  const routeData = JSON.parse(await readFile(await routeFile.path(),"utf8"));
  expect(routeData.features[0]).toEqual({
    type:"Feature",geometry:{type:"LineString",coordinates:[[0,0],[0.1,0.1]]},
    properties:{source:"OpenStreetMap / Valhalla",attribution:routeBody.attribution,profile:"auto",distance_km:2,duration_s:120},
  });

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

  allowEdit = true;
  await page.reload({waitUntil:"domcontentloaded"});
  await toggle.click({timeout:25000});
  await search.fill("địa điểm");
  await suggestion.click();
  const review = page.getByRole("dialog",{name:"Tạo lớp từ kết quả định vị"});
  const importPoint = panel.getByRole("button",{name:"Tạo lớp từ địa điểm"});
  await importPoint.click();
  await expect(review.getByTestId("import-inspection")).toBeVisible();
  expect(uploads[0]?.data).toEqual(pointData);
  expect(confirmations).toHaveLength(0);
  await review.getByRole("button",{name:"Đóng",exact:true}).click();
  await expect(review).toHaveCount(0);
  expect(confirmations).toHaveLength(0);
  await importPoint.click();
  await expect(review.getByTestId("import-inspection")).toBeVisible();
  expect(uploads[1]?.data).toEqual(pointData);
  const readsBeforeConfirm=layerReads;
  await review.getByTestId("confirm-import-btn").click();
  await expect(review).toHaveCount(0);
  expect(confirmations[0]).toMatchObject({
    source_asset_id:uploads[1]?.assetId,inspection_fingerprint:fingerprint, selected_member:"features",
    declared_source_crs:4326,target_crs:4326,layer_name:"openvietgis-place",
  });
  await expect.poll(()=>layerReads).toBeGreaterThan(readsBeforeConfirm);

  await panel.getByRole("button",{name:"Chỉ đường đến đây",exact:true}).click();
  await from.fill("106.5, 11");
  await calculate.click();
  await panel.getByRole("button",{name:"Tạo lớp từ tuyến",exact:true}).click();
  await expect(review.getByTestId("import-inspection")).toBeVisible();
  expect(uploads[2]?.data).toEqual(routeData);
  expect(confirmations).toHaveLength(1);
  await review.getByTestId("confirm-import-btn").click();
  await expect(review).toHaveCount(0);
  expect(confirmations[1]).toMatchObject({source_asset_id:uploads[2]?.assetId,layer_name:"openvietgis-route"});
  await close.click();
  if (await minimizeChat.isVisible()) await minimizeChat.click();
  await modes.getByRole("button",{name:"Địa cầu",exact:true}).click();
  await expect(hud).toBeVisible({timeout:30000});
  await globeToggle.click();
  await globeInput.fill("phạm vi");
  await globeSearch.getByRole("button",{name:area.label,exact:true}).click();
  await globeSearch.getByRole("button",{name:"Tạo lớp từ địa điểm",exact:true}).click();
  await expect(review.getByTestId("import-inspection")).toBeVisible();
  expect(uploads[3]?.data.features[0]).toMatchObject({
    geometry:{type:"Point",coordinates:area.point},properties:{name:area.label,source:area.source},
  });
  await review.getByRole("button",{name:"Đóng",exact:true}).click();
  await expect(review).toHaveCount(0);
  await expect(hud).toBeVisible();
  expect(confirmations).toHaveLength(2);
  console.log("PASS SPEC070 GeoJSON: point and route downloads, clipboard, read-only view, review and scoped layer confirmation");
} finally {
  await browser.close();
  server.httpServer.close();
  server.httpServer.closeAllConnections?.();
  server.httpServer.unref();
}
