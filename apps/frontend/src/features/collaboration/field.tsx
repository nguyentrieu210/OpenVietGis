import {useEffect, useRef, useState} from "react";
import {Button} from "@openvietgis/ui-react/arco";
import {projectApiPath, ApiError} from "../../../../../packages/client-sdk/src/http";
import {createOfflinePackage, listOfflinePackages, type OfflinePackage} from "../../../../../packages/client-sdk/src/platform";
import {getSpatialLayer} from "../../../../../packages/client-sdk/src/spatial";
import {makeRecord} from "../../../../web-next/src/workbenches/features/offline/offline-store";
import {loadCsrfToken} from "../../project-data";
import type {WorkbenchFeatureContext} from "../../feature-panels";
import {requireActor} from "./session";
import {boundedBytes, currentPackage, fieldBounds, fieldLayer} from "./field-profile";
import {useFieldShell} from "./field-entry";

export function FieldOffline({client, project, layers, activeLayerId, accountId, lang, refreshLayers}: WorkbenchFeatureContext) {
  const org = project.organization_id, pid = project.id;
  const base = projectApiPath(org, pid) + "/field/packages";
  const t = (vi: string, en: string) => lang === "vi" ? vi : en;
  const [rows, setRows] = useState<OfflinePackage[] | null>(null);
  const [revision, setRevision] = useState(0);
  const [error, setError] = useState(""), [notice, setNotice] = useState("");
  const [layerId, setLayerId] = useState(activeLayerId ?? "");
  const [name, setName] = useState(""), [ttl, setTtl] = useState("48");
  const [coords, setCoords] = useState(["", "", "", ""]), [consent, setConsent] = useState(false);
  const [busy, setBusy] = useState(false), [confirmId, setConfirmId] = useState("");
  const [readingArtifact, setReadingArtifact] = useState(false);
  const operation = useRef<AbortController | null>(null);
  const [clock, setClock] = useState(Date.now);
  const shell = useFieldShell();
  const choices = layers.filter(layer => fieldLayer(layer, org, pid));
  const selected = choices.find(layer => layer.id === layerId);
  const crs = selected?.source.stored_crs?.code;
  const bounds = crs ? fieldBounds(coords, crs) : null;
  const hours = Number(ttl);
  const valid = project.status === "active" && !!rows && !!selected && !!bounds && !!name.trim() &&
    Number.isInteger(hours) && hours >= 1 && hours <= 336 && consent;

  useEffect(() => {
    const timer = window.setInterval(() => setClock(Date.now()), 1000);
    const refresh = () => {
      if (!operation.current) { setRows(null); setRevision(v => v + 1); }
    };
    window.addEventListener("focus", refresh);
    window.addEventListener("online", refresh);
    window.addEventListener("offline", refresh);
    return () => {
      window.clearInterval(timer); operation.current?.abort(); operation.current = null;
      window.removeEventListener("focus", refresh);
      window.removeEventListener("online", refresh);
      window.removeEventListener("offline", refresh);
    };
  }, []);
  useEffect(() => {
    const controller = new AbortController();
    setRows(null);
    // This endpoint enforces UnrestrictedEdit and returns only the session actor's packages.
    void client.request<{items: OfflinePackage[]}>(base, {signal: controller.signal}).then(result => {
      if (!controller.signal.aborted) { setRows(result.items); setError(""); }
    }).catch(reason => {
      if (!controller.signal.aborted) setError(reason instanceof ApiError && [401,403,404].includes(reason.status) ? "access" : "read");
    });
    return () => controller.abort();
  }, [client, base, revision]);

  async function run(action: (signal: AbortSignal) => Promise<void>, mutation = false) {
    if (operation.current) return;
    const controller = new AbortController();
    operation.current = controller; setBusy(true); setReadingArtifact(!mutation); setError(""); setNotice("");
    try { await action(controller.signal); }
    catch (reason) {
      if (controller.signal.aborted) return;
      if (reason instanceof ApiError && [401,403,404].includes(reason.status)) {
        setRows(null); setConsent(false); setError("access");
      } else {
        setError(mutation ? "outcome" : "read");
        if (mutation) setRows(null);
      }
    } finally {
      if (operation.current === controller) {
        operation.current = null; setBusy(false); setReadingArtifact(false);
      }
    }
  }
  async function issue(signal: AbortSignal) {
    if (!valid || !selected || !bounds) return;
    const current = await getSpatialLayer(client, org, pid, selected.id, signal);
    if (!fieldLayer(current, org, pid) || current.layer_revision !== selected.layer_revision ||
        current.source.content_revision !== selected.source.content_revision || current.source.schema_revision !== selected.source.schema_revision) {
      refreshLayers(); setConsent(false); setError("stale"); return;
    }
    const csrf = await loadCsrfToken(client);
    signal.throwIfAborted();
    const result = await createOfflinePackage(client, org, pid, {name: name.trim(), layer_id: selected.id,
      aoi_bbox: bounds, ttl_hours: hours, local_storage_confirmed: true}, csrf);
    signal.throwIfAborted();
    const pin = result.layer_pins[0];
    if (!currentPackage(result) || pin?.layer_id !== selected.id || pin.source_id !== current.source_id ||
        pin.content_revision !== current.source.content_revision || pin.schema_revision !== current.source.schema_revision ||
        result.crs_code !== crs) throw Error("PACKAGE_PIN_CHANGED");
    setNotice(t("Máy chủ đã cấp gói", "Server issued package") + " " + result.id);
    setRevision(v => v + 1);
  }
  async function latest(pkg: OfflinePackage) {
    const result = (await listOfflinePackages(client, org, pid)).items.find(row => row.id === pkg.id);
    if (!result || !currentPackage(result) || result.sha256 !== pkg.sha256 || result.expires_at !== pkg.expires_at)
      throw Error("STALE_PACKAGE");
    return result;
  }
  async function download(pkg: OfflinePackage, signal: AbortSignal) {
    if (!consent) return;
    const current = await latest(pkg);
    const path = base + "/" + encodeURIComponent(current.id);
    const read = async (suffix: string, limit: number) => boundedBytes(await client.requestRaw(path + suffix, {signal}), limit);
    const [snapshot, gpkg] = await Promise.all([read("/snapshot", 25 * 1024 * 1024), read("/download", 75 * 1024 * 1024)]);
    await makeRecord(current, snapshot, gpkg, accountId, org, pid);
    await latest(current);
    await requireActor(client, accountId, signal);
    if (!currentPackage(current)) throw Error("EXPIRED_PACKAGE");
    const url = URL.createObjectURL(new Blob([gpkg], {type: "application/geopackage+sqlite3"}));
    const link = document.createElement("a");
    link.download = "offline-" + current.id + ".gpkg"; link.href = url; link.click();
    window.setTimeout(() => URL.revokeObjectURL(url), 1000);
    setNotice(t("GeoPackage đã xác minh. Đã yêu cầu trình duyệt tải tệp.", "GeoPackage verified. Download requested from the browser."));
  }
  async function revoke(pkg: OfflinePackage, signal: AbortSignal) {
    await latest(pkg);
    const result = await client.request<OfflinePackage>(base + "/" + encodeURIComponent(pkg.id) + "/revoke", {method: "POST", signal});
    if (result.id !== pkg.id || !result.revoked_at) throw Error("REVOKE_UNCONFIRMED");
    setConfirmId(""); setNotice(t("Máy chủ đã thu hồi gói.", "Package revoked by the server.")); setRevision(v => v + 1);
  }

  return <section className="ovg-field" aria-label={t("Gói hiện trường", "Field packages")}>
    <Button size="mini" disabled={busy} onClick={() => setRevision(v => v + 1)}>{t("Kiểm tra quyền và tải lại", "Recheck access and refresh")}</Button>
    {shell ? <p><a href={"/offline-field/" + org + "/" + pid} target="_blank" rel="noopener noreferrer">
      {t("Mở sổ hiện trường và đồng bộ", "Open field editor and sync")}</a></p> :
      <p>{t("Bộ chạy ngoại tuyến chưa sẵn sàng trên trình duyệt này.", "Offline shell unavailable in this browser.")}</p>}
    {error && <p role="alert">{error === "access" ? t("Phiên hoặc quyền sửa toàn dự án không còn hiệu lực.", "Session or unrestricted project edit access unavailable.") :
      error === "outcome" ? t("Chưa xác nhận được kết quả. Kiểm tra danh sách gói đã cấp trước khi tiếp tục.", "Outcome unconfirmed. Refresh issued packages before continuing.") :
      error === "stale" ? t("Lớp đã thay đổi. Kiểm tra lại vùng và phiên bản.", "Layer changed. Review its bounds and revision.") :
      t("Không đọc hoặc xác minh được gói.", "Could not load or verify the package.")}</p>}
    {notice && <p role="status">{notice}</p>}
    {rows === null && !error && <p role="status">{t("Đang tải gói…", "Loading packages…")}</p>}
    <form onSubmit={event => { event.preventDefault(); void run(issue, true); }}>
      <fieldset disabled={busy || !rows || project.status !== "active"}>
        <legend>{t("Cấp gói theo vùng", "Issue package by extent")}</legend>
        <label>{t("Lớp nội bộ", "Internal layer")}<select value={selected?.id ?? ""} onChange={event => {
          setLayerId(event.target.value); setCoords(["","","",""]); setConsent(false);
        }}><option value="">{t("Chọn lớp", "Select layer")}</option>{choices.map(layer => <option key={layer.id} value={layer.id}>{layer.name}</option>)}</select></label>
        {crs && <p>EPSG:{crs} · {t("Phiên bản", "Revision")} {selected?.source.content_revision}</p>}
        <label>{t("Tên gói", "Package name")}<input required maxLength={200} value={name} onChange={e => setName(e.target.value)}/></label>
        <div className="ovg-field-coordinates">{["X min","Y min","X max","Y max"].map((label, i) =>
          <label key={label}>{label}<input type="number" step="any" required value={coords[i]}
            onChange={e => setCoords(coords.map((value, j) => i === j ? e.target.value : value))}/></label>)}</div>
        {selected?.source.extent && <Button size="mini" htmlType="button" onClick={() => {
          const e = selected.source.extent!; setCoords([e.min_x,e.min_y,e.max_x,e.max_y].map(String));
        }}>{t("Dùng biên lớp", "Use layer extent")}</Button>}
        <label>{t("Thời hạn (giờ)", "Lifetime (hours)")}<input type="number" min={1} max={336} required value={ttl} onChange={e => setTtl(e.target.value)}/></label>
      </fieldset>
      <label><span><input type="checkbox" checked={consent} disabled={busy || !rows} onChange={e => setConsent(e.target.checked)}/>{" "}
        {t("Tôi được phép lưu dữ liệu không nhạy cảm trên thiết bị này.", "I am authorized to store this non-sensitive data on this device.")}</span></label>
      <Button htmlType="submit" type="primary" size="small" disabled={!valid || busy}>{t("Cấp gói", "Issue package")}</Button>
    </form>
    {rows && <><h3>{t("Gói của tôi", "My packages")}</h3>{!rows.length && <p>{t("Chưa có gói.", "No issued packages.")}</p>}
      <ul>{rows.map(pkg => <li key={pkg.id}><strong>{pkg.name}</strong> · EPSG:{pkg.crs_code} · {pkg.feature_count} {t("đối tượng", "features")}<br/>
        {pkg.revoked_at ? t("Đã thu hồi", "Revoked") : t("Hiệu lực đến", "Expires")} {!pkg.revoked_at && new Date(pkg.expires_at).toLocaleString(lang)}
        {currentPackage(pkg, clock) && <div><Button size="mini" disabled={busy || !consent} onClick={() => void run(s => download(pkg, s))}>
          {t("Tải GeoPackage đã kiểm tra", "Download verified GeoPackage")}</Button>{" "}
          {confirmId === pkg.id ? <><Button size="mini" status="danger" disabled={busy} onClick={() => void run(s => revoke(pkg, s), true)}>{t("Xác nhận thu hồi", "Confirm revocation")}</Button>
            <Button size="mini" disabled={busy} onClick={() => setConfirmId("")}>{t("Hủy", "Cancel")}</Button></> :
            <Button size="mini" disabled={busy} onClick={() => setConfirmId(pkg.id)}>{t("Thu hồi", "Revoke")}</Button>}</div>}</li>)}</ul></>}
    {busy && <p role="status">{t("Đang xử lý…", "Working…")}</p>}
    {readingArtifact && <Button size="mini" onClick={() => operation.current?.abort()}>{t("Hủy tải tệp", "Cancel download")}</Button>}
  </section>;
}
