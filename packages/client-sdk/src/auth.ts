import { ApiClient } from "./http";
import type { components } from "./generated/auth-session";

export type IdentityProviderSummary = components["schemas"]["IdentityProviderSummary"];
export type KanidmAuthMethod = components["schemas"]["KanidmAuthMethod"];
export type KanidmAuthKind = components["schemas"]["KanidmAuthKind"];
export type KanidmAuthChallenge = components["schemas"]["KanidmAuthChallenge"];
export type KanidmAuthStart = components["schemas"]["KanidmAuthStart"];
export type KanidmAuthStep = components["schemas"]["KanidmAuthStep"];
export type KanidmAuthReply = components["schemas"]["KanidmAuthReply"];

function kanidmRequest(client: ApiClient, path: string, body?: KanidmAuthStart | KanidmAuthStep, signal?: AbortSignal): Promise<KanidmAuthReply> {
  // First-party credentials may only reach the exact HTTPS application origin.
  // Reject redirect responses so a credential POST cannot be replayed elsewhere.
  const url = new URL(client.url(path), globalThis.location.href);
  if (globalThis.location.protocol !== "https:" || url.origin !== globalThis.location.origin) {
    throw new Error("Native sign-in requires the first-party HTTPS origin");
  }
  return client.request<KanidmAuthReply>(path, {
    method: "POST", credentials: "same-origin", cache: "no-store", redirect: "error",
    referrerPolicy: "no-referrer", headers: {"x-openvietgis-auth": "headless-v1"},
    ...(body === undefined ? {} : {body: JSON.stringify(body)}),
    ...(signal === undefined ? {} : {signal}),
  });
}
export function startKanidmAuthentication(client: ApiClient, body: KanidmAuthStart, signal?: AbortSignal): Promise<KanidmAuthReply> {
  return kanidmRequest(client, "/auth/kanidm/start", body, signal);
}
export function advanceKanidmAuthentication(client: ApiClient, body: KanidmAuthStep, signal?: AbortSignal): Promise<KanidmAuthReply> {
  return kanidmRequest(client, "/auth/kanidm/step", body, signal);
}
export function cancelKanidmAuthentication(client: ApiClient): Promise<KanidmAuthReply> {
  return kanidmRequest(client, "/auth/kanidm/cancel");
}

export interface CurrentUser {
  id: string;
  display_name: string;
  email_snapshot: string | null;
  status: "active" | "disabled";
  identity_provider?: string;
  identity_management?: { profile_url: string; credentials_url: string; logout_url: string };
}

export interface IdentityLink {
  id: string;
  issuer: string;
  subject: string;
  email_snapshot: string | null;
  email_verified: boolean;
}

export function listIdentityProviders(client: ApiClient): Promise<IdentityProviderSummary[]> {
  return client.request<IdentityProviderSummary[]>("/auth/providers");
}

/** How a browser host drives sign-in for a provider listed by `/auth/providers`. */
export type SignInMode = "native" | "framed" | "redirect";

// The contract has no capability flag for the legacy same-origin themed pages
// (framed sign-in and the password action), so that provider id lives only here.
const FRAMED_PROVIDER = "keycloak";

export function signInMode(provider: IdentityProviderSummary): SignInMode {
  // `/auth/kanidm/*` is the only first-party interaction in the contract, and the
  // server answers 410 to a Kanidm redirect sign-in while it advertises `headless`.
  if (provider.id === "kanidm" && provider.headless === true) return "native";
  return provider.id === FRAMED_PROVIDER ? "framed" : "redirect";
}

export type PasswordChange =
  | { mode: "external"; url: string }
  /** `path` is API-relative: pass it through `client.url`. */
  | { mode: "framed"; path: string };

/** Where the signed-in user can change the password; undefined when the provider offers no such action. */
export function passwordChange(user: CurrentUser, providers: readonly IdentityProviderSummary[]): PasswordChange | undefined {
  if (user.identity_management) return { mode: "external", url: user.identity_management.credentials_url };
  // `identity_provider` is optional in the contract; without it, rely on what the server lists.
  const own = user.identity_provider ?? providers.find(p => p.id === FRAMED_PROVIDER)?.id;
  return own === FRAMED_PROVIDER ? { mode: "framed", path: "/auth/login/" + FRAMED_PROVIDER + "?action=password" } : undefined;
}

/** Cached per client for the session; ApiClient refreshes it once on a 403. */
export async function loadCsrfToken(client: ApiClient): Promise<string> {
  const cached = client.getCsrfToken();
  if (cached) return cached;
  const response = await client.request<{ token: string }>("/auth/csrf");
  client.setCsrfToken(response.token);
  return response.token;
}

export function getCurrentUser(client: ApiClient): Promise<CurrentUser> {
  return client.request<CurrentUser>("/me", { cache: "no-store" });
}

export function listIdentityLinks(client: ApiClient): Promise<IdentityLink[]> {
  return client.request<IdentityLink[]>("/me/identity-links");
}

export async function unlinkIdentity(client: ApiClient, identityLinkId: string): Promise<void> {
  await client.request<void>("/me/identity-links", {
    method: "DELETE",
    body: JSON.stringify({ identity_link_id: identityLinkId })
  });
}

export async function logout(client: ApiClient): Promise<void> {
  await client.request<void>("/auth/logout", { method: "POST" });
}

/** Sign out on every device (all browser and native sessions of this user). */
export async function logoutAllSessions(client: ApiClient): Promise<void> {
  await client.request<void>("/auth/logout-all", { method: "POST" });
}
