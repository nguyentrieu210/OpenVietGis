import {useCallback, useState} from "react";
import {Button} from "@openvietgis/ui-react/arco";
import {getBranch, getEditingCapabilities, saveBranchDraft, type Branch} from "../../../../../../packages/client-sdk/src/collaboration-lifecycle";
import {getSpatialFeature} from "../../../../../../packages/client-sdk/src/spatial";
import {attributeValue} from "../../../../../web-next/src/attributes/attribute-value";
import type {LayerProps} from "./Versions";
import {type Authority, translate, useTeamData} from "./use-team-data";
import {appendBranchAttribute} from "./policy";

const canEdit = (a: Authority) => a.project.includes("project.edit");
// Pin the user's draft on opening the editor. Reloading a stale server version
// never changes the CAS precondition or overwrites what the user has typed.
export function BranchDraft({ctx, layer, branch, feature}: LayerProps & {branch: Branch; feature: string}) {
  const {client, project, accountId, lang} = ctx;
  const org = project.organization_id;
  const [base] = useState(() => ({id:branch.id, draft:branch.draft_revision, source:branch.source_id,
    content:branch.base_content_revision, schema:branch.base_schema_revision}));
  const [fieldId, setField] = useState("");
  const [raw, setRaw] = useState("");
  const [asNull, setNull] = useState(false);
  const [validation, setValidation] = useState("");
  const t = translate(lang);
  const read = useCallback(async (auth: Authority, signal: AbortSignal) => {
    if (!canEdit(auth) || base.schema === null) throw Error("BRANCH_PERMISSION");
    const [detail, current, caps] = await Promise.all([
      getSpatialFeature(client, org, project.id, layer.id, feature, {content_revision:base.content,
        schema_revision:base.schema, include_geometry:false}, signal),
      getBranch(client, org, project.id, base.id), getEditingCapabilities(client, org, project.id)
    ]);
    const s = detail.context;
    if (s.organization_id !== org || s.project_id !== project.id || s.layer_id !== layer.id || s.source_id !== base.source ||
      s.content_revision !== base.content || s.schema_revision !== base.schema || detail.feature.feature_id !== feature ||
      current.id !== base.id || current.source_id !== base.source || current.owner_id !== accountId) throw Error("DRAFT_SCOPE");
    return {current, attrs:detail.feature.attributes, limit:caps.limits.max_operations_per_commit};
  }, [client, org, project.id, layer.id, feature, base, accountId]);
  const state = useTeamData(ctx, read);
  const value = state.data?.value;
  const current = value?.current;
  const field = layer.source.schema.fields.find(f => f.field_id === fieldId);
  const ready = current && value && current.status === "open" && current.draft_revision === base.draft &&
    current.base_content_revision === base.content && current.base_schema_revision === base.schema &&
    current.stored_crs === 4326 && layer.source.stored_crs?.code === 4326 && current.operations.length < value.limit &&
    !current.operations.some(op => op.feature_id === feature) && base.content === layer.source.content_revision &&
    base.schema === layer.source.schema_revision && layer.source.schema.state === "known" && layer.source.schema.fields.every(f => Object.hasOwn(value.attrs, f.field_id));
  return <form onSubmit={e => {
    e.preventDefault();
    if (!ready || !value || !current || !field) return;
    let edit: string | number | boolean | null;
    try {edit = attributeValue(field, raw, asNull);}
    catch (error) {setValidation(error instanceof Error ? error.message : t("Giá trị không hợp lệ.", "Invalid value.")); return;}
    if (edit === value.attrs[field.field_id]) {setValidation(t("Giá trị trùng bản gốc.", "Value matches the base.")); return;}
    let operations: Branch["operations"];
    try {
      operations = appendBranchAttribute({branch:current, actor:accountId, revision:base.draft, feature, field:field.field_id,
        attributes:value.attrs, edit, limit:value.limit});
    } catch (error) {
      setValidation(error instanceof Error && error.message === "DRAFT_SIZE_LIMIT" ? t("Nhánh vượt 4 MiB.", "Draft exceeds 4 MiB.") :
        t("Kiểm tra lại revision, đối tượng và giới hạn thao tác.", "Check draft revision, feature and operation limit."));
      return;
    }
    setValidation("");
    void state.act(canEdit, async token => {
      const r = await saveBranchDraft(client, org, project.id, base.id, token, {expected_draft_revision:base.draft, operations});
      if (r.id !== base.id || r.draft_revision !== base.draft + 1) throw Error("DRAFT_RECEIPT");
      return t("Đã lưu nháp trên nhánh", "Branch draft saved") + " · r" + r.draft_revision;
    });
  }}>
    <p>FID {feature} · r{base.draft}</p>
    <label>{t("Trường", "Field")}<select value={fieldId} onChange={e => {
      const id = e.target.value;
      setField(id); setValidation(""); setRaw(String(value?.attrs[id] ?? "")); setNull(value?.attrs[id] === null);
    }}><option value="">—</option>{layer.source.schema.fields.map(f => <option key={f.field_id} value={f.field_id}>{f.name} · {f.type}</option>)}</select></label>
    {field && <><label>{t("Giá trị nháp", "Draft value")}<input value={raw} disabled={asNull} onChange={e => setRaw(e.target.value)} maxLength={4096}/></label>
      {field.nullable && <label><span><input type="checkbox" checked={asNull} onChange={e => setNull(e.target.checked)}/> NULL</span></label>}</>}
    {validation && <p role="alert">{validation}</p>}{state.error && <p role="alert">{state.error}</p>}
    {state.receipt && <p role="status">{state.receipt}</p>}
    {current && current.draft_revision !== base.draft && <p>{t("Revision hiện hành", "Current draft revision")} · r{current.draft_revision}</p>}
    <Button htmlType="submit" size="small" disabled={!ready || !field || state.busy || project.status !== "active"}>{t("Thêm thay đổi vào nháp", "Add attribute change to draft")}</Button>
    <Button size="mini" htmlType="button" disabled={state.busy} onClick={() => void state.refresh()}>{t("Đối chiếu revision", "Check revision")}</Button>
  </form>;
}
