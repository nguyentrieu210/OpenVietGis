import type {IntegrationAdapterProfileResponse} from "../../../../../packages/client-sdk/src/integration-hub";
import type {SpatialLayer} from "../../project-data";
import {exportable} from "./TransferReceipt";

export function dxfLayerPin(profile:IntegrationAdapterProfileResponse,layer:SpatialLayer,org:string,pid:string) {
  if(!exportable(layer,org,pid) || profile.organization_id!==org || profile.project_id!==pid ||
    profile.scoped_access!==false || profile.default_write_policy!=="deny" || profile.adapter?.key!=="autocad" ||
    profile.execution_status!=="read_only_profile_ready" ||
    !profile.adapter.actions?.some(a=>a.action==="data.export" && a.allowed && a.executable_in_hub))return;
  return profile.layers?.find(pin=>pin.layer_id===layer.id && pin.source_id===layer.source_id &&
    pin.export_permitted && pin.crs_explicit && pin.validation_state==="ready" && pin.layer_revision===layer.layer_revision &&
    pin.content_revision===layer.source.content_revision && pin.schema_revision===layer.source.schema_revision &&
    layer.source.stored_crs && pin.stored_crs_code===layer.source.stored_crs.code);
}
