import type {ResourceGrant} from "../../../../../../packages/client-sdk/src/organizations";
import type {Branch, MyRegion} from "../../../../../../packages/client-sdk/src/collaboration-lifecycle";
import type {SpatialFeature} from "../../../../../../packages/client-sdk/src/spatial";

export const uuid = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

export function currentProjectGrants(grants: ResourceGrant[], organization: string, project: string) {
  return grants.filter(grant => grant.organization_id === organization && grant.scope_kind === "project" &&
    grant.project_id === project && !grant.revoked_at);
}

export function canMerge(branch: Branch, actor: string, revision: string, manager = false) {
  if (branch.status !== "open" || !branch.operations.length || revision !== branch.base_content_revision) return false;
  if (!branch.review_required) return true;
  return (branch.owner_id === actor || branch.reviewer_user_id === actor || manager) &&
    branch.review_status === "approved" && branch.reviewed_draft_revision === branch.draft_revision &&
    branch.reviewed_content_revision === revision;
}

export function assignmentState(bounds: Pick<MyRegion, "valid_from" | "valid_until">, now = Date.now()) {
  const start = bounds.valid_from === null ? -Infinity : Date.parse(bounds.valid_from);
  const end = bounds.valid_until === null ? Infinity : Date.parse(bounds.valid_until);
  if (Number.isNaN(start) || Number.isNaN(end) || start >= end) return "unknown";
  if (now >= end) return "expired";
  return start > now ? "scheduled" : "active";
}

export function appendBranchAttribute({branch, actor, revision, feature, field, attributes, edit, limit}: {
  branch: Branch; actor:string; revision:number; feature:string; field:string;
  attributes:SpatialFeature["attributes"]; edit:string | number | boolean | null; limit:number;
}) {
  if (branch.status !== "open" || branch.owner_id !== actor || branch.draft_revision !== revision ||
    !Number.isSafeInteger(limit) || branch.operations.length >= limit || branch.operations.some(op => op.feature_id === feature) ||
    !Object.hasOwn(attributes, field) || attributes[field] === edit) throw Error("DRAFT_PRECONDITION");
  const operations = [...branch.operations, {op_type:"update" as const, feature_id:feature, properties:{...attributes, [field]:edit}}];
  if (new Blob([JSON.stringify(operations)]).size > 4 * 1024 * 1024) throw Error("DRAFT_SIZE_LIMIT");
  return operations;
}
