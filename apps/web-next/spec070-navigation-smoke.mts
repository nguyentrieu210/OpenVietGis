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
  const anotherProject = {...project, id: "other-project", name: "Dự án khác"};
  const place = {label: "Điểm kiểm thử", point: [106.7, 11], source: "fixture", osm_id:42, osm_type:"node"};
  const area = {label: "Phạm vi kiểm thử", point: [106.72, 11.01], extent: [106.7, 11.2, 107, 11], source: "Photon fixture"};
  const places = {items: [place], crs: "EPSG:4326", attribution: "Fixture"};
  const routeBody = {
    route: {trip: {summary: {length: 2, time: 120}, legs: [{shape: "??_ibE_ibE", maneuvers: [
      {type: 10, instruction: "Turn right onto Nguyễn Huệ.", street_names: ["Nguyễn Huệ"], length: 1.5, time: 90},
      {type: 999, instruction: "Provider-specific instruction.", length: 0.5, time: 30},
    ]}]}},
    attribution: "Fixture",
  };
  const alternate = {trip: {summary: {length: 3, time: 240}, legs: [{shape: "??_ibE?", maneuvers: [
    {type: 26, instruction: "Enter the roundabout and take the second exit.", roundabout_exit_count: 2, length: 3, time: 240},
  ]}]}};
  let alternateMode: "error" | "routes" | "empty" = "error";
  const network = {crs: "EPSG:4326", source: "OpenStreetMap / Valhalla", attribution: "© OpenStreetMap contributors"};
  const itinerary = "106.50000000,11.00000000;106.65000000,10.95000000;106.70000000,11.00000000;106.70000000,11.00000000";
  const catchment = {type: "FeatureCollection", features: [{
    type: "Feature", properties: {minutes: 20}, geometry: {type: "Polygon", coordinates: [[
      [106.46, 10.96], [106.54, 10.96], [106.54, 11.04], [106.46, 11.04], [106.46, 10.96],
    ]]},
  }]};
  let optimizationRejects = true;
  let hostedRoute = false;
  let allowRoutes = false;
  let allowEdit = false;
  let account = "fixture";
  let bookmarkConflict = false;
  let bookmarkDenied = false;
  let bookmarkScopeMismatch = false;
  const bookmarkWrites: unknown[] = [];
  const bookmarksByScope = new Map<string, {revision: number; items: unknown[]}>();
  const uploads: Array<{assetId:string; filename:string; data:{features:Array<{geometry:{type:string};properties:unknown}>}}> = [];
  const confirmations: Array<{source_asset_id:string; inspection_fingerprint:string; selected_member:string; declared_source_crs:number;target_crs:number;layer_name:string}> = [];
  const scopePath = "/api/v1/organizations/" + org + "/projects/" + projectId;
  const fingerprint = "a".repeat(64);
  const locatorFeature = {
    feature_id: "unloaded-point", attributes: {name: "Đối tượng trên máy chủ"}, geometry_state: "present",
    geometry: {type: "Point", coordinates: [106.75, 10.84], coordinate_reference: {code: 4326}},
  };
  const locatorLayer = {
    id: "unloaded-layer", organization_id: org, project_id: projectId, source_id: "locator-source",
    name: "Lớp trên máy chủ", lifecycle: "active", layer_revision: 2,
    capabilities: [{name: "feature_read", actor_authorized: true, available: true, technical_supported: true}],
    source: {
      lifecycle: "active", validation_state: "ready", stored_crs: {code: 4326}, feature_count: 1,
      content_revision: fingerprint, schema_revision: "b".repeat(64),
      schema: {fields: [], geometry_family: "Point", dimensions: "XY"},
    },
  };
  let locatorScopeMismatch = true;
  let locatorLayerRevision = 3;
  let locatorFeatureReads = 0;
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
    if (path.endsWith("/navigation/locator")) {
      expect(path).toBe(scopePath + "/navigation/locator");
      expect(route.request().method()).toBe("GET");
      expect(url.searchParams.get("q")).toBe("doi tuong tren may chu");
      expect(url.searchParams.get("kind")).toBe("feature");
      return route.fulfill({json: {
        account_id: locatorScopeMismatch ? "another-reader" : account, organization_id: org, project_id: projectId,
        items: [{
          kind: "feature", label: locatorFeature.attributes.name, feature_id: locatorFeature.feature_id,
          layer_id: locatorLayer.id, layer_name: locatorLayer.name, layer_revision: locatorLayer.layer_revision,
          source_id: locatorLayer.source_id, content_revision: locatorLayer.source.content_revision,
          schema_revision: locatorLayer.source.schema_revision,
        }],
        truncated: false,
      }});
    }
    if (path === `${scopePath}/layers/${locatorLayer.id}`) {
      return route.fulfill({json: {...locatorLayer, layer_revision: locatorLayerRevision}});
    }
    if (path === `${scopePath}/layers/${locatorLayer.id}/features/${locatorFeature.feature_id}`) {
      locatorFeatureReads++;
      expect(Object.fromEntries(url.searchParams)).toEqual({
        content_revision: locatorLayer.source.content_revision, schema_revision: locatorLayer.source.schema_revision,
        include_geometry: "true", response_crs: "4326",
      });
      return route.fulfill({json: {feature: locatorFeature, context: {
        organization_id: org, project_id: projectId, layer_id: locatorLayer.id, source_id: locatorLayer.source_id,
        content_revision: locatorLayer.source.content_revision, schema_revision: locatorLayer.source.schema_revision,
        geometry_included: true, response_crs: {code: 4326},
      }}});
    }
    const bookmarkPath = /^\/api\/v1\/organizations\/([^/]+)\/projects\/([^/]+)\/me\/navigation-bookmarks$/.exec(path);
    if (bookmarkPath) {
      const scope = {account_id: account, organization_id: bookmarkPath[1], project_id: bookmarkPath[2]};
      const key = JSON.stringify(scope);
      const state = bookmarksByScope.get(key) ?? {revision: 0, items: []};
      if (bookmarkDenied) return route.fulfill({status:403,json:{}});
      if (route.request().method() === "PUT") {
        expect(route.request().headers()["x-openvietgis-csrf"]).toBe("fixture-csrf");
        const body = route.request().postDataJSON();
        expect(body.scope).toEqual(scope);
        expect(body.crs).toBe("EPSG:4326");
        expect(body.revision).toBe(state.revision);
        bookmarkWrites.push(body);
        if (bookmarkConflict) {
          bookmarkConflict = false;
          bookmarksByScope.set(key, {...state, revision: state.revision + 1});
          return route.fulfill({status:409,json:{}});
        }
        const saved = {revision: state.revision + 1, items: body.items};
        bookmarksByScope.set(key, saved);
        return route.fulfill({json:{scope,crs:"EPSG:4326",...saved}});
      }
      expect(route.request().method()).toBe("GET");
      if (bookmarkScopeMismatch) {
        const original = bookmarksByScope.get(JSON.stringify({account_id:"fixture",organization_id:org,project_id:projectId}));
        return route.fulfill({json:{scope:{...scope,account_id:"fixture"},crs:"EPSG:4326",...original}});
      }
      return route.fulfill({json:{scope,crs:"EPSG:4326",...state}});
    }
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
    if (path.endsWith("/routing/matrix")) {
      expect(Object.fromEntries(url.searchParams)).toEqual({profile:"motor_scooter",sources:itinerary,targets:itinerary});
      return route.fulfill({json: {...network,
        durations_s: [[0,60,null,180],[120,0,30,45],[120,40,0,0],[120,40,0,0]],
        distances_km: [[0,0.6,null,8],[0.8,0,0.2,0.6],[5,0.4,0,0],[5,0.4,0,0]],
      }});
    }
    if (path.endsWith("/routing/isochrone")) {
      expect(Object.fromEntries(url.searchParams)).toEqual({profile:"motor_scooter",lon:"106.5",lat:"11",minutes:"10,20"});
      return route.fulfill({json:{...network,areas:catchment}});
    }
    if (path.endsWith("/routing/optimize")) {
      expect(Object.fromEntries(url.searchParams)).toEqual({profile:"motor_scooter",locations:itinerary});
      if(optimizationRejects)return route.fulfill({status:503,json:{}});
      return route.fulfill({json:{...routeBody,...network,visit_order:[0,2,1,3],shape_format:"polyline6",
        route:{trip:{...routeBody.route.trip,summary:{length:1.5,time:95}}}}});
    }
    if (path.endsWith("/routing/route")) {
      delayedRequests.push(route.request().url());
      const stale = !allowRoutes;
      if (stale) await delayedRoute;
      const trip = routeBody.route.trip;
      if (url.searchParams.has("alternatives")) {
        expect(url.searchParams.get("alternatives")).toBe("2");
        expect(url.searchParams.has("via")).toBe(false);
        expect(hostedRoute).toBe(false);
        if (alternateMode === "error") return route.fulfill({status: 503, json: {}});
        return route.fulfill({json: {...routeBody, alternatives_supported: true,
          route: {trip, alternates: alternateMode === "routes" ? [alternate] : []}}});
      }
      const responseTrip = stale ? {...trip, summary: {length: 99, time: 60}} : hostedRoute ? {
        ...trip, legs: [{shape: trip.legs[0]!.shape, maneuvers: [
          {type: "Left", instruction: "Turn left onto Lê Lợi.", length: 2, time: 120},
        ]}],
      } : trip;
      return route.fulfill({json: {...routeBody, alternatives_supported: !hostedRoute && !url.searchParams.has("via"),
        route: {trip: responseTrip}}});
    }
    if (path.endsWith("/search/suggest")) {
      return route.fulfill({json: url.searchParams.get("q") === "phạm vi" ? {...places, items:[area]} : places});
    }
    if (path === "/api/v1/search") return route.fulfill({status: 503, json: {}});
    if (path.endsWith("/me")) return route.fulfill({json: {id: account, display_name: "Fixture", status: "active"}});
    if (path.endsWith("/me/organizations")) return route.fulfill({json: [{id: org, name: "Fixture", role: "owner", status: "active"}]});
    if (path.endsWith("/projects")) return route.fulfill({json: [project, anotherProject]});
    if (path.endsWith("/projects/" + projectId)) return route.fulfill({json: project});
    if (path.endsWith("/projects/" + anotherProject.id)) return route.fulfill({json: anotherProject});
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
  const savedRegion = (root: typeof panel) => root.getByRole("region", {name:"Dấu trang địa điểm cá nhân"});
  const saved2d = savedRegion(panel);
  await saved2d.getByRole("button",{name:"Lưu địa điểm",exact:true}).click();
  await expect(saved2d.getByText("Đã cập nhật địa điểm đã lưu.",{exact:true})).toBeVisible();
  expect(bookmarkWrites).toHaveLength(1);
  expect(bookmarkWrites[0]).toMatchObject({scope:{account_id:"fixture",organization_id:org,project_id:projectId},revision:0,
    items:[{label:place.label,point:place.point,source:place.source,attribution:places.attribution,osm_id:42,osm_type:"node"}]});
  await saved2d.getByRole("button",{name:"Địa điểm đã lưu",exact:true}).click();
  const savedList2d=saved2d.getByRole("list",{name:"Địa điểm đã lưu"});
  await expect(savedList2d.getByRole("button",{name:place.label,exact:true})).toBeVisible();
  bookmarkConflict=true;
  await savedList2d.getByRole("button",{name:"Xóa địa điểm "+place.label,exact:true}).click();
  await expect(saved2d.getByText("Danh sách đã thay đổi ở phiên khác. Đã tải bản mới nhất.")).toBeVisible();
  await savedList2d.getByRole("button",{name:place.label,exact:true}).click();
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

  const instructions=panel.getByRole("list",{name:"Các bước chỉ đường"});
  await expect(instructions.getByText("Rẽ phải · Nguyễn Huệ · 1.50 km",{exact:true})).toBeVisible();
  await expect(instructions.getByText("Turn right onto Nguyễn Huệ.",{exact:true})).toBeVisible();
  await expect(instructions.getByText("Provider-specific instruction.",{exact:true})).toBeVisible();
  const alternatives=panel.getByRole("button",{name:"Tìm tuyến thay thế",exact:true});
  await alternatives.press("Enter");
  await expect(panel.getByRole("alert")).toHaveText("Không thể tải tuyến thay thế. Bạn vẫn có thể dùng tuyến đang xem.");
  await expect(panel.getByText("2.0 km · 2 phút",{exact:true})).toBeVisible();
  await expect(page.locator(".ovg-navigation-pin")).toHaveText(["A","B"]);
  alternateMode="routes";
  await alternatives.click();
  const routePicker=panel.getByRole("combobox",{name:"Tuyến đường",exact:true});
  await expect(routePicker).toBeVisible();
  await routePicker.press("ArrowDown");
  await expect(routePicker).toHaveValue("1");
  await expect(panel.getByText("3.0 km · 4 phút",{exact:true})).toBeVisible();
  await expect(instructions.getByText("Vào vòng xuyến, ra ở lối thứ 2 · 3.00 km",{exact:true})).toBeVisible();
  const alternateDownload=page.waitForEvent("download");
  await panel.getByRole("button",{name:"Xuất tuyến GeoJSON"}).click();
  const alternateFile=await alternateDownload;
  const alternateData=JSON.parse(await readFile(await alternateFile.path(),"utf8"));
  expect(alternateData.features[0]).toMatchObject({
    geometry:{type:"LineString",coordinates:[[0,0],[0,0.1]]},properties:{distance_km:3,duration_s:240},
  });
  alternateMode="empty";
  await calculate.click();
  await alternatives.click();
  await expect(panel.getByText("Nhà cung cấp không trả về tuyến thay thế.")).toBeVisible();
  await expect(routePicker).toHaveCount(0);
  hostedRoute=true;
  await calculate.click();
  await expect(instructions.getByText("Rẽ trái · 2.00 km",{exact:true})).toBeVisible();
  await expect(alternatives).toHaveCount(0);
  hostedRoute=false;
  console.log("PASS SPEC070 alternatives: capability, failure recovery, keyboard preview, localized steps and selected GeoJSON");

  const addStop=panel.getByRole("button",{name:"Thêm điểm dừng",exact:true});
  const routesBeforeStops=delayedRequests.length;
  const stop=(index:number)=>panel.getByRole("textbox",{name:"Điểm dừng "+index,exact:true});
  await addStop.click();
  await expect(calculate).toBeDisabled();
  await expect(panel.getByText("2.0 km · 2 phút",{exact:true})).toHaveCount(0);
  await stop(1).fill("địa điểm");
  await expect(suggestion).toBeVisible();
  await stop(1).press("ArrowDown");
  await suggestion.press("Enter");
  await expect(stop(1)).toHaveValue(place.label);
  await addStop.click();
  await stop(2).fill("106.65, 10.95");
  await panel.getByRole("button",{name:"Đưa điểm dừng 2 lên"}).click();
  await expect(stop(1)).toHaveValue("106.65, 10.95");
  await expect(stop(2)).toHaveValue(place.label);
  await panel.getByRole("combobox",{name:"Phương tiện"}).selectOption("motor_scooter");
  await calculate.click();
  await expect.poll(()=>delayedRequests.length).toBe(routesBeforeStops+1);
  const withStops=new URL(delayedRequests[routesBeforeStops]!).searchParams;
  expect(withStops.get("via")).toBe("106.65,10.95;106.7,11");
  expect(withStops.get("profile")).toBe("motor_scooter");
  await expect(page.locator(".ovg-navigation-pin")).toHaveText(["A","1","2","B"]);
  await expect(alternatives).toHaveCount(0);

  await panel.getByText("Phân tích mạng",{exact:true}).press("Enter");
  await panel.getByRole("button",{name:"Tính ma trận hành trình"}).click();
  const matrix=panel.getByRole("region",{name:"Ma trận hành trình"});
  await expect(matrix.getByRole("columnheader")).toHaveText(["Từ / đến","A","1","2","B"]);
  await expect(matrix.getByRole("row").nth(1).getByRole("cell")).toHaveText([
    "0 phút · 0 km","1 phút · 0,6 km","Không có tuyến","3 phút · 8 km",
  ]);
  const contourInput=panel.getByRole("textbox",{name:"Mốc thời gian từ A (phút)"});
  const isochroneButton=panel.getByRole("button",{name:"Vẽ vùng tiếp cận từ A"});
  await contourInput.fill("15, 15");
  await expect(isochroneButton).toBeDisabled();
  await contourInput.fill("10, 20");
  await isochroneButton.click();
  await expect(panel.getByText("Mốc trên bản đồ · 20 phút")).toBeVisible();
  const cameraCoordinates=page.getByLabel("Tọa độ kinh độ, vĩ độ · Enter để di chuyển tới");
  await expect.poll(async ()=>{
    const [lon,lat]=(await cameraCoordinates.inputValue()).split(",").map(Number);
    return Math.abs(lon!-106.5)+Math.abs(lat!-11);
  },{timeout:8000}).toBeLessThan(0.04);
  const areaDownload=page.waitForEvent("download");
  await panel.getByRole("button",{name:"Xuất vùng tiếp cận GeoJSON"}).click();
  const isochroneFile=await areaDownload;
  expect(isochroneFile.suggestedFilename()).toBe("openvietgis-isochrone.geojson");
  expect(JSON.parse(await readFile(await isochroneFile.path(),"utf8")).features[0]).toEqual({
    ...catchment.features[0],properties:{minutes:20,source:network.source,attribution:network.attribution,profile:"motor_scooter"},
  });
  const optimize=panel.getByRole("button",{name:"Tối ưu thứ tự điểm dừng"});
  await optimize.click();
  await expect(panel.getByRole("alert")).toContainText("Không thể phân tích mạng");
  await expect(panel.getByText("2.0 km · 2 phút",{exact:true})).toBeVisible();
  await expect(stop(1)).toHaveValue("106.65, 10.95");
  optimizationRejects=false;
  await optimize.click();
  await expect(panel.getByText("Đã sắp xếp điểm dừng theo tuyến tối ưu.")).toBeVisible();
  await expect(matrix).toHaveCount(0);
  await expect(stop(1)).toHaveValue(place.label);
  await expect(stop(2)).toHaveValue("106.65, 10.95");
  await expect(page.locator(".ovg-navigation-pin")).toHaveText(["A","1","2","B"]);
  // Restore the explicit pre-optimization order for the reversal case below.
  await panel.getByRole("button",{name:"Đưa điểm dừng 2 lên"}).click();
  await expect(panel.getByText("Mốc trên bản đồ · 20 phút")).toHaveCount(0);
  console.log("PASS SPEC070 network analysis: directed matrix, unreachable cells, isochrone camera and export, optimization and outage recovery");

  await panel.getByRole("button",{name:"Đảo chiều A ↔ B"}).click();
  await expect(from).toHaveValue(place.label);
  await expect(to).toHaveValue("106.5, 11");
  await expect(stop(1)).toHaveValue(place.label);
  await expect(stop(2)).toHaveValue("106.65, 10.95");
  await expect(panel.getByText("2.0 km · 2 phút",{exact:true})).toHaveCount(0);
  await panel.getByRole("button",{name:"Xóa điểm dừng 1"}).click();
  await expect(stop(1)).toHaveValue("106.65, 10.95");

  const canvas=page.getByTestId("map-canvas").locator("canvas.maplibregl-canvas");
  const mapBounds=await canvas.boundingBox();
  expect(mapBounds).not.toBeNull();
  await canvas.click({button:"right",position:{x:Math.floor(mapBounds!.width*.60),y:Math.floor(mapBounds!.height*.48)}});
  await page.getByRole("menuitem",{name:"Thêm điểm dừng tại đây"}).click();
  await expect(stop(2)).toHaveValue(/^-?\d+(?:\.\d+)?, -?\d+(?:\.\d+)?$/);
  await expect(from).toHaveValue(place.label);
  await expect(to).toHaveValue("106.5, 11");

  const stopList=Array.from({length:7},(_,index)=>`${106+index/10}, 11`).join(";");
  await stop(1).evaluate((input,value)=>{
    const data=new DataTransfer();
    data.setData("text/plain",value);
    input.dispatchEvent(new ClipboardEvent("paste",{bubbles:true,cancelable:true,clipboardData:data}));
  },stopList);
  await expect(stop(8)).toBeVisible();
  await expect(addStop).toBeDisabled();
  await expect(calculate).toBeEnabled();
  console.log("PASS SPEC070 waypoints: search, coordinates, reordering, reversal, map context, profile and limit");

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
  const saved3d=savedRegion(globeSearch);
  await saved3d.getByRole("button",{name:"Địa điểm đã lưu",exact:true}).click();
  await saved3d.getByRole("list",{name:"Địa điểm đã lưu"}).getByRole("button",{name:place.label,exact:true}).click();
  await expect(globeInput).toHaveValue(place.label);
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

  await modes.getByRole("button",{name:"2D",exact:true}).click();
  await expect(hud).toHaveCount(0);

  async function openBookmarksFor(project: string) {
    await page.goto(`${origin}/app/organizations/${org}/projects/${project}`,{waitUntil:"domcontentloaded"});
    await toggle.click({timeout:25000});
    await saved2d.getByRole("button",{name:"Địa điểm đã lưu",exact:true}).click();
  }
  await openBookmarksFor(anotherProject.id);
  await expect(saved2d.getByText("Chưa lưu địa điểm nào trong dự án này.")).toBeVisible();
  await expect(savedList2d).toHaveCount(0);
  account="another-reader";
  await openBookmarksFor(projectId);
  await expect(saved2d.getByText("Chưa lưu địa điểm nào trong dự án này.")).toBeVisible();
  bookmarkScopeMismatch=true;
  await saved2d.getByRole("button",{name:"Địa điểm đã lưu",exact:true}).click();
  await saved2d.getByRole("button",{name:"Địa điểm đã lưu",exact:true}).click();
  await expect(saved2d.getByText("Không thể truy cập địa điểm đã lưu trong dự án.")).toBeVisible();
  await expect(savedList2d).toHaveCount(0);
  bookmarkScopeMismatch=false;
  account="fixture";
  bookmarkDenied=true;
  await openBookmarksFor(projectId);
  await expect(saved2d.getByText("Không thể truy cập địa điểm đã lưu trong dự án.")).toBeVisible();
  await expect(savedList2d).toHaveCount(0);
  bookmarkDenied=false;
  await saved2d.getByRole("button",{name:"Địa điểm đã lưu",exact:true}).click();
  await saved2d.getByRole("button",{name:"Địa điểm đã lưu",exact:true}).click();
  await savedList2d.getByRole("button",{name:"Xóa địa điểm "+place.label,exact:true}).click();
  await expect(saved2d.getByText("Chưa lưu địa điểm nào trong dự án này.")).toBeVisible();
  expect(bookmarkWrites).toHaveLength(3);
  console.log("PASS SPEC070 bookmarks: viewer writes, 2D/3D reuse, scope and authorization checks, conflict recovery and deletion");

  await close.click();
  const results = page.getByRole("dialog", {name: "Kết quả tra cứu"});
  const hit = results.getByRole("button", {name: `${locatorFeature.attributes.name} · ${locatorLayer.name}`, exact: true});
  async function searchLocator(query: string) {
    await page.keyboard.press("Control+k");
    const command = page.getByRole("textbox", {name: "Dòng lệnh GIS"});
    await command.fill(query);
    await command.press("Enter");
  }
  await searchLocator("place: ha noi");
  await expect(results.getByRole("status")).toHaveText("Dịch vụ địa chỉ OSM chưa sẵn sàng.");
  await results.getByRole("button", {name: "Đóng", exact: true}).click();
  await searchLocator("feature: doi tuong tren may chu");
  await expect(results.getByRole("alert")).toHaveText("Phạm vi tìm kiếm đã thay đổi.");
  await expect(hit).toHaveCount(0);
  await results.getByRole("button", {name: "Đóng", exact: true}).click();
  locatorScopeMismatch = false;
  await searchLocator("feature: doi tuong tren may chu");
  await hit.click();
  await expect(results.getByRole("alert")).toHaveText("Kết quả đã đổi. Hãy tìm lại.");
  expect(locatorFeatureReads).toBe(0);
  locatorLayerRevision = locatorLayer.layer_revision;
  await hit.click();
  await expect(results).toHaveCount(0);
  const inspector = page.getByTestId("map-inspector");
  await expect(inspector.getByRole("heading", {name: locatorFeature.attributes.name})).toBeVisible();
  await expect(inspector.getByLabel("Kinh độ")).toHaveValue("106.75");
  await expect(inspector.getByLabel("Vĩ độ")).toHaveValue("10.84");
  expect(locatorFeatureReads).toBe(1);
  console.log("PASS SPEC070 project locator: keyboard search for an unloaded feature, account scope, stale layer revision and pinned feature selection");
} finally {
  await browser.close();
  server.httpServer.close();
  server.httpServer.closeAllConnections?.();
  server.httpServer.unref();
}
