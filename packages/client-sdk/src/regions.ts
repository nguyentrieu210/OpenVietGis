import { projectApiPath, type ApiClient } from "./http";

// SPEC 085 §07 region management client. UNVERIFIED: mirrors the Rust routes under
// /access/regions (apps/api-rust/src/gis_access.rs); no live API contract test has run.
// Assignment is work allocation only; access is granted solely by `grantRegionAccess`.

export type RegionStatus = "active" | "archived" | (string & {});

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
  /** Boundaries are always EPSG:4326; the server rejects any other CRS. */
  crs_code: 4326;
  /** GeoJSON Polygon or MultiPolygon. */
  boundary: { type: "Polygon" | "MultiPolygon"; coordinates: unknown };
  boundary_revision: number;
  status: RegionStatus;
  valid_from: string | null;
  valid_until: string | null;
  assignments: RegionAssignment[];
  grant_rule_ids: string[];
}

export interface RegionList { items: Region[] }

export interface CreateRegionInput {
  code: string;
  name: string;
  boundary: Region["boundary"];
  valid_from?: string | null;
  valid_until?: string | null;
}

export interface UpdateRegionInput {
  expected_boundary_revision: number;
  name?: string;
  boundary?: Region["boundary"];
  status?: RegionStatus;
}

/** Exactly one subject (user or group) is required by the server. */
export type RegionSubject = { user_id: string; group_id?: never } | { group_id: string; user_id?: never };

export type AssignRegionInput = RegionSubject & { valid_until?: string | null };
export type GrantRegionAccessInput = RegionSubject & { layer_id: string; actions: string[] };

function regionsRoot(organizationId: string, projectId: string): string {
  return projectApiPath(organizationId, projectId) + "/access/regions";
}

function regionPath(organizationId: string, projectId: string, regionId: string): string {
  return regionsRoot(organizationId, projectId) + "/" + encodeURIComponent(regionId);
}

function json(method: string, body: unknown): RequestInit {
  return { method, headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) };
}

export function listRegions(client: ApiClient, organizationId: string, projectId: string): Promise<RegionList> {
  return client.request<RegionList>(regionsRoot(organizationId, projectId));
}

export function createRegion(
  client: ApiClient, organizationId: string, projectId: string, input: CreateRegionInput
): Promise<{ id: string; boundary_revision: number }> {
  return client.request(regionsRoot(organizationId, projectId), json("POST", input));
}

export function updateRegion(
  client: ApiClient, organizationId: string, projectId: string, regionId: string, input: UpdateRegionInput
): Promise<{ id: string; boundary_revision: number }> {
  return client.request(regionPath(organizationId, projectId, regionId), json("PATCH", input));
}

export function assignRegion(
  client: ApiClient, organizationId: string, projectId: string, regionId: string, input: AssignRegionInput
): Promise<{ id: string; grants_access: false }> {
  return client.request(regionPath(organizationId, projectId, regionId) + "/assignments", json("POST", input));
}

export function unassignRegion(
  client: ApiClient, organizationId: string, projectId: string, regionId: string, assignmentId: string
): Promise<void> {
  return client.requestWithoutBody(
    regionPath(organizationId, projectId, regionId) + "/assignments/" + encodeURIComponent(assignmentId),
    { method: "DELETE" }
  );
}

export function grantRegionAccess(
  client: ApiClient, organizationId: string, projectId: string, regionId: string, input: GrantRegionAccessInput
): Promise<{ rule_id: string }> {
  return client.request(regionPath(organizationId, projectId, regionId) + "/grants", json("POST", input));
}
