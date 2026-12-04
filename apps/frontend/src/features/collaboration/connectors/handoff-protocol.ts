export type QgisHandoffRequest = {port: number; state: string; expires: number};
const key = "ovg-qgis-browser-login-v1";
const lifetime = 5 * 60 * 1000;

export function isCurrentRequest(value: unknown, now = Date.now()): value is QgisHandoffRequest {
  if (!value || typeof value !== "object") return false;
  const {port, state, expires} = value as Partial<QgisHandoffRequest>;
  return typeof port === "number" && Number.isInteger(port) && port >= 1024 && port <= 65535 &&
    typeof state === "string" && /^[A-Za-z0-9_-]{43}$/.test(state) &&
    typeof expires === "number" && Number.isSafeInteger(expires) && now < expires && expires <= now + lifetime;
}

export function parseHandoff(hash: string, now = Date.now()): QgisHandoffRequest | null {
  const params = new URLSearchParams(hash.replace(/^#/, ""));
  const port = params.get("port") ?? "";
  if (params.size !== 2 || !/^\d{4,5}$/.test(port)) return null;
  const value = {port: Number(port), state: params.get("state"), expires: now + lifetime};
  return isCurrentRequest(value, now) ? value : null;
}

export function captureQgisRequest(): QgisHandoffRequest | null {
  if (location.protocol !== "https:" || location.pathname !== "/app" || location.search !== "?qgis_connect=1") return null;
  try {
    if (location.hash) {
      const request = parseHandoff(location.hash);
      history.replaceState(history.state, "", location.pathname + location.search);
      sessionStorage.removeItem(key);
      if (request) sessionStorage.setItem(key, JSON.stringify(request));
      return request;
    }
    const stored: unknown = JSON.parse(sessionStorage.getItem(key) ?? "null");
    if (isCurrentRequest(stored)) return stored;
    sessionStorage.removeItem(key);
  } catch { /* A blocked or malformed tab store cannot resume a handoff. */ }
  return null;
}

export function consumeQgisRequest(expected: QgisHandoffRequest) {
  const actual = captureQgisRequest();
  if (!actual || actual.port !== expected.port || actual.state !== expected.state || actual.expires !== expected.expires) return false;
  sessionStorage.removeItem(key);
  return true;
}

type PairingScope = {organization_id: string; project_id: string; binding_id: string; layer_id: string; external_dataset_ref: string};
export function matchesPairingScope(code: string, scope: PairingScope, origin: string) {
  if (!/^ovg-pair-v1:[A-Za-z0-9_-]+$/.test(code) || code.length > 10000) return false;
  try {
    const bytes = Uint8Array.from(atob(code.slice("ovg-pair-v1:".length).replace(/-/g, "+").replace(/_/g, "/")), ch => ch.charCodeAt(0));
    const payload = JSON.parse(new TextDecoder().decode(bytes));
    return payload.v === 1 && payload.server_url === origin && typeof payload.bearer_token === "string" &&
      payload.bearer_token.length > 0 && Object.entries(scope).every(([k, v]) => payload[k] === v);
  } catch { return false; }
}

// The plugin accepts only a top-level form POST with the HTTPS page's Origin.
export function submitToPlugin(request: QgisHandoffRequest, pairingCode: string) {
  const policy = document.createElement("meta");
  policy.name = "referrer";
  policy.content = "origin";
  const form = document.createElement("form");
  form.method = "POST";
  form.action = "http://127.0.0.1:" + request.port + "/callback";
  for (const [name, value] of Object.entries({state: request.state, pairing_code: pairingCode})) {
    const input = document.createElement("input");
    input.type = "hidden";
    input.name = name;
    input.value = value;
    form.append(input);
  }
  document.head.append(policy);
  document.body.append(form);
  const cleanup = () => {
    window.clearTimeout(timer);
    window.removeEventListener("pagehide", cleanup);
    form.remove();
    policy.remove();
  };
  const timer = window.setTimeout(cleanup, 45000);
  window.addEventListener("pagehide", cleanup, {once:true});
  try { form.submit(); } catch (error) { cleanup(); throw error; }
}
