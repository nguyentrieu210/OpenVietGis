import { projectApiPath, type ApiClient } from "./http";

// SPEC 085 §06B data-branch client. UNVERIFIED: mirrors the Rust routes under
// /editing/branches (apps/api-rust/src/editing.rs); no live API contract test has run.
// A merge goes through the normal changeset commit, so stale-base and scope failures
// surface as the usual editing errors; callers must keep the draft on any non-2xx.

export type DataBranchStatus = "open" | "merged" | "closed" | (string & {});

export interface DataBranchSummary {
  id: string;
  source_id: string;
  name: string;
  base_content_revision: string;
  status: DataBranchStatus;
  draft_revision: number;
  operation_count: number;
  created_by: string;
  created_by_display: string;
  created_at: string;
  updated_at: string;
  merged_changeset_id: string | null;
}

export interface DataBranch {
  id: string;
  source_id: string;
  base_content_revision: string;
  base_schema_revision: string;
  status: DataBranchStatus;
  draft_revision: number;
  /** Draft operations use the changeset commit operation contract. */
  operations: unknown[];
  created_by: string;
  merged_changeset_id: string | null;
}

export interface DataBranchList { items: DataBranchSummary[] }

export interface CreateDataBranchInput {
  source_id: string;
  name: string;
  /** Defaults to the source's current content revision on the server. */
  base_content_revision?: string;
}

export interface DataBranchCompare {
  id: string;
  operations: number;
  report?: unknown;
}

export interface DataBranchMerge {
  id: string;
  status: "merged";
  changeset_id: string;
  /** Absent when the server replays an already-recorded merge after a lost acknowledgement. */
  changeset?: unknown;
}

function branchesRoot(organizationId: string, projectId: string): string {
  return projectApiPath(organizationId, projectId) + "/editing/branches";
}

function branchPath(organizationId: string, projectId: string, branchId: string): string {
  return branchesRoot(organizationId, projectId) + "/" + encodeURIComponent(branchId);
}

function json(method: string, body: unknown): RequestInit {
  return { method, headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) };
}

export function listDataBranches(
  client: ApiClient, organizationId: string, projectId: string, sourceId?: string
): Promise<DataBranchList> {
  const query = sourceId === undefined ? "" : "?source_id=" + encodeURIComponent(sourceId);
  return client.request<DataBranchList>(branchesRoot(organizationId, projectId) + query);
}

export function createDataBranch(
  client: ApiClient, organizationId: string, projectId: string, input: CreateDataBranchInput
): Promise<Omit<DataBranch, "operations" | "created_by" | "merged_changeset_id"> & { name: string }> {
  return client.request(branchesRoot(organizationId, projectId), json("POST", input));
}

export function getDataBranch(
  client: ApiClient, organizationId: string, projectId: string, branchId: string
): Promise<DataBranch> {
  return client.request<DataBranch>(branchPath(organizationId, projectId, branchId));
}

export function saveDataBranchDraft(
  client: ApiClient, organizationId: string, projectId: string, branchId: string,
  input: { expected_draft_revision: number; operations: unknown[] }
): Promise<{ id: string; draft_revision: number }> {
  return client.request(branchPath(organizationId, projectId, branchId) + "/draft", json("PUT", input));
}

export function compareDataBranch(
  client: ApiClient, organizationId: string, projectId: string, branchId: string
): Promise<DataBranchCompare> {
  return client.request<DataBranchCompare>(branchPath(organizationId, projectId, branchId) + "/compare");
}

export function mergeDataBranch(
  client: ApiClient, organizationId: string, projectId: string, branchId: string,
  input: { expected_draft_revision: number; summary?: string }
): Promise<DataBranchMerge> {
  return client.request(branchPath(organizationId, projectId, branchId) + "/merge", json("POST", input));
}

export function closeDataBranch(
  client: ApiClient, organizationId: string, projectId: string, branchId: string
): Promise<void> {
  return client.requestWithoutBody(branchPath(organizationId, projectId, branchId) + "/close", { method: "POST" });
}
