import type {CurrentUser} from "../../../../../packages/client-sdk/src/auth";
import {ApiClient, ApiError} from "../../../../../packages/client-sdk/src/http.ts";

function checkActor(actor: CurrentUser, accountId: string) {
  if (actor.status !== "active" || !accountId || actor.id !== accountId) {
    throw new ApiError(403, new Response(null, {status: 403}));
  }
}

export async function requireActor(client: ApiClient, accountId: string, signal?: AbortSignal) {
  const actor = await client.request<CurrentUser>("/me", {cache: "no-store", signal});
  signal?.throwIfAborted();
  checkActor(actor, accountId);
}

/**
 * Use the Workbench transport for reads. Its generic mutation transport can
 * refresh CSRF and replay a 403 under a newly logged-in account. For these
 * single-consent actions bind a fresh session token, check /me, and send once.
 */
export function actorClient(parent: ApiClient, accountId: string, lifetime: AbortSignal) {
  const prefix = parent.url("/");
  return new ApiClient({baseUrl: prefix, credentials: "same-origin", fetchImpl: async (input, options) => {
    const url = String(input);
    if (!url.startsWith(prefix) || new URL(url, location.origin).origin !== location.origin) {
      throw new Error("INVALID_API_ORIGIN");
    }
    const path = url.slice(prefix.length - 1);
    const signal = options?.signal ? AbortSignal.any([lifetime, options.signal]) : lifetime;
    signal.throwIfAborted();
    const init = {...options, signal, cache: "no-store", redirect: "error"} as const;
    if (["GET", "HEAD"].includes(options?.method ?? "GET")) {
      if (path !== "/me") await requireActor(parent, accountId, signal);
      const response = await parent.requestRaw(path, init);
      if (path === "/me") checkActor(await response.clone().json(), accountId);
      else await requireActor(parent, accountId, signal);
      signal.throwIfAborted();
      return response;
    }
    const {token} = await parent.request<{token: string}>("/auth/csrf", {signal, cache: "no-store"});
    if (typeof token !== "string" || !token) throw new Error("CSRF");
    await requireActor(parent, accountId, signal);
    const headers = new Headers(options?.headers);
    headers.set("x-openvietgis-csrf", token);
    const response = await fetch(url, {...init, headers, mode: "same-origin", credentials: "same-origin"});
    if (!response.ok) throw new ApiError(response.status, response);
    try { await requireActor(parent, accountId, signal); }
    catch {
      // The write reached the server. A lost session after the response must
      // never be reported as a rejected write or cause an automatic retry.
      throw new Error("WRITE_OUTCOME_REQUIRES_RECONCILIATION");
    }
    return response;
  }});
}
