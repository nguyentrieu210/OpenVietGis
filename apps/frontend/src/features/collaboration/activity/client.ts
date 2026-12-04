import {getEffectivePermissions} from "../../../../../../packages/client-sdk/src/organizations";
import {ApiError, projectApiPath} from "../../../../../../packages/client-sdk/src/http";
import type {WorkbenchFeatureContext} from "../../../feature-panels";
import {requireActor} from "../session";

export type Context = WorkbenchFeatureContext;
export type T = (vi: string, en: string) => string;
export type Scope = Pick<Context,"client" | "project" | "accountId">;
export const projectPath = ({project}: Scope) => projectApiPath(project.organization_id,project.id);
export const accessLost = (e: unknown) => e instanceof ApiError && [401,403,404].includes(e.status);

export async function access(scope: Scope, signal: AbortSignal) {
  const {client,project,accountId} = scope;
  await requireActor(client,accountId,signal);
  const [effective,mine] = await Promise.all([
    getEffectivePermissions(client,project.organization_id,{project_id:project.id}),
    client.request<{restricted:boolean}>(projectPath(scope)+"/access/mine",{signal,cache:"no-store"})
  ]);
  signal.throwIfAborted();
  return {
    read: mine.restricted === false && effective.permissions.includes("project.read"),
    edit: mine.restricted === false && project.status === "active" && effective.permissions.includes("project.edit"),
  };
}

export function failure(error: unknown,t:T) {
  if (error instanceof ApiError) {
    if (accessLost(error)) return t("Quyền truy cập đã thay đổi.","Access has changed.");
    if (error.status === 409) return t("Phiên bản đã thay đổi. Kiểm tra bản mới trước khi gửi lại.","The revision changed. Review the latest version before submitting again.");
    if (error.status === 422) return t("Máy chủ từ chối dữ liệu hoặc người nhận.","The server rejected the input or recipient.");
    return t("Yêu cầu thất bại","Request failed")+" (HTTP "+error.status+")";
  }
  return t("Không thể xác minh phản hồi máy chủ.","The server response could not be verified.");
}
