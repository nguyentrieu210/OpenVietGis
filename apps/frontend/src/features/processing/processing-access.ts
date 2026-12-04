import {getCurrentUser} from "../../../../../packages/client-sdk/src/auth";
import type {ApiClient} from "../../../../../packages/client-sdk/src/http";
import {projectAccessFlight} from "../../../../web-next/src/project-access-flight";

export async function loadProcessingAccess(client: ApiClient, org: string, project: string, accountId: string) {
  const [user, {permissions, access}] = await Promise.all([
    getCurrentUser(client),
    projectAccessFlight(client, {org, project, account: accountId})
  ]);
  const current = user.id === accountId && user.status === "active";
  const canRead = current && permissions.permissions.includes("project.read");
  const canEdit = canRead && permissions.permissions.includes("project.edit");
  return {
    canRead,
    canEdit,
    canManage: canEdit && permissions.permissions.includes("project.manage"),
    unrestricted: current && access.restricted === false
  };
}
