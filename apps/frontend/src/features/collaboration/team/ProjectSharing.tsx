import {useCallback, useEffect, useState} from "react";
import {Button} from "@openvietgis/ui-react/arco";
import {createResourceGrant, listResourceGrants, listOrganizationMembers, revokeResourceGrant,
  type OrganizationMembership, type ResourceGrant} from "../../../../../../packages/client-sdk/src/organizations";
import {emailInvitation, revokeInvitation} from "../../../../../../packages/client-sdk/src/invitations";
import {listMyRegions, listRegions} from "../../../../../../packages/client-sdk/src/collaboration-lifecycle";
import type {WorkbenchFeatureContext} from "../../../feature-panels";
import {currentProjectGrants, assignmentState} from "./policy";
import {type Authority, panelKey, translate, useTeamData} from "./use-team-data";
import {RegionInspector} from "./RegionInspector";
import {RegionFromFeature} from "./RegionFromFeature";
import {ProjectRules} from "./ProjectRules";
import {projectApiPath} from "../../../../../../packages/client-sdk/src/http";
import "./team.css";

type Invitation = {id: string; project_id: string | null; email: string; resource_role: string | null; status: string; expires_at: string};
const canGrant = (a: Authority) => a.organization.includes("authorization.manage_grants");
const canInvite = (a: Authority) => a.organization.includes("invitation.manage");
const canListMembers = (a: Authority) => a.organization.includes("organization.manage_members");
const roleNames = {viewer: ["Xem", "Viewer"], contributor: ["Đóng góp", "Contributor"],
  editor: ["Biên tập", "Editor"], manager: ["Quản lý", "Manager"]} as const;

function memberName(member: OrganizationMembership) {
  return "display_name" in member && typeof member.display_name === "string" && member.display_name ? member.display_name : member.user_id;
}

function Sharing(ctx: WorkbenchFeatureContext) {
  const {client, project, lang} = ctx;
  const org = project.organization_id;
  const t = translate(lang);
  const [role, setRole] = useState<ResourceGrant["role"]>("viewer");
  const [grantScope, setGrantScope] = useState<"project" | "organization">("project");
  const [memberId, setMemberId] = useState("");
  const [email, setEmail] = useState("");
  const [inviteRole, setInviteRole] = useState<ResourceGrant["role"]>("viewer");
  const [inspect, setInspect] = useState("");
  const [confirm, setConfirm] = useState("");
  const [newRegion, setNewRegion] = useState(false);
  const [rules, setRules] = useState(false);
  const read = useCallback(async (auth: Authority, signal: AbortSignal) => {
    const [members, grants, invitations, mine, regions, access] = await Promise.all([
      canListMembers(auth) ? listOrganizationMembers(client, org) : [],
      canGrant(auth) ? listResourceGrants(client, org) : [],
      canInvite(auth) ? client.request<Invitation[]>("/organizations/" + encodeURIComponent(org) + "/invitations", {signal}) : [],
      listMyRegions(client, org, project.id),
      canGrant(auth) ? listRegions(client, org, project.id) : {items: []},
      client.request<{restricted:boolean; rules:{name:string; actions:string[]; feature_ids:string[] | null;
        attribute_filter:unknown; region:unknown}[]}>(projectApiPath(org, project.id) + "/access/mine", {signal})
    ]);
    const live = grants.filter(g => g.organization_id === org && !g.revoked_at);
    return {members: members.filter(m => m.organization_id === org), grants: currentProjectGrants(live, org, project.id),
      organizationGrants:live.filter(g => g.scope_kind === "organization"),
      workspaceGrants:live.filter(g => g.scope_kind === "workspace" && project.workspace_id && g.workspace_id === project.workspace_id),
      invitations: invitations.filter(i => i.project_id === project.id), mine: mine.items, regions: regions.items, access};
  }, [client, org, project.id, project.workspace_id]);
  const {data, act, error, receipt, busy, refresh} = useTeamData(ctx, read);
  const values = data?.value;
  useEffect(() => {
    if (!values) return;
    const now = Date.now();
    const next = Math.min(...[...values.mine.flatMap(r => [r.valid_from, r.valid_until]),
      ...values.invitations.filter(i => i.status === "pending").map(i => i.expires_at)]
      .flatMap(date => date ? [Date.parse(date)] : []).filter(at => at > now));
    if (!Number.isFinite(next)) return;
    const timer = window.setTimeout(() => void refresh(), Math.min(next - now + 50, 2147483647));
    return () => window.clearTimeout(timer);
  }, [refresh, values]);
  const member = values?.members.find(m => m.id === memberId && m.status === "active");
  const selectedGrants = grantScope === "organization" ? values?.organizationGrants : values?.grants;
  const current = selectedGrants?.some(g => g.subject_kind === "membership" && g.subject_id === memberId);
  const region = values?.regions.find(r => r.id === inspect);
  const writable = !busy && project.status === "active";
  const labelIndex = lang === "vi" ? 0 : 1;
  const options = Object.entries(roleNames).map(([value, labels]) => <option key={value} value={value}>{labels[labelIndex]}</option>);
  const polygon = ctx.layers.find(l => l.id === ctx.activeLayerId && l.organization_id === org && l.project_id === project.id &&
    l.source.schema.geometry_family === "Polygon" && l.capabilities.some(c => c.name === "feature_read" && c.available && c.actor_authorized));
  return <section className="ovg-team-panel" aria-busy={busy}>
    <header><strong>{project.name}</strong><Button size="mini" disabled={busy} onClick={() => void refresh()}>{t("Tải lại", "Refresh")}</Button></header>
    {error && <p role="alert">{error}</p>}
    {receipt && <p role="status">{receipt}</p>}
    {busy && <p role="status">{t("Đang trao đổi với máy chủ…", "Contacting server…")}</p>}
    {data && values && <>
      <details open><summary>{t("Quyền của tôi", "My access")}</summary>
        <dl><dt>{t("Dự án", "Project")}</dt><dd>{data.auth.project.join(", ")}</dd>
        <dt>{t("Tổ chức", "Organization")}</dt><dd>{data.auth.organization.join(", ")}</dd></dl>
        <p>{values.access.restricted ? t("Quyền GIS theo quy tắc", "Rule-scoped GIS access") : t("Phạm vi GIS toàn dự án", "Project-wide GIS scope")}</p>
        <ul>{values.access.rules.map((r, i) => <li key={i}>{r.name} · {r.actions.join(", ")} · {r.feature_ids ? r.feature_ids.length + " FID" :
          r.region ? t("Theo vùng", "Region") : r.attribute_filter ? t("Theo thuộc tính", "Attribute filter") : t("Toàn lớp", "Entire layer")}</li>)}</ul>
      </details>
      <details open><summary>{t("Vùng được phân công", "My region assignments")} ({values.mine.length})</summary>
        {values.mine.length === 0 && <p>{t("Bạn chưa được phân công vùng.", "You have no assigned regions.")}</p>}
        <ul>{values.mine.map(r => <li key={r.assignment_id}>{r.code} · {r.name} · {r.expired ? "expired" : assignmentState(r)}
          {r.valid_until && <> · <time dateTime={r.valid_until}>{r.valid_until}</time></>}</li>)}</ul>
      </details>
      {canListMembers(data.auth) && <details><summary>{t("Thành viên tổ chức", "Organization members")} ({values.members.length})</summary>
        <ul>{values.members.map(m => <li key={m.id}>{memberName(m)} · {m.role} · {m.status}</li>)}</ul>
      </details>}
      {canGrant(data.auth) && <details open><summary>{t("Cấp và thu hồi quyền", "Manage access grants")}</summary>
        <label>{t("Phạm vi cấp quyền", "Grant scope")}<select value={grantScope} onChange={e => {
          setGrantScope(e.target.value as typeof grantScope); setConfirm(""); setMemberId(""); setRole("viewer");
        }}><option value="project">{t("Dự án hiện tại", "This project")} · {project.name}</option>
        <option value="organization">{t("Toàn tổ chức", "Entire organization")} · {org}</option></select></label>
        <ul>{selectedGrants?.map(g => {
          const found = values.members.find(m => g.subject_kind === "membership" && m.id === g.subject_id);
          return <li key={g.id}>{found ? memberName(found) : g.subject_id} · {roleNames[g.role][labelIndex]}
            <Button size="mini" disabled={!writable} onClick={() => {
              if (confirm !== g.id) {setConfirm(g.id); return;}
              void act(canGrant, async () => {
                await revokeResourceGrant(client, org, g.id);
                return t("Đã thu hồi quyền", "Grant revoked") + " · " + g.id;
              });
              setConfirm("");
            }}>{confirm === g.id ? (grantScope === "organization" ? t("Xác nhận thu hồi toàn tổ chức", "Confirm organization-wide revoke") :
              t("Xác nhận thu hồi", "Confirm project revoke")) : t("Thu hồi", "Revoke")}</Button></li>;
        })}</ul>
        {canListMembers(data.auth) && <form onSubmit={e => {
          e.preventDefault();
          if (!member || current) return;
          const intent = JSON.stringify([grantScope, member.id, role]);
          if (grantScope === "organization" && confirm !== intent) {setConfirm(intent); return;}
          setConfirm("");
          void act(a => canGrant(a) && canListMembers(a), async () => {
            await createResourceGrant(client, org, {subject_kind:"membership", subject_id:member.id,
              scope_kind:grantScope, project_id:grantScope === "project" ? project.id : null, role});
            return t("Đã cấp quyền", "Grant created") + " · " + grantScope + " · " + memberName(member);
          });
        }}>
          <label>{t("Thành viên", "Member")}<select required value={memberId} onChange={e => setMemberId(e.target.value)}>
            <option value="">{t("Chọn thành viên", "Select member")}</option>{values.members.filter(m => m.status === "active").map(m =>
              <option key={m.id} value={m.id}>{memberName(m)}</option>)}</select></label>
          <label>{t("Vai trò", "Role")}<select value={role} onChange={e => setRole(e.target.value as typeof role)}>{options}</select></label>
          <Button size="small" htmlType="submit" disabled={!writable || !member || current}>{grantScope === "organization" && member &&
            confirm === JSON.stringify([grantScope, member.id, role]) ? t("Xác nhận cấp quyền toàn tổ chức", "Confirm organization-wide grant") : t("Cấp quyền", "Grant access")}</Button>
        </form>}
        {!!values.workspaceGrants.length && <details><summary>{t("Quyền kế thừa từ workspace", "Inherited workspace grants")}</summary>
          <ul>{values.workspaceGrants.map(g => <li key={g.id}>{g.subject_id} · {roleNames[g.role][labelIndex]}</li>)}</ul></details>}
      </details>}
      {canGrant(data.auth) && <details onToggle={e => {if (e.currentTarget.open) setRules(true);}}>
        <summary>{t("Nhóm và quy tắc GIS", "GIS groups and rules")}</summary>
        {rules && <ProjectRules ctx={ctx}/>}</details>}
      {canInvite(data.auth) && <details><summary>{t("Mời vào dự án", "Project invitations")} ({values.invitations.length})</summary>
        <form onSubmit={e => {
          e.preventDefault();
          const recipient = email.trim();
          if (!recipient) return;
          void act(canInvite, async () => {
            const result = await emailInvitation(client, org, {email:recipient, organization_role:"guest",
              resource_grant:{scope_kind:"project", project_id:project.id, role:inviteRole}});
            if (result.organization_id !== org || !result.id || result.status !== "pending") throw Error("INVITATION_RECEIPT");
            return t("Trạng thái chuyển thư", "Email delivery") + " · " + result.delivery + " · " + result.id;
          });
        }}>
          <label>Email<input type="email" required value={email} maxLength={254} onChange={e => setEmail(e.target.value)}/></label>
          <label>{t("Khách của tổ chức · Quyền dự án", "Organization guest · Project role")}
            <select value={inviteRole} onChange={e => setInviteRole(e.target.value as typeof inviteRole)}>{options}</select></label>
          <Button size="small" htmlType="submit" disabled={!writable || !email.trim() || values.invitations.some(i =>
            i.email.toLowerCase() === email.trim().toLowerCase() && i.status === "pending" && Date.parse(i.expires_at) > Date.now())}>{t("Gửi lời mời", "Send invitation")}</Button>
        </form>
        <ul>{values.invitations.map(i => <li key={i.id}>{i.email} · {i.resource_role} · {i.status} · <time dateTime={i.expires_at}>{i.expires_at}</time>
          {i.status === "pending" && Date.parse(i.expires_at) > Date.now() && <Button size="mini" disabled={!writable}
            onClick={() => {
              if (confirm !== i.id) {setConfirm(i.id); return;}
              void act(canInvite, async () => {
                await revokeInvitation(client, org, i.id);
                return t("Đã thu hồi lời mời", "Invitation revoked") + " · " + i.id;
              });
              setConfirm("");
            }}>{confirm === i.id ? t("Xác nhận thu hồi", "Confirm revoke") : t("Thu hồi", "Revoke")}</Button>}</li>)}</ul>
      </details>}
      {canGrant(data.auth) && <details><summary>{t("Quản lý vùng", "Region management")} ({values.regions.length})</summary>
        <label>{t("Vùng", "Region")}<select value={inspect} onChange={e => setInspect(e.target.value)}>
          <option value="">{t("Chọn vùng", "Select region")}</option>{values.regions.map(r =>
            <option key={r.id} value={r.id}>{r.code} · {r.name}</option>)}</select></label>
        {region && <RegionInspector key={region.id} ctx={ctx} region={region} members={values.members} refreshParent={refresh}/>}
        {data.auth.project.includes("project.manage") && <><Button size="small" aria-expanded={newRegion} onClick={() => setNewRegion(v => !v)}>
          {t("Tạo vùng từ đối tượng đang chọn", "Create region from selected feature")}</Button>
          {newRegion && (polygon && ctx.selectedFeatureId ? <RegionFromFeature
            key={JSON.stringify([polygon.id, ctx.selectedFeatureId, polygon.source.content_revision, polygon.source.schema_revision])}
            ctx={ctx} layer={polygon} feature={ctx.selectedFeatureId}/> : <p>{t("Chọn một đối tượng đa giác trên lớp đang hoạt động.", "Select a polygon on the active layer.")}</p>)}</>}
      </details>}
    </>}
  </section>;
}

export function ProjectSharing(ctx: WorkbenchFeatureContext) {
  return <Sharing key={panelKey(ctx)} {...ctx}/>;
}
