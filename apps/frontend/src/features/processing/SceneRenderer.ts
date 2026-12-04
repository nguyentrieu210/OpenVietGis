import {readSpatialFeatures, type SpatialFeature} from "../../../../../packages/client-sdk/src/spatial";
import {footprint3d, type Footprint} from "../../../../../packages/spatial-workspace/src/footprint3d";
import {geographic3857, sampleTerrain, validateTerrain, WEB_WORLD, type TerrainGrid} from "../../../../../packages/spatial-workspace/src/terrain";
import type {NamedModel} from "../../../../../packages/spatial-workspace/src/maplibre3d";
import {parseTileset} from "../../../../../packages/spatial-workspace/src/tileset";
import type {SelectableTileEngine} from "../../../../../packages/spatial-workspace/src/tiles3d";
import {anchorOf, checkModels, geometryPoints, modelId, modelNumbers, type SceneOptions} from "../../../../web-next/src/Spatial3DSettings";
import {featureKey, type StudioRow} from "../../../../web-next/src/studio-contract";
import {verifyFeaturePage, completeSnapshot} from "../../../../web-next/src/spatial-snapshot-guard";
import type {SceneProfile} from "../../../../web-next/src/SavedScenePanel";
import type {TilesetRecord} from "../../../../web-next/src/TilesetPanel";
import {parseTileFeature, type TileFeature} from "../../../../web-next/src/TileFeaturePanel";
import type {WorkbenchFeatureContext} from "../../feature-panels";
import {loadCsrfToken, type SpatialLayer} from "../../project-data";

type Context = Pick<WorkbenchFeatureContext, "client" | "project" | "map">;
export function sceneRow(layer: SpatialLayer, feature: SpatialFeature): StudioRow {
  const geometry = feature.geometry_state === "present" && feature.geometry?.coordinate_reference.code === 4326
    ? {type:feature.geometry.type, coordinates:feature.geometry.coordinates} as StudioRow["geometry"] : null;
  return {layer, feature, key:featureKey(layer.source_id, feature.feature_id), geometry, color:"#4e8bc4"};
}

async function footprintRows(ctx: Context, layer: SpatialLayer, signal: AbortSignal) {
  const {client, project} = ctx, expected = layer.source.feature_count;
  if (expected == null || expected < 1 || expected > 5000 || layer.project_id !== project.id || layer.organization_id !== project.organization_id ||
    !layer.capabilities.some(c => c.name === "feature_read" && c.available && c.actor_authorized)) throw Error("Lớp thiếu quyền đọc hoặc vượt 5.000 đối tượng.");
  const rows: StudioRow[] = [], ids = new Set<string>(), cursors = new Set<string>();
  let cursor: string | undefined;
  do {
    signal.throwIfAborted();
    const page = await readSpatialFeatures(client, project.organization_id, project.id, layer.id, {
      content_revision:layer.source.content_revision, schema_revision:layer.source.schema_revision, response_crs:4326,
      include_geometry:true, after_feature_id:cursor, limit:1000,
    });
    signal.throwIfAborted();
    const pageIds = verifyFeaturePage(page, layer, project.organization_id, project.id, 1000, ids, cursors);
    for (const id of pageIds) ids.add(id);
    rows.push(...page.items.map(f => sceneRow(layer, f)));
    cursor = page.next_after_feature_id ?? undefined;
    if (cursor) cursors.add(cursor);
  } while (cursor && cursors.size < 5);
  if (cursor || !completeSnapshot(rows, expected)) throw Error("Thiếu dữ liệu của phiên bản lớp đã chọn.");
  return rows;
}

type Input = {
  ctx: Context; path: string; host: HTMLElement; signal: AbortSignal; options: SceneOptions; tile: TilesetRecord | null;
  row?: StudioRow; footprint?: {layer: SpatialLayer; field: string}; view: SceneProfile | null;
  onPick: (value: string) => void; onTileFeature: (feature: TileFeature | null) => void; onStatus: (value: string) => void;
};
export async function prepareWorkbenchScene({ctx, path, host, signal, options:o, tile, row, footprint, view, onPick, onTileFeature, onStatus}: Input) {
  const {prepareCesium3d, prepareCesiumTiles3d} = await import("../../../../../packages/spatial-workspace/src/cesium3d");
  signal.throwIfAborted();
  if (tile) {
    const prefix = path + "/3d/tilesets/" + encodeURIComponent(tile.id);
    const manifest = prefix + "/tileset.json";
    const root = parseTileset(await ctx.client.request<unknown>(manifest, {signal, cache:"no-store"}));
    if (tile.provenance?.feature_picking === true) {
      const {prepareTiles3d} = await import("../../../../../packages/spatial-workspace/src/tiles3d");
      let lookup: AbortController | undefined;
      const clear = () => {lookup?.abort(); lookup = undefined;};
      signal.addEventListener("abort", clear, {once:true});
      const viewer: SelectableTileEngine = await prepareTiles3d(host, root, signal, async (uri, tileSignal) =>
        (await ctx.client.requestRaw(prefix + "/" + uri, {signal:tileSignal, cache:"no-store"})).arrayBuffer(), onStatus, hit => {
          clear(); onTileFeature(null);
          if (!hit || signal.aborted) return;
          const a = new AbortController(); lookup = a;
          const query = new URLSearchParams({uri:hit.uri, triangle:String(hit.triangle)});
          void ctx.client.request<unknown>(prefix + "/feature?" + query, {signal:a.signal, cache:"no-store"}).then(raw => {
            const feature = parseTileFeature(raw, tile, hit);
            if (!signal.aborted && !a.signal.aborted && viewer.highlightFeature(hit,feature.first_triangle,feature.triangle_count)) onTileFeature(feature);
          }).catch(e => {if (!a.signal.aborted && !signal.aborted) onStatus(String(e));});
        });
      return viewer;
    }
    return prepareCesiumTiles3d(host, root, ctx.client.url(manifest), signal, onStatus);
  }
  const configured = checkModels(o);
  if ((o.pointCloud || o.localMesh) && (configured.length || o.demId || footprint)) throw Error("LAS/2DM dùng cảnh riêng với cao độ ellipsoid.");
  let grid: TerrainGrid | undefined;
  if (o.demId) {
    if (!o.ack || !o.label.trim()) throw Error("Xác nhận đơn vị mét và mốc cao độ DEM.");
    await loadCsrfToken(ctx.client); signal.throwIfAborted();
    const raw = await ctx.client.request<unknown>(path + "/raster/layers/" + encodeURIComponent(o.demId) + "/terrain-preview", {
      method:"POST", signal, cache:"no-store", body:JSON.stringify({elevation_unit:"metre", vertical_reference:o.reference, reference_label:o.label.trim(), acknowledge_dem:true}),
    });
    grid = validateTerrain(raw, o.demId);
    if (grid.reference_label !== o.label.trim() || grid.vertical_reference !== o.reference) throw Error("Mốc cao độ DEM không khớp.");
  }
  const models: NamedModel[] = configured.map(item => {
    const pin = item.saved?.profile;
    const xy = pin ? [pin.longitude, pin.latitude] as const : row?.key === item.rowKey && anchorOf(row.geometry);
    if (!xy) throw Error("Cần điểm neo GIS đúng phiên bản cho mô hình.");
    const ground = grid ? sampleTerrain(grid, xy[0], xy[1]) : 0;
    if (ground == null) throw Error("Điểm neo nằm ngoài DEM hoặc trong vùng NoData.");
    const n = modelNumbers(item);
    return {id:modelId(item), placement:{model:item.mesh, longitude:xy[0], latitude:xy[1], altitude:ground - (grid?.render_origin_m ?? 0) + n.offset, rotationDeg:n.rotationDeg, scale:n.scale}};
  });
  const footprints: Footprint[] = [];
  let omitted = 0;
  if (footprint) {
    const rows = await footprintRows(ctx, footprint.layer, signal);
    for (const r of rows) {
      const h = r.feature.attributes[footprint.field], g = r.geometry;
      if (typeof h !== "number" || !Number.isFinite(h) || h <= 0 || h > 10000 || (g?.type !== "Polygon" && g?.type !== "MultiPolygon")) {omitted++; continue;}
      const anchor = anchorOf(g), ground = grid && anchor ? sampleTerrain(grid, ...anchor) : 0;
      if (!anchor || ground == null || (grid && geometryPoints(g).some(p => sampleTerrain(grid!, ...p) == null))) {omitted++; continue;}
      footprints.push({id:r.key, geometry:g, heightMetres:h, baseMetres:ground - (grid?.render_origin_m ?? 0)});
    }
    if (!footprints.length) throw Error("Không có polygon với cao độ và hình học hợp lệ.");
  }
  const camera = {...(ctx.map?.configuration.default_viewpoint ?? {longitude:106.4, latitude:14.7, zoom:5, pitch:45, bearing:0})};
  const surface = o.pointCloud ?? o.localMesh;
  if (view) Object.assign(camera, view.camera);
  else if (surface) {
    [camera.longitude, camera.latitude] = surface.center;
    const [w,s,e,n] = surface.bounds;
    camera.zoom = Math.min(19,Math.max(3,Math.log2(360/Math.max(.0005,e-w,n-s)))); camera.pitch = 35;
  } else if (grid) {
    const [w,s,e,n] = grid.extent;
    [camera.longitude, camera.latitude] = geographic3857((w+e)/2,(s+n)/2);
    camera.zoom = Math.max(4,Math.min(19,Math.log2(2*WEB_WORLD/Math.max(e-w,n-s)))); camera.pitch = 45;
  } else if (models[0]) Object.assign(camera, {longitude:models[0].placement.longitude, latitude:models[0].placement.latitude, zoom:16, pitch:45});
  else if (row?.geometry) {
    const anchor = anchorOf(row.geometry);
    if (anchor) Object.assign(camera, {longitude:anchor[0], latitude:anchor[1], zoom:15, pitch:40});
  }
  const vectors = row?.geometry && !surface && !footprints.some(f => f.id === row.key)
    ? [{id:row.key, geometry:row.geometry, color:row.color}] : [];
  const engine = await prepareCesium3d(host, footprint3d(footprints, "EPSG:4326", grid ? "relative-terrain-reference" : "relative-flat-reference"),
    camera, signal, onPick, {terrain:grid, models, vectors, localMesh:o.localMesh, pointCloud:o.pointCloud?.points,
      pointStyle:{colorMode:o.pointCloud?.colorMode ?? "intensity", pixelSize:o.pointCloud?.pixelSize ?? 3}, onModelPick:onPick});
  if (omitted) onStatus(omitted + " polygon thiếu chiều cao, hình học hoặc mẫu DEM hợp lệ.");
  return engine;
}
