import {useCallback, useEffect, useRef, useState} from "react";
import {ApiClient, ApiError, projectApiPath} from "../../../../../../packages/client-sdk/src/http";
import {getEffectivePermissions} from "../../../../../../packages/client-sdk/src/organizations";
import {requireActor} from "../session";
import type {WorkbenchFeatureContext} from "../../../feature-panels";

export type ConnectorScope = Pick<WorkbenchFeatureContext, "client" | "accountId" | "project" | "lang">;
export type T = (vi: string, en: string) => string;
export const translate = (lang: "vi" | "en"): T => (vi, en) => lang === "vi" ? vi : en;
export const scopeKey = ({accountId, project}: ConnectorScope) => JSON.stringify([accountId, project.organization_id, project.id]);

// Older SDK methods take an ApiClient but no signal. Forward their calls through the host client.
function requestClient(client: ApiClient, signal: AbortSignal): ApiClient {
  return Object.assign(Object.create(client) as ApiClient, {
    request: <V,>(path: string, init?: RequestInit) => client.request<V>(path, {...init, signal}),
    requestRaw: (path: string, init?: RequestInit) => client.requestRaw(path, {...init, signal})
  });
}

export function useConnectorRequest(client: ApiClient, accountId: string, lang: "vi" | "en") {
  const current = useRef<AbortController | null>(null);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");
  const cancel = useCallback(() => { current.current?.abort(); current.current = null; }, []);
  useEffect(() => cancel, [cancel, client, accountId]);
  const run = useCallback(async (action: (api: ApiClient, signal: AbortSignal) => Promise<void>) => {
    cancel();
    const controller = new AbortController();
    current.current = controller;
    const {signal} = controller;
    const t = translate(lang);
    setError("");
    setPending(true);
    try {
      const api = requestClient(client, signal);
      await requireActor(api, accountId, signal);
      signal.throwIfAborted();
      await action(api, signal);
    } catch (e) {
      if (!signal.aborted) setError(e instanceof ApiError
        ? t("Yêu cầu bị từ chối hoặc nguồn chưa khả dụng", "Request denied or source unavailable") + " (HTTP " + e.status + ")."
        : e instanceof Error && e.name === "ConnectorNotice" ? e.message :
          t("Chưa xác nhận được kết quả. Tải lại dữ liệu trước khi thử lại.", "Outcome unconfirmed. Reload current records before retrying."));
    } finally {
      if (current.current === controller) { current.current = null; setPending(false); }
    }
  }, [client, accountId, lang, cancel]);
  return {run, pending, error, cancel};
}

export function notice(message: string): never {
  const error = new Error(message);
  error.name = "ConnectorNotice";
  throw error;
}

export async function permissions(api: ApiClient, project: ConnectorScope["project"]) {
  const [effective, access] = await Promise.all([
    getEffectivePermissions(api, project.organization_id, {project_id: project.id}),
    api.request<{restricted: boolean}>(projectApiPath(project.organization_id, project.id) + "/access/mine")
  ]);
  const active = project.status === "active" && access.restricted === false;
  return {edit: active && effective.permissions.includes("project.edit"), manage: active && effective.permissions.includes("project.manage")};
}
