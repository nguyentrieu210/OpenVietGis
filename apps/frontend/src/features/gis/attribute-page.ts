import type {SpatialFeature, SpatialFeaturePage, SpatialFeatureReadContext, SpatialLayer} from "../../../../../packages/client-sdk/src/spatial";

export function verifyAttributeContext(c: SpatialFeatureReadContext, layer: SpatialLayer) {
  if(!c || c.organization_id!==layer.organization_id || c.project_id!==layer.project_id || c.layer_id!==layer.id ||
    c.source_id!==layer.source_id || c.content_revision!==layer.source.content_revision || c.schema_revision!==layer.source.schema_revision ||
    c.geometry_included!==false || c.response_crs!==null) throw Error("Sai phạm vi hoặc revision bảng thuộc tính.");
}
export function validAttributeRecord(row: SpatialFeature) {
  return !!row && typeof row.feature_id==="string" && row.feature_id.length>0 && row.feature_id.length<=512 &&
    row.attributes && typeof row.attributes==="object" && !Array.isArray(row.attributes) && row.geometry==null;
}
export function verifyAttributePage(page: SpatialFeaturePage, layer: SpatialLayer, limit: number, cursors: readonly string[]) {
  verifyAttributeContext(page.context,layer);
  if(!Array.isArray(page.items) || page.items.length>limit)throw Error("Trang thuộc tính vượt giới hạn.");
  const ids=new Set<string>();
  for(const row of page.items) {
    if(!validAttributeRecord(row) || ids.has(row.feature_id) || cursors.includes(row.feature_id))throw Error("Dữ liệu thuộc tính hoặc FID không hợp lệ.");
    ids.add(row.feature_id);
  }
  if(page.next_after_feature_id!==null && (!page.next_after_feature_id || page.items.at(-1)?.feature_id!==page.next_after_feature_id))
    throw Error("Cursor bảng thuộc tính không hợp lệ.");
  return page;
}
