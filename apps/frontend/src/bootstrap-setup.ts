import {createOrganization, listMyOrganizations} from "../../../packages/client-sdk/src/organizations";
import type {ApiClient} from "../../../packages/client-sdk/src/http";
import {actorClient} from "./features/collaboration/session";
import {projectSlug} from "./project-data";

/** Ordinary authenticated organization creation; no initialization credential.
 * Verify the new owner membership before enabling project creation. */
export async function createWorkspaceOrganization(parent: ApiClient, accountId: string,
  name: string, signal: AbortSignal) {
  const clean = name.trim();
  if (!accountId || !clean || clean.length > 100) throw Error("ORGANIZATION_INPUT");
  const client = actorClient(parent, accountId, signal);
  const result = await createOrganization(client,{name:clean,slug:projectSlug(clean)});
  try {
    const organizations = await listMyOrganizations(client);
    const owner = organizations.find(o => o.id === result.organization.id && o.role === "owner" && o.status === "active");
    if (!owner) throw Error("ORGANIZATION_OUTCOME_REQUIRES_RECONCILIATION");
    return {organizations, owner};
  } catch {
    throw Error("ORGANIZATION_OUTCOME_REQUIRES_RECONCILIATION");
  }
}
