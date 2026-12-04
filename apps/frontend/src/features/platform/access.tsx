import {useCallback, useEffect, useLayoutEffect, useRef, useState, type ReactNode} from "react";
import type {WorkbenchFeatureContext} from "../../feature-panels";
import {getCurrentUser} from "../../../../../packages/client-sdk/src/auth";
import {projectAccessFlight, invalidateProjectAccess} from "../../../../web-next/src/project-access-flight";
import {subscribeProjectAccessInvalidation} from "../../../../web-next/src/project-access-sync";
import {desktopEntry} from "../../../../web-next/src/entry-route";
import {projectRights} from "./policy";

export type Context = WorkbenchFeatureContext;
export const label = (c: Pick<Context,"lang">, vi: string, en: string) => c.lang === "vi" ? vi : en;
export const scopeKey = (c: Context) => JSON.stringify([c.accountId, c.project.organization_id, c.project.id]);
// Protected children are keyed by account, organization and project. Check again
// after asynchronous preflight and immediately before a mutation or file handoff.
export function useScopeGuard() {
  const mounted = useRef(false);
  useLayoutEffect(() => {mounted.current = true; return () => {mounted.current = false;};}, []);
  return useCallback(() => {if (!mounted.current) throw Error("Workspace changed");}, []);
}
export async function readRights({client, project, accountId}: Context) {
  const org = project.organization_id, pid = project.id;
  const [{permissions, access}, account] = await Promise.all([
    projectAccessFlight(client, {account:accountId,org,project:pid}), getCurrentUser(client)
  ]);
  return account.id === accountId && account.status === "active" ? projectRights(permissions.permissions, access.restricted) : null;
}

export function useResult<T>(load: () => Promise<T>, revalidate = false) {
  const [generation, setGeneration] = useState(0);
  const [result, setResult] = useState<{load: typeof load; generation: number; value?: T; error?: string}>();
  const refresh = useCallback(() => setGeneration(n => n + 1), []);
  useEffect(() => {
    let active = true, ticket = 0;
    function read() {
      const issued = ++ticket;
      load().then(value => {if (active && ticket === issued) setResult({load, generation, value});})
        .catch((error: unknown) => {if (active && ticket === issued) setResult({load, generation, error:error instanceof Error ? error.message : "API"});});
    }
    read();
    if (revalidate) window.addEventListener("focus",read);
    const timer = revalidate ? window.setInterval(read,30000) : undefined;
    return () => {active = false; clearInterval(timer); window.removeEventListener("focus",read);};
  }, [load, generation, revalidate]);
  const current = result?.load === load && result.generation === generation ? result : undefined;
  return {value:current?.value, error:current?.error, refresh};
}

function AccessCheck({context, children}: {context: Context; children:(rights:Set<string>) => ReactNode}) {
  const {client, project, lang} = context;
  const load = useCallback(() => readRights(context), [client, project.organization_id, project.id, context.accountId]);
  const [rights, setRights] = useState<Set<string> | null>();
  const [attempt, retry] = useState(0);
  useEffect(() => {
    let active = true, generation = 0;
    function check() {
      const ticket = ++generation;
      void load().then(next => {if (active && ticket === generation) setRights(next);})
        .catch(() => {if (active && ticket === generation) setRights(null);});
    }
    check();
    window.addEventListener("focus", check);
    const unsubscribe = subscribeProjectAccessInvalidation(scope => {
      if (scope.account !== context.accountId || scope.org !== project.organization_id || scope.project !== project.id) return;
      invalidateProjectAccess(client); setRights(undefined); check();
    });
    const timer = window.setInterval(check, 30000);
    return () => {active = false; unsubscribe(); clearInterval(timer); window.removeEventListener("focus", check);};
  }, [load, attempt]);
  if (rights === undefined) return <p role="status">{lang === "vi" ? "Đang kiểm tra quyền…" : "Checking access…"}</p>;
  if (!rights) return <p role="status">{label(context, "Cần xác minh quyền đọc toàn dự án.", "Verified unrestricted project access is required.")} <button onClick={() => retry(n => n + 1)}>{label(context, "Kiểm tra lại", "Check again")}</button></p>;
  return <>{children(rights)}</>;
}

export function ProjectAccess({context, children}: {context:Context; children:(rights:Set<string>) => ReactNode}) {
  if (desktopEntry(new URL(location.href))) return <p>{label(context, "Công cụ này cần phiên Web của dự án.", "This tool requires a hosted Web project session.")}</p>;
  return <AccessCheck key={scopeKey(context)} context={context}>{children}</AccessCheck>;
}
