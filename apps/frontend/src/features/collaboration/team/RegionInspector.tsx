import {useCallback, useState} from "react";
import {Button} from "@openvietgis/ui-react/arco";
import {assignRegion, listRegionHistory, type Region} from "../../../../../../packages/client-sdk/src/collaboration-lifecycle";
import type {OrganizationMembership} from "../../../../../../packages/client-sdk/src/organizations";
import type {WorkbenchFeatureContext} from "../../../feature-panels";
import {type Authority, translate, useTeamData} from "./use-team-data";

const canManage = (a: Authority) => a.organization.includes("authorization.manage_grants") && a.project.includes("project.manage");

export function RegionInspector({ctx, region, members, refreshParent}: {
  ctx: WorkbenchFeatureContext; region: Region; members: OrganizationMembership[]; refreshParent: () => Promise<void>;
}) {
  const {client, project} = ctx;
  const org = project.organization_id;
  const t = translate(ctx.lang);
  const [assignee, setAssignee] = useState("");
  const [until, setUntil] = useState("");
  const read = useCallback(async () => (await listRegionHistory(client, org, project.id, region.id)).items,
    [client, org, project.id, region.id]);
  const state = useTeamData(ctx, read);
  const write = state.data && canManage(state.data.auth) && !state.busy && project.status === "active";
  const activeMember = members.find(m => m.user_id === assignee && m.status === "active");
  const validUntil = until ? Date.parse(until) : Infinity;
  return <div><p>{region.status} · EPSG:{region.crs_code} · r{region.boundary_revision}</p>
    <details><summary>{t("Lịch sử ranh giới", "Boundary history")}</summary>
      <ol>{state.data?.value.map((r, index) => <li key={index}>r{r.boundary_revision} · {r.name} · {r.status} · {r.replaced_at}</li>)}</ol>
    </details>
    <details><summary>{t("Phân công", "Assignments")} ({region.assignments.length})</summary>
      <ul>{region.assignments.map(a => <li key={a.id}>{a.user_id ?? a.group_id} · {a.valid_from ?? "…"} – {a.valid_until ?? "…"}</li>)}</ul>
    </details>
    <p>{t("Quy tắc cấp quyền", "Access rules")} · {region.grant_rule_ids.join(", ") || "—"}</p>
    {state.data && canManage(state.data.auth) && <>
      {members.length > 0 && <form onSubmit={e => {
        e.preventDefault();
        if (!activeMember || !(validUntil > Date.now())) return;
        void state.act(canManage, async token => {
          const result = await assignRegion(client, org, project.id, region.id, token, {user_id:activeMember.user_id,
            ...(until ? {valid_until: new Date(validUntil).toISOString()} : {})});
          if (!result.id || result.grants_access !== false) throw Error("REGION_ASSIGNMENT");
          return t("Đã ghi nhận phân công", "Assignment recorded") + " · " + result.id;
        });
      }}>
        <label>{t("Người phụ trách vùng", "Assign responsibility")}<select value={assignee} onChange={e => setAssignee(e.target.value)}>
          <option value="">{t("Chọn người", "Select a member")}</option>{members.filter(m => m.status === "active").map(m =>
            <option key={m.id} value={m.user_id}>{("display_name" in m && typeof m.display_name === "string") ? m.display_name : m.user_id}</option>)}</select></label>
        <label>{t("Hết hạn (giờ địa phương)", "Expires (local time)")}<input type="datetime-local" value={until} onChange={e => setUntil(e.target.value)}/></label>
        <p>{t("Quyền đọc và sửa do quy tắc GIS riêng quản lý.", "Separate GIS access rules control reading and editing.")}</p>
        <Button size="small" htmlType="submit" disabled={!write || region.status !== "active" || !activeMember || !(validUntil > Date.now()) ||
          region.assignments.some(a => a.user_id === assignee) || Boolean(state.receipt)}>{t("Phân công", "Assign")}</Button>
      </form>}
    </>}
    {state.error && <p role="alert">{state.error}</p>}{state.receipt && <p role="status">{state.receipt}</p>}
    {(state.error || state.receipt) && <Button size="mini" onClick={() => void refreshParent()}>{t("Đọc lại vùng", "Reload region")}</Button>}
  </div>;
}
