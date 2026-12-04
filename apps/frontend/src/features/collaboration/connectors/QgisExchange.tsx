import {useCallback, useEffect, useState, type FormEvent} from "react";
import {Button} from "@openvietgis/ui-react/arco";
import {downloadIntegrationLayerExport, getIntegrationHubAdapterProfile, previewQgisGpkgSync,
  type IntegrationExportFormat, type IntegrationAdapterProfileResponse, type IntegrationSyncPreviewResponse} from "../../../../../../packages/client-sdk/src/integration-hub";
import type {WorkbenchFeatureContext} from "../../../feature-panels";
import {loadCsrfToken} from "../../../project-data";
import {notice, translate, useConnectorRequest} from "./scope";

export function QgisExchange({client, project, accountId, lang, activeLayerId}: WorkbenchFeatureContext) {
  const org = project.organization_id, pid = project.id;
  const t = translate(lang);
  const {run, pending, error} = useConnectorRequest(client, accountId, lang);
  const [profile, setProfile] = useState<IntegrationAdapterProfileResponse | null>(null);
  const [layerId, setLayerId] = useState(activeLayerId ?? "");
  const [diff, setDiff] = useState<IntegrationSyncPreviewResponse | null>(null);
  const [receipt, setReceipt] = useState("");
  const load = useCallback(() => {
    setProfile(null); setReceipt(""); setDiff(null);
    void run(async (api, signal) => {
      const profile = await getIntegrationHubAdapterProfile(api, org, pid, "qgis");
      signal.throwIfAborted();
      if (profile.organization_id !== org || profile.project_id !== pid || profile.adapter.key !== "qgis" ||
        profile.connection_profile?.adapter_key !== "qgis" || profile.execution_status !== "read_only_profile_ready") {
        notice(translate(lang)("Hồ sơ QGIS chưa sẵn sàng.", "QGIS profile unavailable."));
      }
      setProfile(profile);
    });
  }, [run, org, pid, lang]);
  useEffect(load, [load]);
  const layer = profile?.layers.find(row => row.layer_id === layerId);
  const supported = layer?.crs_explicit && layer.validation_state === "ready" && layer.dimensions === "XY" &&
    ["Point","LineString","Polygon"].includes(layer.geometry_family);
  const action = (name: string) => profile?.adapter.actions.some(a => a.action === name && a.allowed && a.executable_in_hub);
  const formats = (profile?.connection_profile?.export_formats ?? []).filter(f => ["geopackage","geojson","postgis_sql"].includes(f) &&
    (f !== "geojson" || layer?.stored_crs_code === 4326 || layer?.stored_crs_code === 3857));
  function download(format: IntegrationExportFormat) {
    if (!supported || !layer?.export_permitted || !action("data.export") || !formats.includes(format)) return;
    setReceipt("");
    void run(async (api, signal) => {
      const result = await downloadIntegrationLayerExport(api, org, pid, "qgis", layer.layer_id, format);
      if (!result.sha256 || result.contentRevision !== layer.content_revision || result.schemaRevision !== layer.schema_revision ||
        result.crs !== "EPSG:" + (format === "geojson" ? 4326 : layer.stored_crs_code) || result.attributeLoss) {
        notice(t("Phiên bản hoặc CRS đã thay đổi. Tải lại hồ sơ lớp.", "Revision or CRS changed. Reload the layer profile."));
      }
      const digest = await crypto.subtle.digest("SHA-256", await result.blob.arrayBuffer());
      const sha = Array.from(new Uint8Array(digest), b => b.toString(16).padStart(2, "0")).join("");
      if (sha !== result.sha256) notice(t("Tệp xuất sai SHA-256.", "Export digest mismatch."));
      signal.throwIfAborted();
      const address = URL.createObjectURL(result.blob);
      const link = document.createElement("a");
      link.href = address; link.download = result.filename;
      document.body.append(link);
      try { link.click(); } finally { link.remove(); window.setTimeout(() => URL.revokeObjectURL(address), 1000); }
      setReceipt(result.filename + " · " + result.crs + " · " + result.contentRevision + " / " + result.schemaRevision + " · SHA-256 " + sha);
    });
  }
  function preview(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!layer || !supported || !action("sync.push")) return;
    const form = new FormData(event.currentTarget);
    const file = form.get("gpkg");
    const content = String(form.get("content") ?? "").trim(), schema = String(form.get("schema") ?? "").trim();
    setDiff(null);
    void run(async (api, signal) => {
      if (!(file instanceof File) || !file.size || file.size > 16 * 1024 * 1024 || !content || !schema) {
        return notice(t("Cần tệp GPKG ≤ 16 MiB và hai revision của bản xuất.", "Supply a GeoPackage ≤ 16 MiB and both revisions from the export."));
      }
      const csrf = await loadCsrfToken(api);
      const result = await previewQgisGpkgSync(api, org, pid, layer.layer_id, {file, baseContentRevision:content, baseSchemaRevision:schema, csrfToken:csrf});
      signal.throwIfAborted();
      if (result.layer_id !== layer.layer_id || result.source_id !== layer.source_id || result.stored_crs_code !== layer.stored_crs_code ||
        result.adapter_key !== "qgis" || result.base_content_revision !== content || result.base_schema_revision !== schema ||
        !result.deletions_blocked || !/^[a-f0-9]{64}$/.test(result.diff_sha256)) notice(t("Không xác minh được bản so sánh.", "Could not verify the diff."));
      setDiff(result);
    });
  }
  return <section className="ovg-connector">
    <fieldset disabled={pending}><legend>{t("Trao đổi dữ liệu QGIS", "QGIS file exchange")}</legend>
      <Button size="mini" onClick={load}>{t("Tải hồ sơ lớp", "Reload layer profile")}</Button>
      {profile && <label>{t("Lớp", "Layer")}<select value={layer?.layer_id ?? ""} onChange={e => {setLayerId(e.target.value); setDiff(null); setReceipt("");}}>
        <option value="">{t("Chọn lớp", "Select layer")}</option>{profile.layers.map(row => <option key={row.layer_id} value={row.layer_id}>{row.name}</option>)}</select></label>}
      {layer && <><p>EPSG:{layer.stored_crs_code ?? "?"} · {layer.content_revision} / {layer.schema_revision}</p>
        {supported && action("data.export") && layer.export_permitted ? formats.map(f =>
          <Button key={f} size="mini" onClick={() => download(f)}>{t("Xuất ", "Export ") + f}</Button>)
          : <p>{t("Hồ sơ hoặc quyền của lớp chưa cho phép xuất.", "Export is unavailable for this profile or access scope.")}</p>}
        {supported && action("sync.push") && profile?.connection_profile?.sync_push_enabled && <details key={layer.layer_id}><summary>{t("So sánh GeoPackage đã sửa", "Preview edited GeoPackage")}</summary>
          <form onSubmit={preview} onChange={() => setDiff(null)}>
            <label>GeoPackage<input type="file" name="gpkg" required accept=".gpkg"/></label>
            <label>{t("Content revision lúc xuất", "Export content revision")}<input required name="content" maxLength={200}/></label>
            <label>{t("Schema revision lúc xuất", "Export schema revision")}<input required name="schema" maxLength={200}/></label>
            <Button size="mini" htmlType="submit">{t("Tải lên để so sánh", "Upload for preview")}</Button>
          </form>
          {diff && <p role="status">{t("Tạo / sửa / không đổi", "Create / update / unchanged")}: {diff.create_count} / {diff.update_count} / {diff.unchanged_count}
            {" · "}{diff.stale_revision ? t("Sai revision gốc", "Stale base") : t("Đúng revision gốc", "Base matches")}
            {" · SHA-256 " + diff.diff_sha256}</p>}
        </details>}
      </>}
    </fieldset>
    {pending && <p role="status">{t("Đang xử lý…", "Working…")}</p>}{error && <p role="alert">{error}</p>}{receipt && <output>{receipt}</output>}
  </section>;
}
