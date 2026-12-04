import {useCallback, useState} from "react";
import {Button} from "@openvietgis/ui-react/arco";
import {compareBranch, createBranch, getBranch, getEditingCapabilities, getFeatureVersions, listBranches,
  mergeBranch, requestBranchReview} from "../../../../../../packages/client-sdk/src/collaboration-lifecycle";
import {ApiError, projectApiPath} from "../../../../../../packages/client-sdk/src/http";
import {getSpatialLayer} from "../../../../../../packages/client-sdk/src/spatial";
import {extendedNativeCrs} from "../../../../../web-next/src/workbenches/features/platform/processing-request";
import type {WorkbenchFeatureContext} from "../../../feature-panels";
import {loadCsrfToken, type SpatialLayer} from "../../../project-data";
import {canMerge, uuid} from "./policy";
import {type Authority, panelKey, translate, useTeamData} from "./use-team-data";
import {ChangesetReview} from "./ChangesetReview";
import {BranchDraft} from "./BranchDraft";
import "./team.css";

const canEdit = (a: Authority) => a.project.includes("project.edit");
export type LayerProps = {ctx: WorkbenchFeatureContext; layer: SpatialLayer};

function FeatureRevision({ctx, layer, feature}: LayerProps & {feature: string}) {
  const {client, project, lang} = ctx;
  const org = project.organization_id;
  const t = translate(lang);
  const read = useCallback(async (_a: Authority, signal: AbortSignal) => {
    const access = await client.request<{restricted:boolean}>(projectApiPath(org, project.id) + "/access/mine", {signal});
    if (access.restricted !== false) return null;
    const caps = await getEditingCapabilities(client, org, project.id);
    if (caps.limits.max_feature_versions_per_request < 1) return null;
    const token = await loadCsrfToken(client);
    signal.throwIfAborted();
    const result = await getFeatureVersions(client, org, project.id, layer.source_id, token, [feature]);
    if (result.source_id !== layer.source_id || result.items.length !== 1 || result.items[0]?.feature_id !== feature) throw Error("FEATURE_SCOPE");
    return {...result.items[0], content:result.content_revision};
  }, [client, org, project.id, layer.source_id, feature]);
  const {data, error, refresh, busy} = useTeamData(ctx, read);
  return <details open><summary>{t("Phiên bản đối tượng", "Feature version")} · {feature}</summary>
    {data?.value ? <p>{data.value.feature_revision ?? t("Bản gốc", "Baseline")} · {data.value.tombstone ?
      t("Đã xóa", "Deleted") : data.value.exists ? t("Đang tồn tại", "Present") : t("Chưa tồn tại", "Absent")} · {t("Thế hệ", "Generation")} {data.value.created_generation} · {data.value.content}</p>
      : data && <p>{t("Quyền hoặc giới hạn đọc phiên bản chưa cho phép.", "The access scope or version limit prevents this read.")}</p>}
    {error && <p role="alert">{error}</p>}<Button size="mini" disabled={busy} onClick={() => void refresh()}>{t("Đọc lại", "Reload")}</Button>
  </details>;
}

function BranchDetail({ctx, layer, id}: LayerProps & {id: string}) {
  const {client, project, accountId, lang} = ctx;
  const org = project.organization_id;
  const t = translate(lang);
  const [reviewer, setReviewer] = useState("");
  const [draftFeature, setDraftFeature] = useState("");
  const [confirm, setConfirm] = useState("");
  const read = useCallback(async (auth: Authority, signal: AbortSignal) => {
    const [branch, current] = await Promise.all([getBranch(client, org, project.id, id),
      getSpatialLayer(client, org, project.id, layer.id, signal)]);
    if (branch.id !== id || branch.source_id !== layer.source_id || current.source_id !== branch.source_id ||
      current.id !== layer.id || current.organization_id !== org || current.project_id !== project.id) throw Error("BRANCH_SCOPE");
    const writable = canEdit(auth) && current.lifecycle === "active" && current.source.lifecycle === "active" &&
      current.capabilities.some(c => c.name === "edit" && c.available && c.actor_authorized && c.technical_supported);
    let comparison: Awaited<ReturnType<typeof compareBranch>> | null = null;
    let comparisonError = "";
    if (writable && branch.operations.length && branch.status === "open") {
      try {comparison = await compareBranch(client, org, project.id, id);}
      catch (error) {
        if (!(error instanceof ApiError) || ![409, 422].includes(error.status)) throw error;
        comparisonError = (await error.readPayload()).code ?? "HTTP " + error.status;
      }
    }
    if (comparison && (comparison.id !== id || comparison.operations !== branch.operations.length)) throw Error("STALE_BRANCH");
    return {branch, current, writable, comparison, comparisonError};
  }, [client, org, project.id, layer.id, layer.source_id, id]);
  const state = useTeamData(ctx, read);
  const value = state.data?.value;
  const b = value?.branch;
  const report = value?.comparison?.report;
  const native = extendedNativeCrs(value?.current.source.stored_crs?.code);
  const reviewedKey = b ? JSON.stringify([b.id, b.draft_revision, b.base_content_revision]) : "";
  const ready = Boolean(b && value && value.writable && !native && b.stored_crs != null && b.stored_crs === value.current.source.stored_crs?.code &&
    b.base_schema_revision === value.current.source.schema_revision && report?.has_conflicts === false &&
    report.current_content_revision === value.current.source.content_revision &&
    canMerge(b, accountId, value.current.source.content_revision, state.data?.auth.project.includes("project.manage")));
  return <section><header><strong>{t("Chi tiết nhánh", "Branch detail")}</strong>
    <Button size="mini" disabled={state.busy} onClick={() => {setConfirm(""); void state.refresh();}}>{t("Đối chiếu lại", "Compare again")}</Button></header>
    {state.error && <p role="alert">{state.error}</p>}{state.receipt && <p role="status">{state.receipt}</p>}
    {b && value && <>
      <dl><dt>{t("Phiên bản nháp", "Draft revision")}</dt><dd>{b.draft_revision} · {b.status}</dd>
        <dt>{t("Phiên bản nguồn gốc", "Base content revision")}</dt><dd>{b.base_content_revision}</dd>
        <dt>{t("Hệ tọa độ", "CRS")}</dt><dd>EPSG:{b.stored_crs ?? "?"}</dd>
        <dt>{t("Duyệt nhánh", "Branch review")}</dt><dd>{b.review_status} · {b.reviewer_user_id ?? "—"}</dd>
        {b.merged_changeset_id && <><dt>{t("Biên nhận hợp nhất", "Merge changeset")}</dt><dd>{b.merged_changeset_id}</dd></>}
      </dl>
      <details><summary>{t("Thao tác nháp", "Draft operations")} ({b.operations.length})</summary>
        <ol>{b.operations.map(op => <li key={op.feature_id}>{op.op_type} · {op.feature_id}</li>)}</ol>
      </details>
      {value.writable && b.status === "open" && b.owner_id === accountId && b.stored_crs === 4326 && <>
        <Button size="small" disabled={!ctx.selectedFeatureId || !!draftFeature || project.status !== "active"} onClick={() =>
          setDraftFeature(ctx.selectedFeatureId ?? "")}>{t("Sửa thuộc tính đối tượng đã chọn trên nhánh", "Draft a selected feature attribute change")}</Button>
        {draftFeature && <><BranchDraft key={draftFeature} ctx={ctx} layer={value.current} branch={b} feature={draftFeature}/>
          <Button size="mini" onClick={() => setDraftFeature("")}>{t("Đóng biểu mẫu nháp", "Close draft form")}</Button></>}
      </>}
      {report && <details open><summary>{t("Xung đột", "Conflicts")} · {String(report.conflict_count ?? "—")}</summary>
        <p>{t("Phiên bản đối chiếu", "Compared source")} · {String(report.current_content_revision ?? "—")}</p>
        {Array.isArray(report.conflicts) && report.conflicts.map((row: unknown, index) =>
          row && typeof row === "object" && "feature_id" in row && "reason" in row ?
          <p key={index}>{String(row.feature_id)} · {String(row.reason)}</p> : null)}
      </details>}
      {value.comparisonError && <p role="alert">{t("Chưa thể đối chiếu. Nhánh vẫn được giữ.", "Comparison unavailable. The branch is preserved.")} · {value.comparisonError}</p>}
      {b.status === "open" && value.writable && b.owner_id === accountId && b.operations.length > 0 && <form onSubmit={e => {
        e.preventDefault();
        if (!uuid.test(reviewer) || reviewer === accountId) return;
        void state.act(canEdit, async token => {
          const r = await requestBranchReview(client, org, project.id, id, token, {expected_draft_revision:b.draft_revision, reviewer_user_id:reviewer});
          if (r.id !== id || r.review_status !== "pending") throw Error("REVIEW_RECEIPT");
          return t("Đã yêu cầu duyệt", "Review requested") + " · r" + b.draft_revision;
        });
      }}>
        <label>{t("Mã người duyệt (UUID)", "Reviewer ID (UUID)")}<input value={reviewer} onChange={e => setReviewer(e.target.value.trim())}/></label>
        <Button size="small" htmlType="submit" disabled={state.busy || project.status !== "active" || !uuid.test(reviewer) || reviewer === accountId}>{t("Yêu cầu duyệt", "Request review")}</Button>
      </form>}
      {b.review_status === "pending" && b.reviewer_user_id === accountId && <p>{t("Quyết định duyệt nhánh cần API đối chiếu đúng phiên bản mà người duyệt đã xem.", "Branch approval requires an API precondition for the version inspected by the reviewer.")}</p>}
      {native && <p>{t("Hợp nhất cần xác nhận đơn vị và CRS của bản nháp trong trình biên tập native.", "Merging requires draft units and CRS confirmation in the native editor.")}</p>}
      {ready && <Button size="small" disabled={state.busy || project.status !== "active"} onClick={() => {
        if (confirm !== reviewedKey) {setConfirm(reviewedKey); return;}
        setConfirm("");
        void state.act(canEdit, async token => {
          const result = await mergeBranch(client, org, project.id, id, token, {expected_draft_revision:b.draft_revision});
          if (result.id !== id || result.status !== "merged" || !uuid.test(result.changeset_id)) throw Error("MERGE_RECEIPT");
          return t("Đã hợp nhất", "Merged") + " · " + result.changeset_id;
        });
      }}>{confirm === reviewedKey ? t("Xác nhận hợp nhất", "Confirm merge") + " r" + b.draft_revision : t("Hợp nhất", "Merge")}</Button>}
    </>}
  </section>;
}

function LayerVersions({ctx, layer}: LayerProps) {
  const {client, project, lang} = ctx;
  const org = project.organization_id;
  const t = translate(lang);
  const [archive, setArchive] = useState(false);
  const [selected, setSelected] = useState("");
  const [name, setName] = useState("");
  const [review, setReview] = useState(true);
  const [discussion, setDiscussion] = useState(false);
  const read = useCallback(async () => {
    const list = await listBranches(client, org, project.id, {sourceId:layer.source_id, includeArchived:archive});
    return list.items.filter(b => b.source_id === layer.source_id && (archive || !b.archived_at));
  }, [client, org, project.id, layer.source_id, archive]);
  const state = useTeamData(ctx, read);
  const matching = state.data?.value.find(b => b.id === selected && (!b.archived_at || archive));
  const writable = state.data && canEdit(state.data.auth) && layer.lifecycle === "active" && layer.source.lifecycle === "active" &&
    layer.capabilities.some(c => c.name === "edit" && c.available && c.technical_supported && c.actor_authorized);
  return <section className="ovg-team-panel"><header><strong>{layer.name}</strong>
    <Button size="mini" disabled={state.busy} onClick={() => void state.refresh()}>{t("Tải lại", "Refresh")}</Button></header>
    {state.error && <p role="alert">{state.error}</p>}{state.receipt && <p role="status">{state.receipt}</p>}
    {ctx.selectedFeatureId && <FeatureRevision key={ctx.selectedFeatureId} ctx={ctx} layer={layer} feature={ctx.selectedFeatureId}/>}
    <details open><summary>{t("Nhánh biên tập", "Editing branches")} ({state.data?.value.length ?? "…"})</summary>
      <label><span><input type="checkbox" checked={archive} onChange={e => {setSelected(""); setArchive(e.target.checked);}}/> {t("Gồm nhánh lưu trữ", "Include archived branches")}</span></label>
      <label>{t("Nhánh", "Branch")}<select value={selected} onChange={e => setSelected(e.target.value)}>
        <option value="">{t("Chọn nhánh", "Select branch")}</option>{state.data?.value.filter(b => archive || !b.archived_at).map(b =>
          <option key={b.id} value={b.id}>{b.name} · r{b.draft_revision} · {b.status}</option>)}</select></label>
      {matching && <BranchDetail key={matching.id} ctx={ctx} layer={layer} id={matching.id}/>}
    </details>
    {writable && <details><summary>{t("Tạo nhánh", "Create branch")}</summary>
      <form onSubmit={e => {
        e.preventDefault();
        if (!name.trim()) return;
        void state.act(canEdit, async token => {
          const b = await createBranch(client, org, project.id, token, {source_id:layer.source_id, name:name.trim(),
            base_content_revision:layer.source.content_revision, require_review:review});
          if (!uuid.test(b.id) || b.source_id !== layer.source_id || b.base_content_revision !== layer.source.content_revision || b.status !== "open") throw Error("BRANCH_RECEIPT");
          return t("Đã tạo nhánh", "Branch created") + " · " + b.id;
        });
      }}>
        <label>{t("Tên nhánh mới", "New branch name")}<input required maxLength={160} value={name} onChange={e => setName(e.target.value)}/></label>
        <label><span><input type="checkbox" checked={review} onChange={e => setReview(e.target.checked)}/> {t("Yêu cầu duyệt trước khi hợp nhất", "Require review before merge")}</span></label>
        <Button size="small" htmlType="submit" disabled={state.busy || project.status !== "active" || !name.trim() ||
          state.data?.value.some(b => b.name === name.trim())}>{t("Tạo nhánh", "Create branch")}</Button>
      </form></details>}
    <details onToggle={e => {if (e.currentTarget.open) setDiscussion(true);}}>
      <summary>{t("Lịch sử và duyệt changeset", "Changeset history and reviews")}</summary>
      {discussion && <ChangesetReview ctx={ctx} layer={layer}/>}
    </details>
  </section>;
}

export function Versions(ctx: WorkbenchFeatureContext) {
  const layer = ctx.layers.find(l => l.id === ctx.activeLayerId && l.organization_id === ctx.project.organization_id && l.project_id === ctx.project.id);
  return layer ? <LayerVersions key={panelKey(ctx) + ":" + layer.id + ":" + layer.source_id} ctx={ctx} layer={layer}/> :
    <p className="ovg-team-panel">{translate(ctx.lang)("Chọn một lớp trong dự án để xem phiên bản.", "Select a project layer to inspect versions.")}</p>;
}
