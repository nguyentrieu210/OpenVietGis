const identityUsers = "/auth/v1/users";
const recoveryPathPattern = /^\/auth\/v1\/users\/([A-Za-z0-9]{2,64})\/reset\/([A-Za-z0-9]{64})$/;

export function recoveryLink(pathname: string) {
  const match = recoveryPathPattern.exec(pathname);
  return match ? {userId: match[1], token: match[2]} : null;
}

type RecoveryLink = NonNullable<ReturnType<typeof recoveryLink>>;

type PasswordPolicy = {
  length_min: number;
  length_max: number;
  include_lower_case?: number;
  include_upper_case?: number;
  include_digits?: number;
  include_special?: number;
};

type RecoverySession = RecoveryLink & {csrf: string; policy: PasswordPolicy};

async function recoveryRequest(path: string, signal: AbortSignal, options?: {
  method: "POST" | "PUT";
  body: unknown;
  csrf: string;
}) {
  const headers = new Headers({Accept: "application/json"});
  if (options) {
    headers.set("Content-Type", "application/json");
    headers.set("X-Pwd-Csrf-Token", options.csrf);
  }
  return fetch(identityUsers + path, {
    signal, headers, method: options?.method, body: options ? JSON.stringify(options.body) : undefined,
    mode: "same-origin", credentials: "same-origin", redirect: "error", cache: "no-store",
    referrerPolicy: "no-referrer"
  });
}

export async function openRecovery(link: RecoveryLink, signal: AbortSignal): Promise<RecoverySession> {
  const response = await recoveryRequest(`/${link.userId}/reset/${link.token}`, signal);
  if (!response.ok) throw new Error(String(response.status));
  const {csrf_token, password_policy} = await response.json();
  if (typeof csrf_token !== "string" || !csrf_token ||
      !Number.isInteger(password_policy?.length_min) || !Number.isInteger(password_policy?.length_max))
    throw new Error("recovery_session");
  return {...link, csrf: csrf_token, policy: password_policy};
}

export async function changePassword(session: RecoverySession, password: string, signal: AbortSignal, mfaCode?: string) {
  const response = await recoveryRequest(`/${session.userId}/reset`, signal, {
    method: "PUT",
    csrf: session.csrf,
    body: {password, magic_link_id: session.token, mfa_code: mfaCode}
  });
  if (response.status === 202) return "saved";
  if (response.status === 400 && !mfaCode) {
    const error = await response.json().catch(() => null);
    if (error?.message === "MFA code is missing") return "passkey_required";
  }
  throw new Error(String(response.status));
}

// Use the authenticator's native JSON conversion and the provider's wire format.
function credentialData(credential: PublicKeyCredential) {
  const {id, rawId, type, response} = credential.toJSON();
  return {id, rawId, type, response, extensions: credential.getClientExtensionResults()};
}

export async function verifyRecoveryPasskey(session: RecoverySession, signal: AbortSignal) {
  const start = await recoveryRequest(`/${session.userId}/webauthn/auth/start`, signal, {
    method: "POST", csrf: session.csrf, body: {purpose: "PasswordReset"}
  });
  if (!start.ok) throw new Error(String(start.status));
  const {rcr, code} = await start.json();
  const publicKey = PublicKeyCredential.parseRequestOptionsFromJSON(rcr.publicKey);
  const credential = await navigator.credentials.get({publicKey, signal}) as PublicKeyCredential | null;
  if (!credential) throw new Error("passkey");
  const finish = await recoveryRequest("/webauthn_finish", signal, {
    method: "POST", csrf: session.csrf, body: {code, data: credentialData(credential)}
  });
  if (finish.status !== 202) throw new Error(String(finish.status));
  const result = await finish.json();
  if (typeof result.code !== "string" || !/^[A-Za-z0-9]{48}$/.test(result.code)) throw new Error("passkey");
  return result.code;
}

export async function createRecoveryPasskey(session: RecoverySession, name: string, signal: AbortSignal) {
  const path = `/${session.userId}/webauthn/register/`;
  const payload = {passkey_name: name, magic_link_id: session.token};
  const start = await recoveryRequest(path + "start", signal, {
    method: "POST", csrf: session.csrf, body: {...payload, allow_rk: true}
  });
  if (!start.ok) throw new Error(String(start.status));
  const options = await start.json();
  // Override only the user-facing name. The server controls the RP ID and challenge.
  const publicKey = PublicKeyCredential.parseCreationOptionsFromJSON({
    ...options.publicKey, rp: {...options.publicKey.rp, name: "OpenVietGIS"}
  });
  const credential = await navigator.credentials.create({publicKey, signal}) as PublicKeyCredential | null;
  if (!credential) throw new Error("passkey");
  const finish = await recoveryRequest(path + "finish", signal, {
    method: "POST", csrf: session.csrf,
    body: {...payload, allow_rk_hint: true, data: credentialData(credential)}
  });
  if (finish.status !== 201) throw new Error(String(finish.status));
}
