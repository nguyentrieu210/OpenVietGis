// SPEC 085 §04A callers: publish a local project (staged, idempotent, recoverable),
// clone, and lineage. Wire shapes mirror apps/api-rust/src/tenancy/lifecycle.rs.
// UNVERIFIED against a running server.
//
// Publish flow: stage -> create layers and commit features into the staged project
// through the normal catalog/changeset routes -> commit. A client that crashes or
// loses an ACK reads the publication back (list/get) to learn exactly what exists,
// then resumes, commits or aborts. The local project is never modified by any call.
import {ApiClient, ApiError} from "./http";
import type {Project} from "./projects";

export type PublicationStatus = "staged" | "committed" | "aborted";

export interface PublishManifestLayer {
  /** Stable identity of the layer in the local store (not a server ID). */
  local_layer_id: string;
  name: string;
  feature_count: number;
  /** CRS the layer's coordinates are stored in; commit returns 409 PUBLICATION_CRS_MISMATCH if the staged source differs. */
  stored_crs: number;
  /** featureIdsDigest of every feature ID of the layer; feature IDs are preserved. */
  ids_sha256: string;
}

export interface PublishRequest {
  /** Client-generated idempotency key: a retry with the same body returns the same publication. */
  operation_id: string;
  workspace_id?: string;
  name: string;
  slug: string;
  /** Opaque local project identity (never a credential or a filesystem path). */
  origin_ref: string;
  origin_revision?: string;
  /** assets must be empty: the server refuses asset transfer (PUBLISH_ASSETS_UNSUPPORTED). */
  manifest: {layers: PublishManifestLayer[]; assets?: []};
}

export interface LayerBinding {
  local_layer_id: string;
  /** Server layer created inside the staged project. */
  layer_id: string;
}

export interface PublicationLayerRecord extends LayerBinding {
  source_id: string;
  feature_count: number;
  ids_sha256: string;
  stored_crs: number | null;
  content_revision: string;
  schema_revision: string;
}

export interface Publication {
  id: string;
  project_id: string;
  operation_id: string;
  origin_ref: string;
  status: PublicationStatus;
  manifest: PublishRequest["manifest"] & {origin_revision?: string};
  layer_map: PublicationLayerRecord[] | null;
  expires_at: string;
  created_at: string;
  committed_at: string | null;
  aborted_at: string | null;
}

export interface ProjectLineage {
  project_id: string;
  relation: "publish" | "clone" | "fork";
  origin_kind: "local" | "project";
  origin_ref: string | null;
  /** Null when the caller cannot read the origin project themselves. */
  origin_project_id: string | null;
  origin_visible: boolean;
  origin_revision: string | null;
  operation_id: string;
  actor_id: string;
  feature_id_policy: "preserve";
  layer_map: Array<Record<string, unknown>>;
  completeness: Record<string, unknown>;
  created_at: string;
}

export interface CloneRequest {
  operation_id: string;
  /** "fork" records a linked fork of the origin; default "clone". */
  relation?: "clone" | "fork";
  workspace_id?: string;
  name: string;
  slug: string;
}

export interface CloneResult {
  project: Project;
  lineage: ProjectLineage;
  /** True when the server returned the original result of a retried operation. */
  replayed: boolean;
}

/**
 * Stable codes of a refused lifecycle call that changed nothing. 429 RATE_LIMITED (clone budget)
 * and 503 LIFECYCLE_BUSY / LIFECYCLE_TIMEOUT are safe to repeat with the same operation_id;
 * 409 codes (PROJECT_SLUG_EXISTS, OPERATION_ID_REUSED, TOO_MANY_OPEN_PUBLICATIONS,
 * PUBLICATION_*) need the caller to change something first.
 */
export const RETRYABLE_LIFECYCLE_CODES = ["RATE_LIMITED", "LIFECYCLE_BUSY", "LIFECYCLE_TIMEOUT"] as const;

/** True when repeating the identical request may succeed; a non-API error is never retryable. */
export async function isRetryableLifecycleError(error: unknown): Promise<boolean> {
  if (!(error instanceof ApiError)) return false;
  if (error.retryable) return true;
  const {code} = await error.readPayload();
  return (RETRYABLE_LIFECYCLE_CODES as readonly string[]).includes(code ?? "");
}

const csrf = (token: string): Record<string, string> => ({"x-openvietgis-csrf": token});

function orgPath(organization: string): string {
  return "/organizations/" + encodeURIComponent(organization);
}

function publicationsPath(organization: string): string {
  return orgPath(organization) + "/project-publications";
}

function publicationPath(organization: string, publication: string): string {
  return publicationsPath(organization) + "/" + encodeURIComponent(publication);
}

export function stageProjectPublication(
  client: ApiClient, organization: string, token: string, body: PublishRequest,
): Promise<Publication> {
  return client.request(publicationsPath(organization), {
    method: "POST", headers: csrf(token), body: JSON.stringify(body),
  });
}

/** The caller's own publications (recovery after a crash or lost ACK). */
export function listProjectPublications(
  client: ApiClient, organization: string, status?: PublicationStatus,
): Promise<Publication[]> {
  const suffix = status ? "?status=" + status : "";
  return client.request(publicationsPath(organization) + suffix);
}

export function getProjectPublication(
  client: ApiClient, organization: string, publication: string,
): Promise<Publication> {
  return client.request(publicationPath(organization, publication));
}

/** Verifies the staged inventory against the manifest and publishes atomically; safe to retry. */
export function commitProjectPublication(
  client: ApiClient, organization: string, publication: string, token: string, layers: LayerBinding[],
): Promise<Publication> {
  return client.request(publicationPath(organization, publication) + "/commit", {
    method: "POST", headers: csrf(token), body: JSON.stringify({layers}),
  });
}

export function abortProjectPublication(
  client: ApiClient, organization: string, publication: string, token: string,
): Promise<Publication> {
  return client.request(publicationPath(organization, publication) + "/abort", {
    method: "POST", headers: csrf(token),
  });
}

/** Independent same-organization copy with its own project ID; scoped members are refused. */
export function cloneProject(
  client: ApiClient, organization: string, project: string, token: string, body: CloneRequest,
): Promise<CloneResult> {
  return client.request(orgPath(organization) + "/projects/" + encodeURIComponent(project) + "/clone", {
    method: "POST", headers: csrf(token), body: JSON.stringify(body),
  });
}

/** Null for a project created natively on the Server. */
export function getProjectLineage(
  client: ApiClient, organization: string, project: string,
): Promise<ProjectLineage | null> {
  return client.request(orgPath(organization) + "/projects/" + encodeURIComponent(project) + "/lineage");
}

/**
 * Digest the server recomputes from the staged features: SHA-256 (lower hex) of the
 * byte-sorted feature IDs joined by "\n". Feature IDs are ASCII ([A-Za-z0-9_-]), so
 * the default code-unit sort equals the server's "C" collation.
 */
export async function featureIdsDigest(featureIds: readonly string[]): Promise<string> {
  const bytes = new TextEncoder().encode([...featureIds].sort().join("\n"));
  const digest = await globalThis.crypto.subtle.digest("SHA-256", bytes);
  return Array.from(new Uint8Array(digest), (byte) => byte.toString(16).padStart(2, "0")).join("");
}
