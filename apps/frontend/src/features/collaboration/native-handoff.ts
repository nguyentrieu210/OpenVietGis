import {desktopAppCallback, grantNativeConsent, nativeConsentProfiles, type NativeConsent, type NativeConsentTarget} from "../../../../web-next/src/native-consent.ts";
import type {ApiClient} from "../../../../../packages/client-sdk/src/http";
import {requireActor} from "./session.ts";

export async function nativeGrantRouteAvailable(target: NativeConsentTarget, signal: AbortSignal, fetcher = fetch) {
  // Axum registers POST only when this host compiles the candidate. HEAD
  // checks registration without issuing a grant or trialling a credential.
  const response = await fetcher(nativeConsentProfiles[target].grant, {method: "HEAD", credentials: "same-origin",
    redirect: "error", mode: "same-origin", cache: "no-store", signal});
  return response.status === 405 && (response.headers.get("allow") ?? "").split(",").some(method => method.trim() === "POST");
}

export async function grantForActor(client: ApiClient, accountId: string, request: NativeConsent, origin: string,
  signal: AbortSignal, fetcher = fetch) {
  const expires = Date.now() + 240000;
  const next = await grantNativeConsent(request.target, origin, request, async (url, init) => {
    if (init?.method === "POST") await requireActor(client, accountId, signal);
    return fetcher(url, {...init, signal, mode: "same-origin"});
  });
  await requireActor(client, accountId, signal);
  if (Date.now() >= expires) throw Error("GRANT_EXPIRED");
  return {url: request.target === "desktop" ? desktopAppCallback(next, origin) : next, expires};
}
