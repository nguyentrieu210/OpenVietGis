import type {WorkbenchFeatureContext} from "../../feature-panels";
import type {SpatialLayer} from "../../project-data";
import type {StudioRow} from "../../../../web-next/src/studio-contract";
import {projectApiPath} from "../../../../../packages/client-sdk/src/http";
import {validRaster} from "../../../../web-next/src/raster/raster-contract";

export async function readRasterCatalog(client:WorkbenchFeatureContext["client"],org:string,pid:string,signal:AbortSignal) {
  const data=await client.request<{items:unknown[]}>(projectApiPath(org,pid)+"/raster/layers",{signal,cache:"no-store"});
  signal.throwIfAborted();
  if(!Array.isArray(data.items) || !data.items.every(validRaster) || new Set(data.items.map(r=>r.id)).size!==data.items.length)
    throw Error("Danh mục có metadata raster không hợp lệ. / Invalid raster catalog metadata.");
  return data.items;
}

export function readableRasterInput(layer: SpatialLayer | undefined) {
  return !!layer?.source_id && layer.lifecycle === "active" &&
    layer.capabilities.some(c => c.name === "feature_read" && c.available && c.actor_authorized &&
      c.technical_supported !== false);
}

export function rasterInputBudget(layer: SpatialLayer | undefined, mode: "zonal" | "terrain") {
  const count = layer?.source.feature_count;
  if (!readableRasterInput(layer) || typeof count !== "number" ||
      !Number.isSafeInteger(count) || count < 1 || count > (mode === "zonal" ? 100 : 8000)) return 0;
  return count;
}

export async function loadRasterSelection(ctx: WorkbenchFeatureContext, layer: SpatialLayer,
  id: string, signal: AbortSignal): Promise<StudioRow[]> {
  if (!readableRasterInput(layer)) throw new Error("Chưa xác minh quyền đọc đối tượng đã chọn.");
  const {getSpatialFeature} = await import("../../../../../packages/client-sdk/src/spatial");
  const {verifyReadContext, validFeatureIdentity} = await import("../../../../web-next/src/spatial-snapshot-guard");
  signal.throwIfAborted();
  const detail = await getSpatialFeature(ctx.client, ctx.project.organization_id, ctx.project.id, layer.id, id, {
    content_revision: layer.source.content_revision, schema_revision: layer.source.schema_revision,
    include_geometry: true, response_crs: 4326,
  }, signal);
  signal.throwIfAborted();
  verifyReadContext(detail.context, layer, ctx.project.organization_id, ctx.project.id);
  const feature = detail.feature;
  if (!validFeatureIdentity(feature) || feature.feature_id !== id || feature.geometry_state !== "present" ||
      feature.geometry?.type !== "Polygon") throw new Error("Cần chọn một đối tượng Polygon còn hiệu lực.");
  return [{key: layer.source_id + ":" + id, layer, feature, color: "",
    geometry: {type: "Polygon", coordinates: feature.geometry.coordinates}}];
}

export async function loadRasterInputs(ctx: WorkbenchFeatureContext, layer: SpatialLayer,
  mode: "zonal" | "terrain", signal: AbortSignal): Promise<StudioRow[]> {
  const limit = rasterInputBudget(layer, mode);
  if (!limit) throw new Error("Lớp đã chọn chưa đủ điều kiện để đọc toàn bộ hình học.");
  const {readSpatialFeatures} = await import("../../../../../packages/client-sdk/src/spatial");
  const {verifyFeaturePage, completeSnapshot} = await import("../../../../web-next/src/spatial-snapshot-guard");
  const rows: StudioRow[] = [];
  const seen = new Set<string>();
  const cursors = new Set<string>();
  let cursor: string | undefined;
  let vertices = 0;
  do {
    signal.throwIfAborted();
    const size = Math.min(64, limit - rows.length);
    if (size <= 0) throw new Error("Số lượng đối tượng vượt phạm vi đã duyệt.");
    const page = await readSpatialFeatures(ctx.client, ctx.project.organization_id, ctx.project.id, layer.id, {
      content_revision: layer.source.content_revision, schema_revision: layer.source.schema_revision,
      response_crs: 4326, include_geometry: true, limit: size, after_feature_id: cursor,
    });
    signal.throwIfAborted();
    const ids = verifyFeaturePage(page, layer, ctx.project.organization_id, ctx.project.id, size, seen, cursors);
    for (const id of ids) seen.add(id);
    for (const feature of page.items) {
      const geo = feature.geometry_state === "present" ? feature.geometry : null;
      if (geo?.type === "Polygon") vertices += geo.coordinates.reduce((sum, ring) => sum + ring.length, 0);
      else if (geo?.type === "LineString") vertices += geo.coordinates.length;
      else if (geo?.type === "Point") vertices++;
      if (vertices > 8000) throw new Error("Vượt giới hạn 8.000 đỉnh. Hãy chọn lớp nhỏ hơn.");
      rows.push({key: layer.source_id + ":" + feature.feature_id, layer, feature, color: "",
        geometry: geo ? {type: geo.type, coordinates: geo.coordinates} as StudioRow["geometry"] : null});
    }
    cursor = page.next_after_feature_id ?? undefined;
    if (cursor) cursors.add(cursor);
  } while (cursor);
  if (!completeSnapshot(rows, limit)) throw new Error("Hình học hoặc số lượng đối tượng khác phiên bản đã chọn.");
  return rows;
}
