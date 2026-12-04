import type {SpatialLayer} from "../../../../../packages/client-sdk/src/spatial";
import type {getFeatureVersions} from "../../../../../packages/client-sdk/src/collaboration-lifecycle";
import type {EditBody} from "../../../../web-next/src/editing/edit-transaction";

export type EditOperation=EditBody["operations"][number];
export function versionOperations(layer:SpatialLayer, operations:EditOperation[], response:Awaited<ReturnType<typeof getFeatureVersions>>) {
  const ids=new Set(operations.map(op=>op.feature_id));
  if(!ids.size || ids.size!==operations.length || response.source_id!==layer.source_id ||
    response.content_revision!==layer.source.content_revision || response.schema_revision!==layer.source.schema_revision ||
    response.items.length!==ids.size)throw Error("Tập đối tượng hoặc revision đã đổi.");
  const versions=new Map(response.items.map(v=>[v.feature_id,v]));
  return operations.map(op=>{
    const v=versions.get(op.feature_id);
    if(!v || v.tombstone!==false || v.exists!==(op.op_type!=="create") ||
      !(v.feature_revision===null || (v.exists && typeof v.feature_revision==="string" && v.feature_revision.length>0)))
      throw Error("FID đã thay đổi: "+op.feature_id);
    return {...op,expected_feature_revision:v.feature_revision};
  });
}
