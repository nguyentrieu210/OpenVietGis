// This frontend and its pinned Rauthy 0.38 identity service share an HTTPS origin.
const identity = "/auth/v1";
const callbackPath = "/api/v1/auth/callback/rauthy";
const challengeWorker = "/auth/v1/_app/immutable/workers/pow-BqNzXLEp.js";
export const googleReturnPath = identity + "/providers/callback";
export const googleFlowKey = "ovg_google_flow";

type LinkAccount = {
  subject: string;
  sessionId: string;
  csrf: string;
  email: string;
  provider: string | null;
  accountType: string;
};

type GooglePurpose =
  | {kind: "sign-in"; appState: string}
  | {kind: "link"; providerId: string; subject: string; sessionId: string};

type GoogleTransaction = GooglePurpose & {
  verifier: string;
  token: string;
  csrf: string;
  upstreamState: string;
  channelName: string;
};

export type LoginMfa = {
  csrf: string;
  appState: string;
  passkey: string | null;
  otp: {id: string; kind: "email" | "phone" | "time"; login: string}[];
};

export type SignedInProfile = {id: string; name: string};

export function signedInProfile(value: {id?: unknown; display_name?: unknown; email_snapshot?: unknown}): SignedInProfile {
  if (typeof value?.id !== "string") throw new Error("session");
  const name = [value.display_name, value.email_snapshot].find(
    (item): item is string => typeof item === "string" && !!item
  );
  return {id: value.id, name: name ?? "OpenVietGIS"};
}

async function post(path: string, data: unknown, signal: AbortSignal, csrf?: string) {
  const headers = new Headers();
  if (data !== undefined) headers.set("Content-Type", "application/json");
  if (csrf) headers.set("X-CSRF-TOKEN", csrf);
  return fetch(identity + path, {
    method: "POST", signal, headers, body: JSON.stringify(data),
    credentials: "same-origin", mode: "same-origin", cache: "no-store", redirect: "error"
  });
}

function requireOk(response: Response) {
  if (!response.ok) throw new Error(String(response.status));
}

export async function preparePasswordProof(signal: AbortSignal) {
  return proof(signal);
}

async function proof(signal: AbortSignal) {
  const challenge = await post("/pow", undefined, signal);
  requireOk(challenge);
  const input = await challenge.text();
  signal.throwIfAborted();
  // Use the identity service's own versioned browser worker, once per user submission.
  const worker = new Worker(challengeWorker, {type: "module"});
  let abort: (() => void) | undefined;
  let timer = 0;
  try {
    return await new Promise<string>((resolve, reject) => {
      abort = () => reject(new DOMException("Cancelled", "AbortError"));
      signal.addEventListener("abort", abort, {once: true});
      timer = window.setTimeout(() => reject(new Error("challenge")), 45000);
      worker.onerror = () => reject(new Error("challenge"));
      worker.onmessage = e => typeof e.data === "string" && e.data ? resolve(e.data) : reject(new Error("challenge"));
      worker.postMessage(input);
    });
  } finally {
    worker.terminate();
    clearTimeout(timer);
    if (abort) signal.removeEventListener("abort", abort);
  }
}

export async function sendAccountEmail(email: string, name: string | null, signal: AbortSignal) {
  const common = {email, pow: await proof(signal), redirect_uri: location.origin + "/"};
  const response = name === null
    ? await post("/users/request_reset", common, signal)
    : await post("/users/register", {...common, given_name: name, user_values: {tz: Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC"}}, signal);
  requireOk(response);
}

async function transaction(signal: AbortSignal) {
  // The API owns state, nonce, PKCE and the HttpOnly transaction cookie.
  const page = await fetch("/api/v1/auth/login/rauthy?return_to=%2Fapi%2Fv1%2Fme&prompt=login", {
    signal, cache: "no-store", credentials: "same-origin", mode: "same-origin"
  });
  requireOk(page);
  const url = new URL(page.url);
  const param = url.searchParams;
  if (url.origin !== location.origin || url.pathname !== identity + "/oidc/authorize" ||
      param.get("client_id") !== "openvietgis" || param.get("redirect_uri") !== location.origin + callbackPath ||
      param.get("code_challenge_method") !== "S256" || !param.get("state") || !param.get("nonce") || !param.get("code_challenge"))
    throw new Error("transaction");
  const pageData = new DOMParser().parseFromString(await page.text(), "text/html");
  const csrf = pageData.querySelector<HTMLTemplateElement>("#tpl_csrf_token")?.content.textContent?.trim();
  if (!csrf) throw new Error("transaction");
  return {param, csrf};
}

export async function googleProvider(signal: AbortSignal): Promise<string | null> {
  const response = await fetch(identity + "/providers/minimal", {
    signal, mode: "same-origin", redirect: "error", cache: "no-store"
  });
  requireOk(response);
  const providers: unknown = await response.json();
  if (!Array.isArray(providers)) throw new Error("providers");
  const google = providers.find(provider => typeof provider?.name === "string" &&
    provider.name.trim().toLowerCase() === "google" && !provider.hide_login && typeof provider.id === "string");
  return google?.id || null;
}

export async function signInWithGoogle(providerId: string, popup: Window, channelName: string, signal: AbortSignal) {
  const [{param, csrf}, pow] = await Promise.all([transaction(signal), proof(signal)]);
  const appState = param.get("state");
  if (!appState) throw new Error("transaction");
  await startGoogle("/providers/login", {
    client_id: param.get("client_id"), redirect_uri: param.get("redirect_uri"),
    state: appState, nonce: param.get("nonce"), code_challenge: param.get("code_challenge"),
    code_challenge_method: "S256", scopes: param.get("scope")?.split(" "), provider_id: providerId, pow
  }, {kind: "sign-in", appState}, csrf, popup, channelName, signal);
}

async function accountJson(path: string, signal: AbortSignal) {
  const response = await fetch(path, {
    signal, mode: "same-origin", credentials: "same-origin", cache: "no-store", redirect: "error"
  });
  requireOk(response);
  return response.json();
}

export async function googleLinkAccount(signal: AbortSignal): Promise<LinkAccount> {
  const [session, links] = await Promise.all([
    accountJson(identity + "/oidc/sessioninfo/xsrf", signal),
    accountJson("/api/v1/me/identity-links", signal)
  ]);
  const issuers = [location.origin + identity, location.origin + identity + "/"];
  if (typeof session.user_id !== "string" || !/^[a-zA-Z0-9]{2,64}$/.test(session.user_id) ||
      typeof session.id !== "string" || !session.id || typeof session.csrf_token !== "string" || !session.csrf_token ||
      !Array.isArray(links) || !links.some(link => issuers.includes(link?.issuer) && link.subject === session.user_id))
    throw new Error("google_link_session");
  const user = await accountJson(identity + "/users/" + session.user_id, signal);
  if (user.id !== session.user_id || user.email_verified !== true || typeof user.email !== "string" ||
      typeof user.account_type !== "string")
    throw new Error("google_link_session");
  return {subject: session.user_id, sessionId: session.id, csrf: session.csrf_token,
    email: user.email, provider: typeof user.auth_provider_id === "string" ? user.auth_provider_id : null,
    accountType: user.account_type};
}

export async function linkGoogle(providerId: string, popup: Window, channelName: string, signal: AbortSignal) {
  const account = await googleLinkAccount(signal);
  if (account.provider || !["password", "passkey"].includes(account.accountType))
    throw new Error("google_link_existing");
  await startGoogle(`/providers/${encodeURIComponent(providerId)}/link`, {
    client_id: "openvietgis", redirect_uri: location.origin + "/", provider_id: providerId
  }, {kind: "link", providerId, subject: account.subject, sessionId: account.sessionId},
  account.csrf, popup, channelName, signal, account.email);
}

async function startGoogle(path: string, payload: Record<string, unknown>, purpose: GooglePurpose, csrf: string,
  popup: Window, channelName: string, signal: AbortSignal, email?: string) {
  const base64url = (bytes: Uint8Array) => btoa(String.fromCharCode(...bytes))
    .replaceAll("+", "-").replaceAll("/", "_").replace(/=+$/, "");
  const verifier = base64url(crypto.getRandomValues(new Uint8Array(32)));
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(verifier));
  const grant = await post(path, {...payload,
    pkce_challenge: base64url(new Uint8Array(digest)), pow: payload.pow ?? await proof(signal)
  }, signal, csrf);
  if (grant.status !== 202) throw new Error(String(grant.status));
  const destination = new URL(grant.headers.get("Location") || "", location.origin);
  const upstreamState = destination.searchParams.get("state");
  if (destination.origin !== "https://accounts.google.com" ||
      destination.pathname !== "/o/oauth2/v2/auth" || !upstreamState ||
      destination.searchParams.get("redirect_uri") !== location.origin + googleReturnPath) throw new Error("google_redirect");
  const token = await grant.text();
  if (!token) throw new Error("google_token");
  signal.throwIfAborted();
  if (popup.closed) throw new Error("google_cancelled");
  const flow: GoogleTransaction = {...purpose, verifier, token, upstreamState, csrf, channelName};
  popup.sessionStorage.setItem(googleFlowKey, JSON.stringify(flow));
  if (email) destination.searchParams.set("login_hint", email);
  popup.location.replace(destination.href);
}

export function googleReturnFlow(): GoogleTransaction | null {
  try {
    return JSON.parse(sessionStorage.getItem(googleFlowKey) || "null") as GoogleTransaction | null;
  } catch {
    return null;
  }
}

export async function finishGoogleSignIn(signal: AbortSignal): Promise<LoginMfa | null> {
  const params = new URL(location.href).searchParams;
  const state = params.get("state");
  const code = params.get("code");
  const flow = googleReturnFlow();
  history.replaceState(null, "", googleReturnPath);
  if (!flow || !state || state !== flow.upstreamState) throw new Error("google_expired");

  sessionStorage.removeItem(googleFlowKey);
  if (params.get("error") === "access_denied") throw new Error("google_cancelled");
  if (params.has("error") || !code) throw new Error("google_failed");

  if (flow.kind === "link") {
    const account = await googleLinkAccount(signal);
    if (account.subject !== flow.subject || account.sessionId !== flow.sessionId || account.provider)
      throw new Error("google_link_session");
  }

  const response = await post("/providers/callback", {
    state, code, pkce_verifier: flow.verifier, xsrf_token: flow.token
  }, signal, flow.csrf);
  if (flow.kind === "link") {
    if (response.status !== 204) throw new Error(String(response.status));
    const account = await googleLinkAccount(signal);
    if (account.subject !== flow.subject || account.sessionId !== flow.sessionId ||
        account.provider !== flow.providerId || !["federated_password", "federated_passkey"].includes(account.accountType))
      throw new Error("google_link_unconfirmed");
    return null;
  }
  if (response.status === 202) {
    await completeSignIn(response.headers.get("Location"), flow.appState, signal);
    return null;
  }
  if (response.status !== 200) throw new Error(String(response.status));
  return readLoginMfa(response, flow.appState, flow.csrf);
}

async function readLoginMfa(response: Response, appState: string, csrf: string): Promise<LoginMfa> {
  const methods: {code?: unknown; active_otps?: {otp_id?: unknown; otp_kind?: unknown}[]}[] = await response.json();
  if (!Array.isArray(methods)) throw new Error("additional");
  const passkey = methods.find(method => typeof method?.code === "string" && !method.active_otps)?.code;
  const otp: LoginMfa["otp"] = [];
  for (const method of methods) {
    if (!Array.isArray(method?.active_otps) || typeof method.code !== "string") continue;
    for (const item of method.active_otps) {
      if (typeof item?.otp_id !== "string") continue;
      const kind = item.otp_kind;
      if (kind === "email" || kind === "phone" || kind === "time") {
        otp.push({id: item.otp_id, kind, login: method.code});
      }
    }
  }
  if (typeof passkey !== "string" && !otp.length) throw new Error("additional");
  return {csrf: response.headers.get("X-CSRF-TOKEN") || csrf, appState,
    passkey: typeof passkey === "string" ? passkey : null, otp};
}

export async function finishLoginPasskey(flow: LoginMfa, signal: AbortSignal) {
  if (!flow.passkey) throw new Error("additional");
  const result = await usePasskey({Login: flow.passkey}, flow.csrf, signal);
  await completeSignIn(result.loc, flow.appState, signal);
}

export async function startLoginOtp(method: LoginMfa["otp"][number], flow: LoginMfa, signal: AbortSignal) {
  const response = await post("/users/otp_start", {otp_id: method.id, purpose: {Login: method.login}}, signal, flow.csrf);
  requireOk(response);
  const data = await response.json();
  if (typeof data.code !== "string") throw new Error("additional");
  return data.code as string;
}

export async function finishLoginOtp(attempt: string, otp: string, flow: LoginMfa, signal: AbortSignal) {
  const response = await post("/users/otp_finish", {code: attempt, otp_code: otp}, signal, flow.csrf);
  if (response.status !== 202) throw new Error(String(response.status));
  const data = await response.json();
  await completeSignIn(data.loc, flow.appState, signal);
}

async function usePasskey(purpose: "Discover" | {Login: string}, csrf: string, signal: AbortSignal) {
  if (!window.PublicKeyCredential || !PublicKeyCredential.parseRequestOptionsFromJSON) throw new Error("passkey");
  const start = await post("/users/webauthn_start", {purpose}, signal, csrf);
  requireOk(start);
  const options = await start.json();
  const publicKey = PublicKeyCredential.parseRequestOptionsFromJSON(options.rcr.publicKey);
  const credential = await navigator.credentials.get({publicKey, signal}) as PublicKeyCredential | null;
  if (!credential) throw new Error("passkey");
  const assertion = credential.toJSON();
  const finish = await post("/users/webauthn_finish", {
    code: options.code, data: {id: assertion.id, rawId: assertion.rawId, type: assertion.type,
      response: assertion.response, extensions: credential.getClientExtensionResults()}
  }, signal, csrf);
  if (finish.status !== 202) throw new Error(finish.ok ? "additional" : String(finish.status));
  return finish.json();
}

export async function signIn(email: string, password: string | null, signal: AbortSignal,
  readyProof?: Promise<string | null>): Promise<{mfa: LoginMfa} | {profile: SignedInProfile}> {
  const discoverPasskey = password === null && !email;
  const [{param, csrf}, preparedProof] = await Promise.all([
    transaction(signal), discoverPasskey ? null : readyProof ?? proof(signal)
  ]);
  const appState = param.get("state");
  if (!appState) throw new Error("transaction");
  let resident: string | undefined;
  if (discoverPasskey) {
    const result = await usePasskey("Discover", csrf, signal);
    if (typeof result.resident_key_token !== "string") throw new Error("passkey");
    resident = result.resident_key_token;
  }
  const grant = await post("/oidc/authorize", {
    email: email || undefined, password: password ?? undefined, resident_key_token: resident,
    client_id: param.get("client_id"), redirect_uri: param.get("redirect_uri"), state: param.get("state"),
    nonce: param.get("nonce"), code_challenge: param.get("code_challenge"), code_challenge_method: "S256",
    scopes: param.get("scope")?.split(" "), pow: preparedProof ?? await proof(signal)
  }, signal, csrf);

  if (grant.status === 200) return {mfa: await readLoginMfa(grant, appState, csrf)};
  if (grant.status !== 202) throw new Error(String(grant.status));
  return {profile: await completeSignIn(grant.headers.get("Location"), appState, signal)};
}

async function completeSignIn(destination: string | null, expectedState: string | null, signal: AbortSignal) {
  if (!destination || !expectedState) throw new Error("callback");
  const callback = new URL(destination, location.origin);
  if (callback.origin !== location.origin || callback.pathname !== callbackPath ||
      !callback.searchParams.get("code") || callback.searchParams.get("state") !== expectedState) throw new Error("callback");
  const completed = await fetch(callback, {signal, mode: "same-origin", cache: "no-store"});
  requireOk(completed);
  // Older transactions already in a Google popup may still return to the landing page.
  const me = new URL(completed.url).pathname === "/api/v1/me" ? completed :
    await fetch("/api/v1/me", {signal, cache: "no-store", mode: "same-origin"});
  requireOk(me);
  return signedInProfile(await me.json());
}
