import {useCallback, useState} from "react";
import {Button} from "@openvietgis/ui-react/arco";
import {projectApiPath} from "../../../../../../packages/client-sdk/src/http";
import {getSpatialFeature} from "../../../../../../packages/client-sdk/src/spatial";
import type {WorkbenchFeatureContext} from "../../../feature-panels";
import {type Authority, translate, useTeamData} from "./use-team-data";
import {uuid} from "./policy";

// Rust get_access_admin and create_group/create_rule own these routes. The
// shared SDK currently exposes only the tenancy and region DTOs.
type Member = {user_id:string; display_name:string; role:string; status:string};
type Group = {id:string; name:string; user_ids:string[]};
type Rule = {id:string; layer_id:string; user_id:string | null; group_id:string | null; actions:string[];
  feature_ids:string[] | null; region:unknown; attribute_filter:unknown};
type Access = {groups:Group[]; members:Member[]; rules:Rule[]};
const canRead = (a: Authority) => a.organization.includes("authorization.manage_grants");
const canWrite = (a: Authority) => canRead(a) && a.project.includes("project.manage");

export function ProjectRules({ctx}: {ctx: WorkbenchFeatureContext}) {
  const {client, project, lang, selectedFeatureId: fid} = ctx;
  const t = translate(lang);
  const base = projectApiPath(project.organization_id, project.id) + "/access";
  const [name, setName] = useState("");
  const [subjects, setSubjects] = useState<string[]>([]);
  const [group, setGroup] = useState("");
  const [confirmed, setConfirmed] = useState("");
  const layer = ctx.layers.find(l => l.id === ctx.activeLayerId && l.project_id === project.id && l.organization_id === project.organization_id &&
    l.lifecycle === "active" && l.capabilities.some(c => c.name === "feature_read" && c.available && c.actor_authorized));
  const read = useCallback(async (auth: Authority, signal: AbortSignal) => {
    if (!canRead(auth)) throw Error("GIS_ACCESS_DENIED");
    return client.request<Access>(base, {signal});
  }, [client, base]);
  const state = useTeamData(ctx, read);
  const data = state.data?.value;
  const writable = !state.busy && project.status === "active" && state.data && canWrite(state.data.auth);
  const eligible = data?.members.filter(m => m.status === "active" && !["owner","admin"].includes(m.role)) ?? [];
  const groupIntent = JSON.stringify(["group", name.trim(), subjects]);
  const ruleIntent = JSON.stringify(["read", group, layer?.id, layer?.source.content_revision, fid]);
  return <section><header><strong>{t("Chính sách GIS", "GIS access policy")}</strong>
    <Button size="mini" disabled={state.busy} onClick={() => {setConfirmed(""); void state.refresh();}}>{t("Tải lại", "Refresh")}</Button></header>
    {state.error && <p role="alert">{state.error}</p>}{state.receipt && <p role="status">{state.receipt}</p>}
    {data && <>
      <details open><summary>{t("Nhóm dự án", "Project groups")} ({data.groups.length})</summary>
        <ul>{data.groups.map(g => <li key={g.id}>{g.name} · {g.user_ids.map(id => data.members.find(m => m.user_id === id)?.display_name ?? id).join(", ") || "—"}</li>)}</ul>
      </details>
      {writable && <details><summary>{t("Tạo nhóm", "Create group")}</summary>
        <form onSubmit={e => {
          e.preventDefault();
          if (!name.trim() || subjects.length > 500 || subjects.some(id => !eligible.some(m => m.user_id === id))) return;
          if (confirmed !== groupIntent) {setConfirmed(groupIntent); return;}
          setConfirmed("");
          void state.act(canWrite, async () => {
            const r = await client.request<{id:string}>(base + "/groups", {method:"POST", body:JSON.stringify({name:name.trim(), user_ids:subjects})});
            if (!uuid.test(r.id)) throw Error("GROUP_RECEIPT");
            return t("Đã tạo nhóm", "Group created") + " · " + r.id;
          });
        }}>
          <label>{t("Tên nhóm", "Group name")}<input required maxLength={160} value={name} onChange={e => setName(e.target.value)}/></label>
          <label>{t("Thành viên", "Members")}<select multiple value={subjects} onChange={e => setSubjects(Array.from(e.target.selectedOptions, o => o.value))}>
            {eligible.map(m => <option key={m.user_id} value={m.user_id}>{m.display_name}</option>)}</select></label>
          <p>{t("Người được thêm sẽ chuyển sang phạm vi GIS giới hạn và cần quy tắc để xem dữ liệu.", "Adding a member restricts their GIS access. They need rules to read project data.")}</p>
          <Button size="small" htmlType="submit" disabled={!name.trim() || subjects.length > 500 || data.groups.some(g => g.name === name.trim())}>
            {confirmed === groupIntent ? t("Xác nhận tạo nhóm", "Confirm creation") : t("Tạo nhóm", "Create group")}</Button>
        </form>
      </details>}
      <details open><summary>{t("Quy tắc của lớp đang chọn", "Active layer rules")}</summary>
        <ul>{data.rules.filter(r => r.layer_id === layer?.id).map(r => <li key={r.id}>
          {r.group_id ? data.groups.find(g => g.id === r.group_id)?.name ?? r.group_id :
            data.members.find(m => m.user_id === r.user_id)?.display_name ?? r.user_id} · {r.actions.join(", ")} · {r.feature_ids ?
              r.feature_ids.join(", ") : r.region ? t("Theo vùng", "Region") : r.attribute_filter ? t("Theo thuộc tính", "Attribute filter") : t("Toàn lớp", "Entire layer")}
          {writable && <Button size="mini" onClick={() => {
            if (confirmed !== r.id) {setConfirmed(r.id); return;}
            setConfirmed("");
            void state.act(canWrite, async () => {
              await client.requestWithoutBody(base + "/rules/" + encodeURIComponent(r.id), {method:"DELETE"});
              return t("Đã thu hồi quy tắc", "Rule revoked") + " · " + r.id;
            });
          }}>{confirmed === r.id ? t("Xác nhận thu hồi", "Confirm revoke") : t("Thu hồi", "Revoke")}</Button>}
        </li>)}</ul>
        {writable && layer && fid && <form onSubmit={e => {
          e.preventDefault();
          if (!data.groups.some(g => g.id === group)) return;
          if (confirmed !== ruleIntent) {setConfirmed(ruleIntent); return;}
          setConfirmed("");
          void state.act(canWrite, async (_token, signal) => {
            const item = await getSpatialFeature(client, project.organization_id, project.id, layer.id, fid, {
              content_revision:layer.source.content_revision, schema_revision:layer.source.schema_revision, include_geometry:false}, signal);
            const snapshot = item.context;
            if (item.feature.feature_id !== fid || snapshot.organization_id !== project.organization_id || snapshot.project_id !== project.id ||
              snapshot.layer_id !== layer.id || snapshot.source_id !== layer.source_id || snapshot.content_revision !== layer.source.content_revision ||
              snapshot.schema_revision !== layer.source.schema_revision) throw Error("FEATURE_SCOPE");
            signal.throwIfAborted();
            const r = await client.request<{id:string}>(base + "/rules", {method:"POST", signal,
              body:JSON.stringify({group_id:group, layer_id:layer.id, actions:["read"], feature_ids:[fid]})});
            if (!uuid.test(r.id)) throw Error("RULE_RECEIPT");
            return t("Đã cấp quyền đọc đối tượng", "Feature read rule created") + " · " + r.id;
          });
        }}>
          <label>{t("Cấp quyền đọc cho nhóm", "Grant feature read to group")}<select required value={group} onChange={e => setGroup(e.target.value)}>
            <option value="">—</option>{data.groups.map(g => <option key={g.id} value={g.id}>{g.name}</option>)}</select></label>
          <p>{layer.name} · FID {fid}</p>
          <Button size="small" htmlType="submit" disabled={!group || data.rules.some(r => r.group_id === group && r.layer_id === layer.id &&
            r.feature_ids?.includes(fid) && r.actions.includes("read"))}>
            {confirmed === ruleIntent ? t("Xác nhận cấp quyền đọc", "Confirm read grant") : t("Cấp quyền đọc đối tượng", "Grant feature read")}</Button>
        </form>}
      </details>
    </>}
  </section>;
}
