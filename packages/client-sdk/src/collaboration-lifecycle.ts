// SPEC 085 §06/§07 callers: data branches, Feature revisions and Region
// management. Wire shapes mirror apps/api-rust (editing.rs, gis_access.rs).
// UNVERIFIED against a running server. Rebase profiles are candidate-only:
// the host must have negotiated them; absent means the strict revision contract.
import {ApiClient, projectApiPath} from "./http";

export type RebasePolicy = "independent-attributes-v1" | "independent-features-v1";

export interface BranchOperation {
  op_type: "create" | "update" | "delete";
  feature_id: string;
  geometry?: Record<string, unknown> | null;
  properties?: Record<string, unknown> | null;
}

export type BranchStatus = "open" | "merged" | "closed" | "rejected";
export type BranchReviewStatus = "none" | "pending" | "approved" | "changes_requested";

export interface BranchSummary {
  id: string;
  source_id: string;
  name: string;
  base_content_revision: string;
  status: BranchStatus;
  draft_revision: number;
  operation_count: number;
  created_by: string;
  owner_id: string;
  review_required: boolean;
  review_status: BranchReviewStatus;
  reviewer_user_id: string | null;
  merged_changeset_id: string | null;
  archived_at: string | null;
}

export interface Branch {
  id: string;
  source_id: string;
  base_content_revision: string;
  base_schema_revision: string | null;
  status: BranchStatus;
  draft_revision: number;
  operations: BranchOperation[];
  owner_id: string;
  review_required: boolean;
  review_status: BranchReviewStatus;
  reviewer_user_id: string | null;
  reviewed_draft_revision: number | null;
  reviewed_content_revision: string | null;
  /** Source CRS recorded at creation; merge and re-pin are refused (409 BRANCH_CRS_CHANGED) if it differs. */
  stored_crs: number | null;
  merged_changeset_id: string | null;
}

export interface FeatureVersion {
  feature_id: string;
  exists: boolean;
  /** True when the last journaled change deleted the Feature (a tombstone). */
  tombstone: boolean;
  /** Opaque: ID of the last changeset that touched the Feature, null = source baseline. */
  feature_revision: string | null;
  last_op: "create" | "update" | "delete" | null;
  content_revision_at_change: string | null;
  /** Number of (re)creations; a recreated ID advances it. */
  created_generation: number;
}

const csrf = (token: string): Record<string, string> => ({"x-openvietgis-csrf": token});

function branchesPath(organization: string, project: string): string {
  return projectApiPath(organization, project) + "/editing/branches";
}

function post<T>(
  client: ApiClient, path: string, token: string, body?: unknown,
): Promise<T> {
  const request: RequestInit = { method: "POST", headers: csrf(token) };
  const encoded = JSON.stringify(body);
  if (encoded !== undefined) request.body = encoded;
  return client.request<T>(path, request);
}

export function listBranches(
  client: ApiClient, organization: string, project: string,
  options: {sourceId?: string; includeArchived?: boolean} = {},
): Promise<{items: BranchSummary[]}> {
  const query = new URLSearchParams();
  if (options.sourceId) query.set("source_id", options.sourceId);
  if (options.includeArchived) query.set("include_archived", "true");
  const text = query.toString();
  const suffix = text ? "?" + text : "";
  return client.request(branchesPath(organization, project) + suffix);
}

export function createBranch(
  client: ApiClient, organization: string, project: string, token: string,
  body: {source_id: string; name: string; base_content_revision?: string; require_review?: boolean},
): Promise<Branch> {
  return post(client, branchesPath(organization, project), token, body);
}

export function getBranch(
  client: ApiClient, organization: string, project: string, branch: string,
): Promise<Branch> {
  return client.request(branchesPath(organization, project) + "/" + encodeURIComponent(branch));
}

// acknowledge_native_crs is the CRS the draft geometry is in: required (and equal to the layer's
// native EPSG) for an extended native VN-2000 source, refused for any other. The server never
// supplies it, so a WGS84 lon/lat draft cannot be committed as easting/northing.
export function saveBranchDraft(
  client: ApiClient, organization: string, project: string, branch: string, token: string,
  body: {expected_draft_revision: number; operations: BranchOperation[]; acknowledge_native_crs?: number},
): Promise<{id: string; draft_revision: number}> {
  return client.request(branchesPath(organization, project) + "/" + encodeURIComponent(branch) + "/draft", {
    method: "PUT", headers: csrf(token), body: JSON.stringify(body),
  });
}

export function compareBranch(
  client: ApiClient, organization: string, project: string, branch: string,
): Promise<{id: string; operations: number; report?: Record<string, unknown>}> {
  return client.request(branchesPath(organization, project) + "/" + encodeURIComponent(branch) + "/compare");
}

function branchAction<T>(
  client: ApiClient, organization: string, project: string, branch: string,
  action: string, token: string, body?: unknown,
): Promise<T> {
  return post(client, branchesPath(organization, project) + "/" + encodeURIComponent(branch) + "/" + action, token, body);
}

/** Re-pin the draft to the current source; refused (409) on any intervening touch or unproven topology. */
export function rebaseBranch(
  client: ApiClient, organization: string, project: string, branch: string, token: string,
  body: {expected_draft_revision: number; expected_current_content_revision: string; acknowledge_native_crs?: number},
) {
  return branchAction<{id: string; draft_revision: number; base_content_revision: string; changed: boolean}>(
    client, organization, project, branch, "rebase", token, body);
}

export function requestBranchReview(
  client: ApiClient, organization: string, project: string, branch: string, token: string,
  body: {expected_draft_revision: number; reviewer_user_id: string},
) {
  return branchAction<{id: string; review_status: "pending"}>(client, organization, project, branch, "review", token, body);
}

export function decideBranchReview(
  client: ApiClient, organization: string, project: string, branch: string, token: string,
  body: {decision: "approved" | "changes_requested"; note?: string},
) {
  return branchAction<{id: string; review_status: string; reviewed_content_revision: string}>(
    client, organization, project, branch, "review/decide", token, body);
}

/** Merge goes through the normal changeset commit; a retry returns the same receipt. */
export function mergeBranch(
  client: ApiClient, organization: string, project: string, branch: string, token: string,
  body: {expected_draft_revision: number; summary?: string; rebase_policy?: RebasePolicy; acknowledge_native_crs?: number},
) {
  return branchAction<{id: string; status: "merged"; changeset_id: string}>(
    client, organization, project, branch, "merge", token, body);
}

export function closeBranch(client: ApiClient, organization: string, project: string, branch: string, token: string) {
  return client.requestWithoutBody(
    branchesPath(organization, project) + "/" + encodeURIComponent(branch) + "/close",
    {method: "POST", headers: csrf(token)});
}

export function rejectBranch(
  client: ApiClient, organization: string, project: string, branch: string, token: string, note = "",
) {
  return client.requestWithoutBody(
    branchesPath(organization, project) + "/" + encodeURIComponent(branch) + "/reject",
    {method: "POST", headers: csrf(token), body: JSON.stringify({note})});
}

export function reopenBranch(client: ApiClient, organization: string, project: string, branch: string, token: string) {
  return branchAction<{id: string; status: "open"; draft_revision: number}>(
    client, organization, project, branch, "reopen", token);
}

export function archiveBranch(client: ApiClient, organization: string, project: string, branch: string, token: string) {
  return client.requestWithoutBody(
    branchesPath(organization, project) + "/" + encodeURIComponent(branch) + "/archive",
    {method: "POST", headers: csrf(token)});
}

export function transferBranch(
  client: ApiClient, organization: string, project: string, branch: string, token: string, ownerId: string,
) {
  return branchAction<{id: string; owner_id: string}>(
    client, organization, project, branch, "transfer", token, {owner_id: ownerId});
}

/** Stable Feature revisions and tombstones derived from the changeset journal (unrestricted readers). */
export function getFeatureVersions(
  client: ApiClient, organization: string, project: string, source: string, token: string, featureIds: string[],
): Promise<{source_id: string; content_revision: string; schema_revision: string; items: FeatureVersion[]}> {
  return post(
    client,
    projectApiPath(organization, project) + "/sources/" + encodeURIComponent(source) + "/feature-versions",
    token, {feature_ids: featureIds});
}

export interface EditingCapabilities {
  rebase_profiles: RebasePolicy[];
  /** expected_feature_revision on commit operations is honoured (409 FEATURE_REVISION_CONFLICT). */
  feature_revision_preconditions: boolean;
  feature_set_lease: {max_features_per_request: number; max_active_leases_per_actor: number};
  /** The commit request accepts lease_token. */
  lease_token: boolean;
  /** Branch merge, rebase and review accept acknowledge_native_crs. */
  branch_crs_acknowledgement: boolean;
  limits: {
    max_operations_per_commit: number;
    max_rebase_operations: number;
    max_feature_versions_per_request: number;
    max_offline_package_features: number;
  };
}

/** Profiles and limits to negotiate before editing; readable by scoped members (static values). */
export function getEditingCapabilities(client: ApiClient, organization: string, project: string): Promise<EditingCapabilities> {
  return client.request(projectApiPath(organization, project) + "/editing/capabilities");
}

export interface FeatureLease {
  source_id: string;
  feature_id: string;
  actor_id: string;
  actor_name: string;
  expires_at: string;
}

/** Live leases of the project (human project members only). */
export function listFeatureLeases(client: ApiClient, organization: string, project: string): Promise<{items: FeatureLease[]}> {
  return client.request(projectApiPath(organization, project) + "/collaboration/edit-locks");
}

/** Acquire or renew a 45 s lease on one feature; another holder is 409 FEATURE_LOCKED. */
export function acquireFeatureLease(
  client: ApiClient, organization: string, project: string, csrfToken: string,
  body: {source_id: string; feature_id: string; token: string},
): Promise<FeatureLease> {
  return post(client, projectApiPath(organization, project) + "/collaboration/edit-locks", csrfToken, body);
}

export function releaseFeatureLease(
  client: ApiClient, organization: string, project: string, csrfToken: string,
  body: {source_id: string; feature_id: string; token: string},
): Promise<{released: true}> {
  return post(client, projectApiPath(organization, project) + "/collaboration/edit-locks/release", csrfToken, body);
}

/** All-or-nothing 45 s lease for up to 100 features; a conflict (409 FEATURE_LOCKED) acquires none. */
export function acquireFeatureSetLease(
  client: ApiClient, organization: string, project: string, token: string,
  body: {source_id: string; feature_ids: string[]; token: string},
): Promise<{items: FeatureLease[]}> {
  return post(client, projectApiPath(organization, project) + "/collaboration/edit-locks/batch", token, body);
}

export function releaseFeatureSetLease(
  client: ApiClient, organization: string, project: string, token: string,
  body: {source_id: string; feature_ids: string[]; token: string},
): Promise<{released: true; count: number}> {
  return post(client, projectApiPath(organization, project) + "/collaboration/edit-locks/batch/release", token, body);
}

// ---- §07 Region management (assignment is never authorization) ----

export interface RegionAssignment {
  id: string;
  user_id: string | null;
  group_id: string | null;
  valid_from: string | null;
  valid_until: string | null;
}

export interface Region {
  id: string;
  code: string;
  name: string;
  crs_code: 4326;
  boundary: Record<string, unknown>;
  boundary_revision: number;
  status: "active" | "archived";
  valid_from: string | null;
  valid_until: string | null;
  assignments: RegionAssignment[];
  grant_rule_ids: string[];
}

function regionsPath(organization: string, project: string): string {
  return projectApiPath(organization, project) + "/access/regions";
}

export function listRegions(client: ApiClient, organization: string, project: string): Promise<{items: Region[]}> {
  return client.request(regionsPath(organization, project));
}

export function createRegion(
  client: ApiClient, organization: string, project: string, token: string,
  body: {code: string; name: string; boundary: Record<string, unknown>; valid_from?: string; valid_until?: string},
): Promise<{id: string; boundary_revision: number}> {
  return post(client, regionsPath(organization, project), token, body);
}

export function updateRegion(
  client: ApiClient, organization: string, project: string, region: string, token: string,
  body: {
    expected_boundary_revision: number; name?: string; boundary?: Record<string, unknown>;
    status?: "archived" | "active"; valid_from?: string; valid_until?: string;
    /** An absent end keeps the current value; set these to remove it. */
    clear_valid_from?: boolean; clear_valid_until?: boolean;
  },
): Promise<{id: string; boundary_revision: number}> {
  return client.request(regionsPath(organization, project) + "/" + encodeURIComponent(region), {
    method: "PATCH", headers: csrf(token), body: JSON.stringify(body),
  });
}

export interface MyRegion {
  /** Region id. */
  id: string;
  assignment_id: string;
  code: string;
  name: string;
  valid_from: string | null;
  valid_until: string | null;
  expired: boolean;
}

/** The caller's own assignments only: no boundary, grants or other assignees. */
export function listMyRegions(client: ApiClient, organization: string, project: string): Promise<{items: MyRegion[]}> {
  return client.request(regionsPath(organization, project) + "/mine");
}

export interface RegionHistoryItem {
  boundary_revision: number;
  current: boolean;
  name: string;
  status: "active" | "archived";
  boundary: Record<string, unknown>;
  valid_from: string | null;
  valid_until: string | null;
  replaced_by: string | null;
  replaced_at: string | null;
}

/** Current state first, then the snapshot taken before each update, newest first. */
export function listRegionHistory(
  client: ApiClient, organization: string, project: string, region: string,
): Promise<{items: RegionHistoryItem[]}> {
  return client.request(regionsPath(organization, project) + "/" + encodeURIComponent(region) + "/history");
}

export function assignRegion(
  client: ApiClient, organization: string, project: string, region: string, token: string,
  body: {user_id?: string; group_id?: string; valid_from?: string; valid_until?: string},
): Promise<{id: string; grants_access: false}> {
  return post(client, regionsPath(organization, project) + "/" + encodeURIComponent(region) + "/assignments", token, body);
}

export function unassignRegion(
  client: ApiClient, organization: string, project: string, region: string, assignment: string, token: string,
) {
  return client.requestWithoutBody(
    regionsPath(organization, project) + "/" + encodeURIComponent(region) + "/assignments/" + encodeURIComponent(assignment),
    {method: "DELETE", headers: csrf(token)});
}

/** The only call that grants access: an explicit, audited rule on the region boundary. */
export function grantRegion(
  client: ApiClient, organization: string, project: string, region: string, token: string,
  body: {user_id?: string; group_id?: string; layer_id: string; actions: string[]},
): Promise<{rule_id: string}> {
  return post(client, regionsPath(organization, project) + "/" + encodeURIComponent(region) + "/grants", token, body);
}
