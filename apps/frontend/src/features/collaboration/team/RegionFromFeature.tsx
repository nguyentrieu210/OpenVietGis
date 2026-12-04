import {useCallback, useState} from "react";
import {Button} from "@openvietgis/ui-react/arco";
import {createRegion} from "../../../../../../packages/client-sdk/src/collaboration-lifecycle";
import {getSpatialFeature} from "../../../../../../packages/client-sdk/src/spatial";
import {verifyReadContext, validFeatureIdentity} from "../../../../../web-next/src/spatial-snapshot-guard";
import type {LayerProps} from "./Versions";
import {uuid} from "./policy";
import {type Authority, translate, useTeamData} from "./use-team-data";

const manage = (a: Authority) => a.organization.includes("authorization.manage_grants") && a.project.includes("project.manage");
export function RegionFromFeature({ctx, layer, feature}: LayerProps & {feature: string}) {
  const {client, project, lang} = ctx;
  const t = translate(lang);
  const [code, setCode] = useState("");
  const [name, setName] = useState("");
  const read = useCallback(async (auth: Authority, signal: AbortSignal) => {
    if (!manage(auth)) throw Error("REGION_PERMISSION");
    const result = await getSpatialFeature(client, project.organization_id, project.id, layer.id, feature, {
      content_revision:layer.source.content_revision, schema_revision:layer.source.schema_revision, include_geometry:true, response_crs:4326
    }, signal);
    verifyReadContext(result.context, layer, project.organization_id, project.id);
    const {geometry} = result.feature;
    if (!validFeatureIdentity(result.feature) || result.feature.feature_id !== feature || result.feature.geometry_state !== "present" ||
      geometry?.type !== "Polygon" || geometry.coordinate_reference.authority !== "EPSG" || geometry.coordinate_reference.coordinate_order !== "xy") {
      throw Error("REGION_REQUIRES_POLYGON");
    }
    return {type:"Polygon", coordinates:geometry.coordinates};
  }, [client, project.organization_id, project.id, layer, feature]);
  const state = useTeamData(ctx, read);
  return <form onSubmit={e => {
    e.preventDefault();
    const boundary = state.data?.value;
    if (!boundary || !code.trim() || !name.trim()) return;
    void state.act(manage, async token => {
      const result = await createRegion(client, project.organization_id, project.id, token, {name:name.trim(), code:code.trim(), boundary});
      if (!uuid.test(result.id) || result.boundary_revision !== 1) throw Error("REGION_RECEIPT");
      return t("Đã tạo vùng", "Region created") + " · " + result.id + " · r1";
    });
  }}>
    <p>{layer.name} · {feature} · {layer.source.content_revision} · EPSG:4326</p>
    <label>{t("Mã vùng", "Region code")}<input value={code} required maxLength={64} onChange={e => setCode(e.target.value)}/></label>
    <label>{t("Tên vùng", "Region name")}<input value={name} required maxLength={160} onChange={e => setName(e.target.value)}/></label>
    <Button htmlType="submit" size="small" disabled={state.busy || !state.data || project.status !== "active" || !name.trim() || !code.trim() || !!state.receipt}>
      {t("Tạo vùng từ đa giác này", "Create region from this polygon")}</Button>
    {state.error && <p role="alert">{state.error}</p>}{state.receipt && <p role="status">{state.receipt}</p>}
  </form>;
}
