import {listSpatialLayers, type ApiClient, type SpatialLayer, type SpatialLayerList} from "@openvietgis/client-sdk";

export const WORKBENCH_EAGER_LAYER_LIMIT = 100;

export async function readWorkbenchLayers(
  client: ApiClient, organizationId: string, projectId: string, current: () => boolean,
): Promise<SpatialLayerList> {
  const items: SpatialLayer[] = [];
  const cursors = new Set<string>();
  const ids = new Set<string>();
  let after: string | null = null;
  const checkCurrent = () => {
    if (!current()) throw new DOMException("Đã đổi phạm vi dự án.", "AbortError");
  };
  // Keep the existing single-page response shape. Require explicit scope for
  // every page and row when following a continuation across requests.
  const inScope = (value: {organization_id?: string; project_id?: string}, paged: boolean) =>
    (value.organization_id === organizationId || !paged && value.organization_id === undefined) &&
    (value.project_id === projectId || !paged && value.project_id === undefined);
  for (let page = 0; page < 20; page++) {
    checkCurrent();
    const result: SpatialLayerList = await listSpatialLayers(client, organizationId, projectId, {
      limit: WORKBENCH_EAGER_LAYER_LIMIT, ...(after ? {after_id: after} : {}),
    });
    checkCurrent();
    const paged = after !== null || result?.next_after_id !== null;
    if (!result || !inScope(result,paged) || !Array.isArray(result.items) || result.items.length > WORKBENCH_EAGER_LAYER_LIMIT) {
      throw Error("Trang danh mục lớp không khớp phạm vi hoặc vượt giới hạn.");
    }
    for (const layer of result.items) {
      if (!layer || !inScope(layer,paged) || typeof layer.id !== "string" || !layer.id || layer.id.length > 512 || ids.has(layer.id)) {
        throw Error("Lớp sai phạm vi, trùng hoặc thiếu định danh trong danh mục.");
      }
      ids.add(layer.id);
      items.push(layer);
    }
    after = result.next_after_id;
    if (after === null) break;
    if (typeof after !== "string" || !after || after.length > 512 || cursors.has(after) || !result.items.length) {
      throw Error("Con trỏ danh mục lớp không hợp lệ.");
    }
    cursors.add(after);
  }
  return {organization_id: organizationId, project_id: projectId, items, next_after_id: after};
}
