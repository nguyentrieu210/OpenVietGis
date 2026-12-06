import {useCallback, useEffect, useRef, useState} from "react";
import {Button} from "@openvietgis/ui-react/arco";
import {activateQgisBinding, changeQgisBindingDraftLifecycle, createQgisBindingDraft, issueBindingPairingToken,
  listBindingPairingTokens, listIntegrationBindingDrafts, listQgisBindingCandidates, revokeBindingPairingToken,
  type BindingPairingToken, type IntegrationBindingDraft, type QgisBindingCandidate} from "../../../../../../packages/client-sdk/src/integration-hub";
import {loadCsrfToken} from "../../../project-data";
import type {WorkbenchFeatureContext} from "../../../feature-panels";
import type {ApiClient} from "../../../../../../packages/client-sdk/src/http";
import {requireActor} from "../session";
import {consumeQgisRequest, isCurrentRequest, matchesPairingScope, submitToPlugin, type QgisHandoffRequest} from "./handoff-protocol";
import {notice, permissions, scopeKey, translate, useConnectorRequest, type ConnectorScope} from "./scope";
import {QgisExchange} from "./QgisExchange";
import {QgisConflicts} from "./QgisConflicts";
import {uiConfirm} from "../../../ui-dialog";

type Props = ConnectorScope & {handoff?: QgisHandoffRequest; initialLayer?: string | null};
type Catalog = {layers: QgisBindingCandidate[]; bindings: IntegrationBindingDraft[]};
function eligible(binding: IntegrationBindingDraft, layer: QgisBindingCandidate) {
  return binding.adapter_key === "qgis" && binding.layer_id === layer.layer_id && binding.direction === "bidirectional_manual" &&
    binding.target_crs_code === layer.stored_crs_code && binding.source_crs_code === layer.stored_crs_code &&
    binding.allowed_field_ids.length > 0 && binding.allowed_field_ids.every(id => layer.allowed_field_ids.includes(id));
}

export function QgisBindings({client, project, accountId, lang, handoff, initialLayer}: Props) {
  const {organization_id: org, id: pid} = project;
  const t = translate(lang);
  const {run, pending, error} = useConnectorRequest(client, accountId, lang);
  const [catalog, setCatalog] = useState<Catalog | null>(null);
  const [layerId, setLayerId] = useState(initialLayer ?? "");
  const [bindingId, setBindingId] = useState("");
  const [tokens, setTokens] = useState<BindingPairingToken[] | null>(null);
  const [days, setDays] = useState(1);
  const [spent, setSpent] = useState(false);
  const [expired, setExpired] = useState(false);
  const issuing = useRef(false);
  const load = useCallback(async (api: ApiClient, signal: AbortSignal) => {
    const access = await permissions(api, project);
    if (!access.manage) notice(translate(lang)("Cần quyền quản trị dự án và truy cập GIS không giới hạn.", "Unrestricted project management access is required."));
    const [layers, bindings] = await Promise.all([listQgisBindingCandidates(api, org, pid), listIntegrationBindingDrafts(api, org, pid)]);
    signal.throwIfAborted();
    setCatalog({layers: layers.items, bindings: bindings.items});
  }, [lang, org, pid, project]);
  const reload = useCallback(() => {
    setCatalog(null); setTokens(null); setBindingId("");
    void run(load);
  }, [load, run]);
  useEffect(reload, [reload]);
  useEffect(() => {
    if (!handoff) return;
    const timer = window.setTimeout(() => setExpired(true), Math.max(0, handoff.expires - Date.now()));
    return () => window.clearTimeout(timer);
  }, [handoff]);

  const layer = catalog?.layers.find(row => row.layer_id === layerId);
  const bindings = catalog?.bindings.filter(row => row.layer_id === layerId && (!handoff || row.state === "active")) ?? [];
  const binding = bindings.find(row => row.id === bindingId);
  const valid = binding && layer && eligible(binding, layer);
  const locked = pending || (handoff && (spent || expired));
  function mutate(action: (api: ApiClient, csrf: string) => Promise<unknown>) {
    setCatalog(null); setTokens(null); setBindingId("");
    void run(async (api, signal) => {
      if (!(await permissions(api, project)).manage) notice(t("Quyền đã thay đổi.", "Access has changed."));
      const csrf = await loadCsrfToken(api);
      signal.throwIfAborted();
      await action(api, csrf);
      await load(api, signal);
    });
  }
  function approve() {
    if (!handoff || !valid || binding.state !== "active" || issuing.current || !isCurrentRequest(handoff)) return;
    issuing.current = true;
    void run(async (api, signal) => {
      const [access, current, candidates, csrf] = await Promise.all([permissions(api, project),
        listIntegrationBindingDrafts(api, org, pid), listQgisBindingCandidates(api, org, pid), loadCsrfToken(api)]);
      const exact = current.items.find(row => row.id === binding.id);
      const freshLayer = candidates.items.find(row => row.layer_id === layer.layer_id);
      if (!access.manage || !exact || !freshLayer || !eligible(exact, freshLayer) ||
        exact.state !== "active" || exact.revision !== binding.revision || exact.external_dataset_ref !== binding.external_dataset_ref ||
        freshLayer.source_id !== layer.source_id || exact.allowed_field_ids.join() !== binding.allowed_field_ids.join()) {
        notice(t("Quyền hoặc binding đã thay đổi. Tải lại trước khi cấp quyền.", "Access or binding changed. Reload before approving."));
      }
      await requireActor(api, accountId, signal);
      signal.throwIfAborted();
      if (!consumeQgisRequest(handoff)) notice(t("Yêu cầu đã hết hạn hoặc đã sử dụng.", "The request expired or was used."));
      setSpent(true);
      const issued = await issueBindingPairingToken(api, org, pid, exact.id, {label:"QGIS Desktop", expires_in_days:days}, csrf);
      await requireActor(api, accountId, signal);
      signal.throwIfAborted();
      const scope = {organization_id: org, project_id: pid, binding_id: exact.id, layer_id: exact.layer_id, external_dataset_ref: exact.external_dataset_ref};
      if (!isCurrentRequest(handoff) || issued.token.binding_id !== exact.id || issued.token.revoked_at ||
        !(Date.parse(issued.token.expires_at) > Date.now()) || issued.binding.state !== "active" ||
        issued.binding.id !== exact.id || issued.binding.layer_id !== layer.layer_id ||
        issued.binding.revision !== exact.revision || !matchesPairingScope(issued.pairing_code, scope, location.origin)) {
        // This request authorizes delivery only for the reviewed binding. If the server
        // issued a token for it after a change, discard that one credential explicitly.
        if (issued.token.binding_id === exact.id && issued.token.id && !issued.token.revoked_at) {
          await revokeBindingPairingToken(api, org, pid, exact.id, issued.token.id, csrf);
          notice(t("Thông tin ghép nối đã thay đổi. Đã thu hồi khóa vừa cấp.", "Pairing details changed. The newly issued token was revoked."));
        }
        notice(t("Chưa bàn giao. Kiểm tra và thu hồi mã trong bảng QGIS của dự án.", "Handoff stopped. Inspect and revoke the token in the project's QGIS panel."));
      }
      submitToPlugin(handoff, issued.pairing_code);
    }).finally(() => { issuing.current = false; });
  }
  return <section className="ovg-connector" aria-label="QGIS">
    <Button size="mini" disabled={!!locked} onClick={reload}>{t("Tải lại", "Reload")}</Button>
    {pending && <p role="status">{t("Đang kiểm tra…", "Checking…")}</p>}
    {error && <p role="alert">{error}</p>}
    {catalog && <fieldset disabled={!!locked}>
      <legend>{t("Liên kết lớp QGIS", "QGIS layer binding")}</legend>
      <label>{t("Lớp", "Layer")}<select value={layer?.layer_id ?? ""} onChange={e => { setLayerId(e.target.value); setBindingId(""); setTokens(null); }}>
        <option value="">{t("Chọn lớp", "Select layer")}</option>
        {catalog.layers.map(row => <option key={row.layer_id} value={row.layer_id}>{row.layer_name} · EPSG:{row.stored_crs_code}</option>)}
      </select></label>
      {layer && <><p>{t("Nguồn", "Source")} <code>{layer.source_id ?? "—"}</code> · {layer.geometry_family}</p>
        <label>Binding<select value={bindingId} onChange={e => { setBindingId(e.target.value); setTokens(null); }}>
          <option value="">{t("Chọn binding", "Select binding")}</option>
          {bindings.map(row => <option key={row.id} value={row.id}>{row.external_dataset_ref} · {row.state} · {row.id}</option>)}
        </select></label>
        {!handoff && bindings.every(b => b.state === "revoked") && <details><summary>{t("Tạo binding nháp", "Create draft binding")}</summary>
          <p>{t("Trường được đồng bộ", "Synced fields")}: {layer.allowed_field_ids.join(", ")}</p>
          <Button size="mini" onClick={() => mutate((api, csrf) => createQgisBindingDraft(api, org, pid, {
            adapter_key:"qgis", layer_id:layer.layer_id, external_dataset_ref:"qgis_" + layer.layer_id, direction:"bidirectional_manual",
            external_primary_key:"ovg_feature_id", source_crs_code:layer.stored_crs_code, target_crs_code:layer.stored_crs_code,
            allowed_field_ids:layer.allowed_field_ids
          }, csrf))}>{t("Tạo nháp hai chiều thủ công", "Create manual bidirectional draft")}</Button></details>}
        {handoff && !bindings.length && <p>{t("Kích hoạt binding của lớp trong bảng QGIS rồi tải lại.", "Activate a binding in the project's QGIS panel, then reload.")}</p>}
      </>}
      {binding && <><p>{binding.direction} · rev {binding.revision} · EPSG:{binding.source_crs_code} → EPSG:{binding.target_crs_code}</p>
        <p>{t("Trường", "Fields")}: {binding.allowed_field_ids.join(", ")}</p>
        {handoff ? <>
          <p>{t("Máy QGIS nhận khóa với vai trò biên tập viên trên toàn dự án.", "QGIS receives an editor credential for the entire project.")}</p>
          <label>{t("Thời hạn khóa (ngày)", "Credential lifetime (days)")}<select value={days} onChange={e => setDays(Number(e.target.value))}>
            {[1,7,30].map(n => <option key={n}>{n}</option>)}</select></label>
          <Button type="primary" disabled={!valid} onClick={approve}>{t("Cấp quyền và chuyển đến QGIS", "Authorize and return to QGIS")}</Button>
        </> : <>
          {valid && (binding.state === "draft" || binding.state === "paused") && <Button size="mini" onClick={() => mutate((api, csrf) =>
            activateQgisBinding(api, org, pid, binding.id, binding.revision, csrf))}>{t("Kích hoạt", "Activate")}</Button>}
          {binding.state === "active" && <Button size="mini" onClick={async () => { if (await uiConfirm(t("Tạm dừng binding này?", "Pause this binding?"), {title: t("Xác nhận", "Confirm"), okLabel: t("Đồng ý", "Confirm"), cancelLabel: t("Hủy", "Cancel")}))
            mutate((api, csrf) => changeQgisBindingDraftLifecycle(api, org, pid, binding.id, "pause", binding.revision, csrf)); }}>{t("Tạm dừng", "Pause")}</Button>}
          <Button size="mini" onClick={() => {setTokens(null); void run(async (api, signal) => {
            const rows = await listBindingPairingTokens(api, org, pid, binding.id); signal.throwIfAborted();
            setTokens(rows.items.filter(row => row.binding_id === binding.id));
          });}}>{t("Kiểm tra khóa thiết bị", "Inspect device tokens")}</Button>
          {tokens && (tokens.length ? <ul>{tokens.map(row => <li key={row.id}>{row.label} · {row.token_prefix}… · {row.expires_at}
            {!row.revoked_at && Date.parse(row.expires_at) > Date.now() && <Button size="mini" onClick={async () => {
              if (await uiConfirm(t("Thu hồi khóa thiết bị này?", "Revoke this device token?"), {danger: true, title: t("Xác nhận", "Confirm"), okLabel: t("Đồng ý", "Confirm"), cancelLabel: t("Hủy", "Cancel")}))
                mutate((api, csrf) => revokeBindingPairingToken(api, org, pid, binding.id, row.id, csrf));
            }}>{t("Thu hồi", "Revoke")}</Button>}{row.revoked_at && t("Đã thu hồi", "Revoked")}</li>)}</ul> : <p>{t("Chưa có khóa.", "No tokens.")}</p>)}
          <QgisConflicts key={binding.id} {...{client, accountId, project, lang, binding}}/>
        </>}
      </>}
    </fieldset>}
    {expired && <p role="status">{t("Yêu cầu đã hết hạn. Mở lại từ plugin QGIS.", "Request expired. Restart from the QGIS plugin.")}</p>}
    {spent && <p role="status">{t("Yêu cầu đã sử dụng. Nếu bàn giao bị gián đoạn, kiểm tra khóa trong bảng QGIS trước khi mở yêu cầu mới.", "Request consumed. If interrupted, inspect device tokens before starting again.")}</p>}
  </section>;
}

export function Qgis(ctx: WorkbenchFeatureContext) {
  return <div key={scopeKey(ctx)}><QgisExchange {...ctx}/><QgisBindings {...ctx} initialLayer={ctx.activeLayerId}/></div>;
}
