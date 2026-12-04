import {useCallback, useEffect, useRef, useState} from "react";
import {getEffectivePermissions} from "../../../../../../packages/client-sdk/src/organizations";
import {ApiError} from "../../../../../../packages/client-sdk/src/http";
import {loadCsrfToken} from "../../../project-data";
import type {WorkbenchFeatureContext} from "../../../feature-panels";

export type Scope = Pick<WorkbenchFeatureContext, "client" | "project" | "accountId" | "lang">;
export type Authority = {organization: string[]; project: string[]};
export const panelKey = (s: Scope) => JSON.stringify([s.accountId, s.project.organization_id, s.project.id, s.project.status]);
export const translate = (lang: Scope["lang"]) => (vi: string, en: string) => lang === "vi" ? vi : en;

async function authority(s: Scope, signal: AbortSignal): Promise<Authority> {
  signal.throwIfAborted();
  const org = s.project.organization_id;
  const [organization, project] = await Promise.all([
    getEffectivePermissions(s.client, org),
    getEffectivePermissions(s.client, org, {project_id: s.project.id,
      ...(s.project.workspace_id ? {workspace_id:s.project.workspace_id} : {})})
  ]);
  signal.throwIfAborted();
  if (!project.permissions.includes("project.read")) throw Error("PROJECT_ACCESS_DENIED");
  return {organization: organization.permissions, project: project.permissions};
}

async function message(error: unknown, s: Scope, write: boolean) {
  const t = translate(s.lang);
  if (error instanceof ApiError) {
    const {code} = await error.readPayload();
    const reason = write && error.status >= 500 ? t("Hãy tải lại biên nhận trước khi gửi tiếp.", "Reload the authoritative record before resubmission.") :
      error.status === 409 ? t("Dữ liệu đã thay đổi. Tải lại để đối chiếu.", "Data changed. Reload to compare.") :
      t("Kiểm tra phiên, quyền và dữ liệu hiện hành.", "Check session, access and current data.");
    return [`HTTP ${error.status}`, code, reason].filter(Boolean).join(" · ");
  }
  return write ? t("Chưa xác nhận kết quả. Tải lại và đối chiếu trước khi gửi tiếp.", "Outcome unconfirmed. Reload and reconcile before submitting again.")
    : t("Không xác minh được tài khoản, quyền hoặc dữ liệu.", "Could not verify the account, permissions or data.");
}

// Key the parent by actor/tenant/project (and by layer when its snapshot is used).
// A stale async SDK response may finish after unmount but cannot update this panel.
export function useTeamData<T>(s: Scope, read: (auth: Authority, signal: AbortSignal) => Promise<T>) {
  const {client, accountId, project, lang} = s;
  const [data, setData] = useState<{auth: Authority; value: T} | null>(null);
  const [error, setError] = useState("");
  const [receipt, setReceipt] = useState("");
  const [busy, setBusy] = useState(false);
  const flight = useRef<AbortController | null>(null);
  const load = useCallback(async (gate: AbortController) => {
    const auth = await authority({client, accountId, project, lang}, gate.signal);
    const value = await read(auth, gate.signal);
    gate.signal.throwIfAborted();
    setData({auth, value});
  }, [client, accountId, project, lang, read]);

  const refresh = useCallback(async () => {
    if (flight.current) return;
    const gate = new AbortController();
    flight.current = gate;
    setBusy(true);
    setError("");
    try { await load(gate); }
    catch (e) {
      const text = await message(e, {client, accountId, project, lang}, false);
      if (!gate.signal.aborted) {setData(null); setReceipt(""); setError(text);}
    } finally {
      if (flight.current === gate) {flight.current = null; setBusy(false);}
    }
  }, [client, accountId, project, lang, load]);

  useEffect(() => {
    void refresh();
    const focus = () => {void refresh();};
    window.addEventListener("focus", focus);
    return () => {
      window.removeEventListener("focus", focus);
      flight.current?.abort();
      flight.current = null;
    };
  }, [refresh]);

  async function act(allowed: (a: Authority) => boolean, submit: (token: string, signal: AbortSignal) => Promise<string>) {
    if (flight.current || !data || !allowed(data.auth) || project.status !== "active") return;
    const gate = new AbortController();
    flight.current = gate;
    setBusy(true);
    setError("");
    setReceipt("");
    try {
      const fresh = await authority(s, gate.signal);
      if (!allowed(fresh)) throw Error("AUTHORITY_CHANGED");
      const token = await loadCsrfToken(client);
      gate.signal.throwIfAborted();
      const result = await submit(token, gate.signal);
      gate.signal.throwIfAborted();
      setReceipt(result);
      await load(gate);
    } catch (e) {
      const text = await message(e, s, true);
      if (!gate.signal.aborted) {setData(null); setError(text);}
    } finally {
      if (flight.current === gate) {flight.current = null; setBusy(false);}
    }
  }
  return {data, error, receipt, busy, refresh, act};
}
