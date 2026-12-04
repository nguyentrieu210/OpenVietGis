import {ApiClient, ApiError} from "../../../packages/client-sdk/src/http";
export {loadCsrfToken} from "../../../packages/client-sdk/src/auth";
export {listMyOrganizations, createOrganization, type MyOrganization} from "../../../packages/client-sdk/src/organizations";
export {listProjects, createProject, type Project} from "../../../packages/client-sdk/src/projects";
export {listSpatialLayers, type SpatialLayer} from "../../../packages/client-sdk/src/spatial";
export {getMap, type ProjectMap} from "../../../packages/client-sdk/src/maps";

export function workspaceClient() {
  return new ApiClient({baseUrl: "/api/v1", credentials: "same-origin",
    fetchImpl: (url, options) => fetch(url, {...options, cache: "no-store"})});
}

export function projectSlug(value: string) {
  const stem = value.normalize("NFD").replace(/[\u0300-\u036f]/g, "").toLowerCase()
    .replace(/đ/g, "d").replace(/[^a-z0-9]+/g, "-").slice(0, 40).replace(/^-+|-+$/g, "");
  return [stem, crypto.randomUUID().slice(0, 6)].filter(Boolean).join("-");
}

export type Translate = (vi: string, en: string) => string;
export function describeError(error: unknown, t: Translate) {
  if (error instanceof ApiError) {
    if (error.status === 401) return t("Phiên đăng nhập đã hết hạn.", "Your session has expired.");
    if (error.status === 403 || error.status === 404) return t("Bạn chưa có quyền truy cập mục này.", "You do not have access to this item.");
    if (error.status === 409) return t("Tên này đã được sử dụng.", "This name is already in use.");
  }
  return t("Không thể kết nối với máy chủ. Hãy thử lại.", "Could not reach the server. Please retry.");
}
