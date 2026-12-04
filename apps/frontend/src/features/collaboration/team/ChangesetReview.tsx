import {useCallback, useRef, useState} from "react";
import {Button} from "@openvietgis/ui-react/arco";
import {addReviewComment, createChangeReview, decideChangeReview, getChangeset, listChangeReviews,
  listChangesets, listReviewComments, type ChangeReview} from "../../../../../../packages/client-sdk/src/platform";
import {projectApiPath} from "../../../../../../packages/client-sdk/src/http";
import type {LayerProps} from "./Versions";
import {type Authority, translate, useTeamData} from "./use-team-data";
import {uuid} from "./policy";

const canEdit = (a: Authority) => a.project.includes("project.edit");
function ReviewDetail({ctx, layer, review}: LayerProps & {review: ChangeReview}) {
  const {client, project, accountId, lang} = ctx;
  const org = project.organization_id;
  const t = translate(lang);
  const [body, setBody] = useState("");
  const [note, setNote] = useState("");
  const [anchor, setAnchor] = useState("");
  const [operationId, setOperationId] = useState("");
  const [page, setPage] = useState(0);
  const pending = useRef<{intent: string; operationId: string} | null>(null);
  const read = useCallback(async () => {
    const [snapshot, comments, reviews] = await Promise.all([
      getChangeset(client, org, project.id, review.changeset_id), listReviewComments(client, org, project.id, review.id),
      listChangeReviews(client, org, project.id)
    ]);
    const current = reviews.items.find(r => r.id === review.id && r.changeset_id === snapshot.id &&
      r.source_id === layer.source_id && r.content_revision === snapshot.resulting_content_revision);
    if (!current || snapshot.source_id !== layer.source_id || snapshot.id !== review.changeset_id ||
      review.content_revision !== snapshot.resulting_content_revision || (snapshot.project_id && snapshot.project_id !== project.id) ||
      (snapshot.organization_id && snapshot.organization_id !== org)) throw Error("REVIEW_REVISION");
    return {current, snapshot, comments:comments.items.filter(c => c.review_id === review.id && c.changeset_id === snapshot.id &&
      c.content_revision === snapshot.resulting_content_revision)};
  }, [client, org, project.id, review.id, review.changeset_id, review.content_revision, layer.source_id]);
  const state = useTeamData(ctx, read);
  const value = state.data?.value;
  const visible = value?.snapshot.operations.slice(page * 50, (page + 1) * 50) ?? [];
  const inspected = visible.find(op => op.id === operationId);
  const writable = !state.busy && project.status === "active" && state.data && canEdit(state.data.auth);
  function decide(status: "approved" | "changes_requested") {
    if (value?.current.status !== "pending" || value.current.assignee_user_id !== accountId) return;
    void state.act(canEdit, async token => {
      const r = await decideChangeReview(client, org, project.id, review.id, {status, decision_note:note}, token);
      if (r.id !== review.id || r.changeset_id !== review.changeset_id || r.content_revision !== review.content_revision || r.status !== status) throw Error("REVIEW_DECISION");
      return t("Quyết định đã ghi nhận", "Decision recorded") + " · " + r.status + " · " + r.content_revision;
    });
  }
  return <div><Button size="mini" disabled={state.busy} onClick={() => void state.refresh()}>{t("Đọc lại yêu cầu duyệt", "Reload review")}</Button>
    {state.error && <p role="alert">{state.error}</p>}{state.receipt && <p role="status">{state.receipt}</p>}
    {value && <><p>{value.current.status} · {value.current.content_revision} · {value.current.assignee_user_id}</p>
      {value.current.decision_note && <p>{value.current.decision_note}</p>}
      <details><summary>{t("Đối chiếu thao tác", "Inspect changes")} ({value.snapshot.operation_count})</summary>
        <label>{t("Thao tác", "Operation")}<select value={operationId} onChange={e => setOperationId(e.target.value)}>
          <option value="">—</option>{visible.map(op => <option key={op.id} value={op.id}>{op.op_type} · {op.feature_id}</option>)}</select></label>
        {value.snapshot.operations.length > 50 && <>
          <Button size="mini" disabled={page === 0} onClick={() => {setPage(page - 1); setOperationId("");}}>{t("Trước", "Previous")}</Button>
          <span>{page + 1} / {Math.ceil(value.snapshot.operations.length / 50)}</span>
          <Button size="mini" disabled={(page + 1) * 50 >= value.snapshot.operations.length} onClick={() => {setPage(page + 1); setOperationId("");}}>{t("Sau", "Next")}</Button>
        </>}
        {inspected && <dl><dt>{t("Trước", "Before")}</dt><dd><pre>{JSON.stringify({geometry:inspected.before_geometry, properties:inspected.before_properties}, null, 2)}</pre></dd>
          <dt>{t("Sau", "After")}</dt><dd><pre>{JSON.stringify({geometry:inspected.after_geometry, properties:inspected.after_properties}, null, 2)}</pre></dd></dl>}
      </details>
      <ul>{value.comments.map(c => <li key={c.id}>{c.author_display} · {c.created_at} {c.feature_id && <>· {c.feature_id}</>} · {c.body}</li>)}</ul>
      {writable && <form onSubmit={e => {
        e.preventDefault();
        if (!body.trim() || (anchor && !value.snapshot.operations.some(op => op.feature_id === anchor))) return;
        const intent = JSON.stringify([review.id, body.trim(), anchor]);
        if (pending.current?.intent !== intent) pending.current = {intent, operationId:crypto.randomUUID()};
        const operationId = pending.current.operationId;
        void state.act(canEdit, async token => {
          const c = await addReviewComment(client, org, project.id, review.id,
            {body:body.trim(), feature_id:anchor || null, operation_id:operationId}, token);
          if (!uuid.test(c.id) || c.author_actor_id !== accountId || c.review_id !== review.id || c.changeset_id !== review.changeset_id ||
            c.content_revision !== review.content_revision || c.feature_id !== (anchor || null)) throw Error("COMMENT_RECEIPT");
          pending.current = null;
          setBody("");
          return t("Bình luận đã ghi nhận", "Comment recorded") + " · " + c.id;
        });
      }}>
        <label>{t("Gắn với đối tượng", "Comment anchor")}<select value={anchor} onChange={e => setAnchor(e.target.value)}>
          <option value="">{t("Cả changeset", "Entire changeset")}</option>{(anchor && !visible.some(op => op.feature_id === anchor)) && <option value={anchor}>{anchor}</option>}{visible.map(op =>
            <option key={op.id} value={op.feature_id}>{op.feature_id}</option>)}</select></label>
        <label>{t("Bình luận", "Comment")}<textarea required value={body} maxLength={2000} onChange={e => setBody(e.target.value)}/></label>
        <Button htmlType="submit" size="small" disabled={!body.trim()}>{t("Gửi bình luận", "Add comment")}</Button>
      </form>}
      {writable && value.current.status === "pending" && value.current.assignee_user_id === accountId && <>
        <label>{t("Ý kiến người duyệt", "Decision note")}<textarea value={note} maxLength={500} onChange={e => setNote(e.target.value)}/></label>
        <Button size="small" onClick={() => decide("approved")}>{t("Duyệt changeset", "Approve changeset")}</Button>
        <Button size="small" onClick={() => decide("changes_requested")}>{t("Yêu cầu chỉnh sửa", "Request changes")}</Button>
      </>}
    </>}
  </div>;
}

export function ChangesetReview({ctx, layer}: LayerProps) {
  const {client, project, lang} = ctx;
  const org = project.organization_id;
  const t = translate(lang);
  const [selection, setSelection] = useState("");
  const [reviewId, setReviewId] = useState("");
  const [assignee, setAssignee] = useState("");
  const read = useCallback(async (_a: Authority, signal: AbortSignal) => {
    const access = await client.request<{restricted:boolean}>(projectApiPath(org, project.id) + "/access/mine", {signal});
    if (access.restricted !== false) return null;
    const [changesets, reviews] = await Promise.all([listChangesets(client, org, project.id, layer.source_id, {limit:50}),
      listChangeReviews(client, org, project.id)]);
    return {changesets:changesets.items.filter(c => c.source_id === layer.source_id), reviews:reviews.items.filter(r => r.source_id === layer.source_id)};
  }, [client, org, project.id, layer.source_id]);
  const state = useTeamData(ctx, read);
  const data = state.data?.value;
  const changeset = data?.changesets.find(c => c.id === selection);
  const review = data?.reviews.find(r => r.id === reviewId);
  return <section><header><strong>{t("Duyệt changeset", "Changeset reviews")}</strong>
    <Button size="mini" disabled={state.busy} onClick={() => void state.refresh()}>{t("Tải lại", "Refresh")}</Button></header>
    {state.error && <p role="alert">{state.error}</p>}{state.receipt && <p role="status">{state.receipt}</p>}
    {state.data && !data && <p>{t("Lịch sử toàn nguồn yêu cầu phạm vi đọc toàn dự án.", "Source history requires unrestricted project read access.")}</p>}
    {state.data && data && <>
      <details><summary>{t("Nhật ký thay đổi nguồn", "Source change history")} ({data.changesets.length})</summary>
        <ol>{data.changesets.map(c => <li key={c.id}>{c.created_at} · {c.actor_display_snapshot} · {c.summary} · {c.resulting_content_revision}</li>)}</ol>
      </details>
      {canEdit(state.data.auth) && <form onSubmit={e => {
        e.preventDefault();
        if (!changeset || !uuid.test(assignee)) return;
        void state.act(canEdit, async token => {
          const r = await createChangeReview(client, org, project.id, {changeset_id:changeset.id, assignee_user_id:assignee}, token);
          if (r.source_id !== layer.source_id || r.changeset_id !== changeset.id || r.content_revision !== changeset.resulting_content_revision ||
            r.assignee_user_id !== assignee || !uuid.test(r.id)) throw Error("REVIEW_RECEIPT");
          setReviewId(r.id);
          return t("Đã tạo yêu cầu duyệt", "Review created") + " · " + r.id;
        });
      }}>
        <label>{t("Bộ thay đổi", "Changeset")}<select value={selection} onChange={e => setSelection(e.target.value)}><option value="">—</option>
          {data.changesets.map(c => <option key={c.id} value={c.id}>{c.summary} · {c.resulting_content_revision}</option>)}</select></label>
        <label>{t("Mã người duyệt (UUID)", "Reviewer ID (UUID)")}<input value={assignee} onChange={e => setAssignee(e.target.value.trim())}/></label>
        <Button htmlType="submit" size="small" disabled={state.busy || project.status !== "active" || !changeset || !uuid.test(assignee) ||
          data.reviews.some(r => r.changeset_id === selection && r.assignee_user_id === assignee && r.status === "pending")}>{t("Giao duyệt", "Assign review")}</Button>
      </form>}
      <label>{t("Yêu cầu duyệt", "Review")}<select value={reviewId} onChange={e => setReviewId(e.target.value)}><option value="">—</option>
        {data.reviews.map(r => <option key={r.id} value={r.id}>{r.content_revision} · {r.status} · {r.assignee_user_id}</option>)}</select></label>
      {review && <ReviewDetail key={review.id} ctx={ctx} layer={layer} review={review}/>}
    </>}
  </section>;
}
