import {useState, type FormEvent} from "react";
import {Button} from "@openvietgis/ui-react/arco";
import {listBindingConflicts, resolveBindingConflict, type IntegrationBindingDraft, type SyncConflictRecord} from "../../../../../../packages/client-sdk/src/integration-hub";
import {loadCsrfToken} from "../../../project-data";
import {notice, permissions, translate, useConnectorRequest, type ConnectorScope} from "./scope";

export function QgisConflicts({client, accountId, project, lang, binding}: ConnectorScope & {binding: IntegrationBindingDraft}) {
  const org = project.organization_id, pid = project.id;
  const t = translate(lang);
  const {run, pending, error} = useConnectorRequest(client, accountId, lang);
  const [records, setRecords] = useState<SyncConflictRecord[] | null>(null);
  const [selection, setSelection] = useState("");
  const [unconfirmed, setUnconfirmed] = useState(false);
  const row = records?.find(item => item.id === selection);
  function inspect() {
    setRecords(null); setSelection("");
    void run(async (api, signal) => {
      const rows = await listBindingConflicts(api, org, pid, binding.id);
      signal.throwIfAborted();
      setRecords(rows.items.filter(item => item.binding_id === binding.id && item.layer_id === binding.layer_id)); setUnconfirmed(false);
    });
  }
  function resolve(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!row || row.status !== "open" || unconfirmed || pending) return;
    const form = new FormData(event.currentTarget);
    const decision = form.get("decision");
    if (decision !== "keep_web" && decision !== "keep_qgis" && decision !== "dismiss") return;
    const note = String(form.get("note") ?? "").trim();
    void run(async (api, signal) => {
      if (!(await permissions(api, project)).manage) notice(t("Cần quyền quản trị dự án.", "Project management permission is required."));
      const csrf = await loadCsrfToken(api);
      signal.throwIfAborted(); setUnconfirmed(true);
      const result = await resolveBindingConflict(api, org, pid, binding.id, row.id, {decision, note:note || undefined}, csrf);
      signal.throwIfAborted();
      const status = {keep_web:"resolved_web", keep_qgis:"resolved_qgis", dismiss:"dismissed"}[decision];
      if (result.id !== row.id || result.binding_id !== binding.id || result.layer_id !== binding.layer_id ||
          result.feature_id !== row.feature_id || result.status !== status || !result.resolved_at) {
        notice(t("Chưa xác minh được kết quả. Tải lại sổ xung đột.", "Outcome unconfirmed. Reload the conflict ledger."));
      }
      setRecords(items => items?.map(item => item.id === result.id ? result : item) ?? null); setUnconfirmed(false);
    });
  }
  return <details><summary>{t("Sổ xung đột QGIS", "QGIS conflict ledger")} ({binding.open_conflicts_count ?? "—"})</summary>
    <Button size="mini" disabled={pending} onClick={inspect}>{t("Đọc sổ xung đột", "Load conflicts")}</Button>
    {pending && <p role="status">{t("Đang xử lý…", "Working…")}</p>}{error && <p role="alert">{error}</p>}
    {records && (records.length ? <label>{t("Đối tượng", "Feature")}<select value={selection} disabled={pending} onChange={e => setSelection(e.target.value)}>
      <option value=""/>{records.map(item => <option key={item.id} value={item.id}>{item.feature_id} · {item.field_name ?? item.conflict_kind} · {item.status}</option>)}
    </select></label> : <p>{t("Sổ xung đột trống.", "No recorded conflicts.")}</p>)}
    {row && <div key={row.id}><dl>{[[t("Gốc", "Base"),row.baseline_value],["Web",row.web_value],["QGIS",row.qgis_value]].map(([label, value]) =>
      <div key={String(label)}><dt>{String(label)}</dt><dd><pre>{JSON.stringify(value)}</pre></dd></div>)}</dl>
      {row.status === "open" ? <form onSubmit={resolve}><fieldset disabled={pending || unconfirmed}>
        <legend>{t("Ghi quyết định vào sổ", "Record resolution in the ledger")}</legend>
        <label>{t("Quyết định", "Resolution")}<select name="decision" required defaultValue=""><option value=""/>
          <option value="keep_web">{t("Giữ giá trị Web", "Keep Web value")}</option><option value="keep_qgis">{t("Giữ giá trị QGIS", "Keep QGIS value")}</option>
          <option value="dismiss">{t("Bỏ qua", "Dismiss")}</option></select></label>
        <label>{t("Ghi chú", "Note")}<input name="note" maxLength={500}/></label>
        <Button size="mini" htmlType="submit">{t("Ghi quyết định", "Record decision")}</Button>
      </fieldset></form> : <output>{row.status} · {row.resolved_at} · {row.resolution_note}</output>}
    </div>}
  </details>;
}
