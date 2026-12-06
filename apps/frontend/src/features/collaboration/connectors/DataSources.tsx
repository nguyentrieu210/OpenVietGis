import {useCallback, useEffect, useState, type FormEvent} from "react";
import {Button} from "@openvietgis/ui-react/arco";
import {projectApiPath} from "../../../../../../packages/client-sdk/src/http";
import {createExternalConnection, listAllowlistedHosts, listExternalConnections, previewExternalProvider, previewExternalProviderViewport,
  type AllowlistedHost, type ExternalConnection, type ExternalProviderPreview, type ExternalViewportRequest} from "../../../../../../packages/client-sdk/src/platform";
import {loadCsrfToken} from "../../../project-data";
import type {WorkbenchFeatureContext} from "../../../feature-panels";
import {notice, permissions, scopeKey, translate, useConnectorRequest, type ConnectorScope} from "./scope";
import {activeSource as active, allowedEndpoint, previewMatches} from "./source-policy";
import {uiConfirm} from "../../../ui-dialog";

const protocols = {wms:"WMS", wmts_xyz:"WMTS / XYZ", cog_geotiff:"COG / GeoTIFF", wfs_ogc_features:"WFS / OGC API Features"};

function SourceManager({client, accountId, project, lang}: ConnectorScope) {
  const org = project.organization_id, pid = project.id;
  const t = translate(lang);
  const {run, error, pending} = useConnectorRequest(client, accountId, lang);
  const [rows, setRows] = useState<ExternalConnection[] | null>(null);
  const [hosts, setHosts] = useState<AllowlistedHost[]>([]);
  const [canEdit, setEdit] = useState(false);
  const [mustReload, setMustReload] = useState(false);
  const [selected, select] = useState("");
  const [preview, setPreview] = useState<ExternalProviderPreview | null>(null);
  const connection = rows?.find(row => row.id === selected);
  const reload = useCallback(() => {
    setRows(null); setPreview(null); setMustReload(true); setEdit(false); setHosts([]);
    void run(async (api, signal) => {
      const listed = await listExternalConnections(api, org, pid);
      signal.throwIfAborted(); setRows(listed.items);
      if ((await permissions(api, project)).edit) {
        const allowed = await listAllowlistedHosts(api, org);
        signal.throwIfAborted();
        setHosts(allowed.items.filter(row => row.enabled)); setEdit(true);
      } else { signal.throwIfAborted(); setHosts([]); setEdit(false); }
      signal.throwIfAborted(); setMustReload(false);
    });
  }, [run, org, pid, project]);
  useEffect(reload, [reload]);
  function create(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const editor = event.currentTarget;
    const form = new FormData(editor);
    const field = (key: string) => String(form.get(key) ?? "").trim();
    if (!canEdit || pending || mustReload) return;
    setPreview(null);
    void run(async (api, signal) => {
      const host = hosts.find(row => row.id === field("host"));
      const input = field("endpoint");
      if (!host || !allowedEndpoint(input, host)) {
        notice(t("URL phải khớp máy chủ, cổng và giao thức được duyệt, không chứa thông tin đăng nhập hoặc tham số.", "Use an approved host, port and scheme without embedded credentials or parameters."));
      }
      if (!(await permissions(api, project)).edit) notice(t("Quyền biên tập đã thay đổi.", "Edit access changed."));
      const csrf = await loadCsrfToken(api);
      signal.throwIfAborted();
      setMustReload(true);
      const row = await createExternalConnection(api, org, pid, {allowlist_id:host.id, endpoint_url:input, protocol:field("protocol"),
        name:field("name"), layer_identifier:field("identifier"), crs_codes:[Number(field("crs"))],
        attribution:field("attribution"), license_text:field("license")}, csrf);
      signal.throwIfAborted();
      editor.reset(); select(row.id); reload();
    });
  }
  function sample(viewport?: ExternalViewportRequest) {
    if (!connection || !active(connection)) return;
    setPreview(null);
    void run(async (api, signal) => {
      const csrf = await loadCsrfToken(api);
      const result = viewport ? await previewExternalProviderViewport(api, org, pid, connection.id, viewport, csrf)
        : await previewExternalProvider(api, org, pid, connection.id, csrf);
      signal.throwIfAborted();
      if (!previewMatches(connection, result, !!viewport)) {
        notice(t("Nguồn đã thay đổi. Tải lại danh mục.", "The source changed. Reload the catalog."));
      }
      setPreview(result);
    });
  }
  async function changeLifecycle(action: "invalidate-cache" | "revoke") {
    if (!connection || !canEdit || mustReload || !active(connection)) return;
    if (action === "revoke" && !(await uiConfirm(t("Thu hồi kết nối ", "Revoke connection ") + connection.name + "?", {danger: true, title: t("Xác nhận", "Confirm"), okLabel: t("Đồng ý", "Confirm"), cancelLabel: t("Hủy", "Cancel")}))) return;
    setPreview(null); setMustReload(true);
    void run(async (api, signal) => {
      if (!(await permissions(api, project)).edit) notice(t("Quyền biên tập đã thay đổi.", "Edit access changed."));
      const csrf = await loadCsrfToken(api);
      const path = projectApiPath(org, pid) + "/external-sources/" + encodeURIComponent(connection.id) + "/" + action;
      await api.request<ExternalConnection>(path, {method:"POST", headers:{"x-openvietgis-csrf":csrf}});
      signal.throwIfAborted(); reload();
    });
  }
  return <section className="ovg-connector" aria-label={t("Nguồn dữ liệu ngoài", "External data sources")}>
    <Button size="mini" disabled={pending} onClick={reload}>{t("Tải danh mục", "Reload catalog")}</Button>
    {pending && <p role="status">{t("Đang xử lý…", "Working…")}</p>}
    {error && <p role="alert">{error}</p>}
    {rows && <fieldset disabled={pending}><legend>{t("Kết nối chỉ đọc", "Read-only connections")}</legend>
      <label>{t("Nguồn", "Source")}<select value={connection?.id ?? ""} onChange={e => {select(e.target.value); setPreview(null);}}>
        <option value="">{t("Chọn nguồn", "Select source")}</option>
        {rows.map(row => <option key={row.id} value={row.id}>{row.name} · {protocols[row.protocol]}</option>)}</select></label>
      {!rows.length && <p>{t("Dự án chưa đăng ký nguồn ngoài.", "No registered external sources.")}</p>}
      {connection && <><p>{connection.endpoint_url}</p><p>{connection.lifecycle} · {connection.crs_codes.map(c => "EPSG:" + c).join(", ")} · gen {connection.cache_generation}</p>
        <p>{connection.attribution} · {connection.license_text}</p>
        {active(connection) && <Button size="mini" onClick={() => sample()}>{t("Xác minh và xem mẫu", "Verify and preview")}</Button>}
        {active(connection) && canEdit && <><Button size="mini" disabled={mustReload} onClick={() => void changeLifecycle("invalidate-cache")}>{t("Làm mới bộ đệm", "Invalidate cache")}</Button>
          <Button size="mini" disabled={mustReload} onClick={() => void changeLifecycle("revoke")}>{t("Thu hồi nguồn", "Revoke source")}</Button></>}
      </>}
    </fieldset>}
    {preview && <section><p>{preview.layer_identifier} · EPSG:{preview.crs} · {preview.bbox.join(", ")}</p>
      {preview.image_png_base64 && preview.capabilities.render && <img alt={preview.layer_identifier} src={"data:image/png;base64," + preview.image_png_base64}/>}
      {preview.feature_result && <p>{t("Đối tượng trong mẫu", "Sample features")}: {preview.feature_result.returned} / {preview.feature_result.request_limit} · {preview.feature_result.coverage}</p>}
      {preview.capabilities.feature_read && preview.feature_collection && <details><summary>GeoJSON</summary><pre>{JSON.stringify(preview.feature_collection, null, 2)}</pre></details>}
      <p>{preview.attribution} · {preview.license_text}</p>
      {preview.sample?.kind === "cog_window_sample" && preview.sample.allow_viewport && <form onSubmit={event => {
        event.preventDefault();
        if (preview.sample?.kind !== "cog_window_sample") return;
        const form = new FormData(event.currentTarget);
        const bbox: ExternalViewportRequest["bbox"] = [Number(form.get("xmin")), Number(form.get("ymin")), Number(form.get("xmax")), Number(form.get("ymax"))];
        const [x1,y1,x2,y2] = preview.sample.approved_bbox;
        const control = event.currentTarget.elements.namedItem("xmax") as HTMLInputElement;
        if (!(x1 <= bbox[0] && bbox[0] < bbox[2] && bbox[2] <= x2 && y1 <= bbox[1] && bbox[1] < bbox[3] && bbox[3] <= y2)) {
          control.setCustomValidity(t("Cửa sổ phải nằm trong vùng được duyệt.", "Window must lie inside the approved bounds.")); control.reportValidity(); return;
        }
        sample({crs:preview.crs, bbox, width:Number(form.get("width")), height:Number(form.get("height"))});
      }} onInput={e => (e.currentTarget.elements.namedItem("xmax") as HTMLInputElement)?.setCustomValidity("")}>
        <fieldset disabled={pending}><legend>{t("Cửa sổ COG", "COG window")}</legend>
          {["xmin","ymin","xmax","ymax"].map((key,i) => <label key={key}>{key}<input required name={key} type="number" step="any" defaultValue={preview.bbox[i]}/></label>)}
          {["width","height"].map(key => <label key={key}>{key} (px)<input required type="number" name={key} min="1" max="512" defaultValue="256"/></label>)}
          <Button size="mini" htmlType="submit">{t("Đọc cửa sổ", "Read window")}</Button>
        </fieldset>
      </form>}
    </section>}
    <details hidden={!canEdit}><summary>{t("Đăng ký nguồn dữ liệu", "Register data source")}</summary>
      <form hidden={!hosts.length} onSubmit={create}><fieldset disabled={!canEdit || pending || mustReload || !hosts.length}><legend>{t("Thông số nhà cung cấp", "Provider parameters")}</legend>
        <label>{t("Máy chủ đã duyệt", "Approved host")}<select name="host" required defaultValue=""><option value=""/>
          {hosts.map(h => <option key={h.id} value={h.id}>{h.hostname}</option>)}</select></label>
        <label>{t("Giao thức", "Protocol")}<select name="protocol">{Object.entries(protocols).map(([k,v]) => <option key={k} value={k}>{v}</option>)}</select></label>
        <label>URL<input type="url" name="endpoint" maxLength={1000} required autoComplete="off"/></label>
        <label>{t("Tên nguồn", "Source name")}<input name="name" required maxLength={200}/></label>
        <label>{t("Mã lớp", "Layer identifier")}<input name="identifier" required maxLength={200}/></label>
        <label>CRS<select name="crs" defaultValue="" required><option value=""/>{[4326,3857,4756,5899].map(n => <option key={n} value={n}>EPSG:{n}</option>)}</select></label>
        <label>{t("Ghi công", "Attribution")}<input name="attribution" maxLength={300} required/></label>
        <label>{t("Giấy phép", "License")}<input name="license" maxLength={300} required/></label>
        <Button size="mini" htmlType="submit">{t("Đăng ký kết nối", "Register connection")}</Button>
      </fieldset></form>{!hosts.length && <p>{t("Chưa có máy chủ được duyệt.", "No approved host is available.")}</p>}
    </details>
  </section>;
}

export function DataSources(ctx: WorkbenchFeatureContext) {
  return <SourceManager key={scopeKey(ctx)} {...ctx}/>;
}
