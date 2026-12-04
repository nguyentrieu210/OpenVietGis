import type {OfflinePackage} from "../../../../../packages/client-sdk/src/platform";
import type {SpatialLayer} from "../../project-data";

export function currentPackage(pkg: OfflinePackage, now = Date.now()) {
  return pkg.profile === "standard_pwa" && pkg.revoked_at === null && Date.parse(pkg.expires_at) > now;
}

export function fieldLayer(layer: SpatialLayer, org: string, project: string) {
  const {source} = layer;
  return layer.organization_id === org && layer.project_id === project &&
    source.organization_id === org && source.project_id === project && source.id === layer.source_id &&
    layer.lifecycle === "active" && source.lifecycle === "active" && source.validation_state === "ready" &&
    source.kind !== "reference_fixture" && source.schema.dimensions === "XY" &&
    ["Point", "LineString", "Polygon"].includes(source.schema.geometry_family) &&
    [4326, 3857, 4756, 5899].includes(source.stored_crs?.code ?? 0) &&
    ["edit", "offline"].every(name => layer.capabilities.some(cap =>
      cap.name === name && cap.technical_supported && cap.available && cap.actor_authorized));
}

export function fieldBounds(values: readonly string[], crs: number) {
  if (values.length !== 4 || values.some(value => !value.trim())) return null;
  const [min_x, min_y, max_x, max_y] = values.map(Number);
  if (![min_x, min_y, max_x, max_y].every(Number.isFinite) || min_x >= max_x || min_y >= max_y) return null;
  if (crs === 4326 && (min_x < -180 || max_x > 180 || min_y < -90 || max_y > 90)) return null;
  return {min_x, min_y, max_x, max_y};
}

export async function boundedBytes(response: Response, limit: number): Promise<ArrayBuffer> {
  const reader = response.body?.getReader();
  if (!reader) throw Error("EMPTY_ARTIFACT");
  const chunks: Uint8Array<ArrayBuffer>[] = [];
  let total = 0;
  try {
    if (Number(response.headers.get("content-length")) > limit) throw Error("ARTIFACT_LIMIT");
    for (;;) {
      const {done, value} = await reader.read();
      if (done) break;
      total += value.byteLength;
      if (total > limit) throw Error("ARTIFACT_LIMIT");
      chunks.push(new Uint8Array(value));
    }
    return await new Blob(chunks).arrayBuffer();
  } catch (error) { await reader.cancel(); throw error; }
  finally { reader.releaseLock(); }
}
