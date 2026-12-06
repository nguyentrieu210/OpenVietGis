// SPEC 085 Part A §3 Desktop/Mobile qualification on the real Rauthy stack of rauthy-trial.mjs.
// A second API process, built with the native candidate features, serves a browser session
// that Rauthy actually issued. Checked for both hosts: PKCE grant/exchange (S256, one-use and
// burned codes), issuer/audience binding, refresh rotation and reuse detection, access expiry,
// idle expiry, revoke by access and by refresh token, cross-tenant negatives, retired-issuer
// fail-closed after a configuration change, and logout everywhere. Synthetic data only.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { createHash, randomBytes, randomUUID } from "node:crypto";
import { writeFileSync } from "node:fs";
import path from "node:path";

const NATIVE = "http://127.0.0.1:8011";
const PUBLIC = "https://gis.native-trial.invalid";
const HOSTS = {
  desktop: { client: "openvietgis-desktop", redirect: `${PUBLIC}/desktop/callback` },
  mobile: { client: "openvietgis-mobile", redirect: `${PUBLIC}/mobile/callback` },
};
const OTHER = { other: { issuer: "https://idm.replacement.invalid/", display_name: "Replacement", client_id: "ovg" } };

const pkce = () => {
  const verifier = randomBytes(48).toString("base64url");
  return { verifier, challenge: createHash("sha256").update(verifier).digest("base64url") };
};

async function call(route, { method = "GET", token, cookie, csrf, body, origin } = {}) {
  const headers = {};
  if (token) headers.authorization = `Bearer ${token}`;
  if (cookie) headers.cookie = cookie;
  if (csrf) headers["x-openvietgis-csrf"] = csrf;
  if (origin) headers.origin = origin;
  if (body !== undefined) headers["content-type"] = "application/json";
  const response = await fetch(`${NATIVE}/api/v1${route}`, { method, headers, body: body === undefined ? undefined : JSON.stringify(body) });
  const text = await response.text();
  let json = null;
  try { json = JSON.parse(text); } catch { /* not JSON */ }
  return { status: response.status, json, text, cacheControl: response.headers.get("cache-control") };
}

/**
 * @param {object} o
 * @param {string} o.binary API built with desktop-auth-candidate and mobile-auth-candidate
 * @param {object} o.env environment of the web API (database, secrets, Rauthy provider)
 * @param {string} o.cookie `name=value` of a browser session Rauthy issued
 * @param {string} o.userId canonical internal user of that session
 * @param {string} o.organization an organization the user owns
 * @param {string} o.foreignOrganization an organization the user is not a member of
 * @param {string} o.foreignOwner its owner (for a synthetic foreign project)
 * @param {(sql: string) => string} o.sql owner SQL on the disposable database
 * @param {(what: string, probe: () => Promise<unknown>, seconds?: number) => Promise<unknown>} o.waitFor
 * @param {string} o.evidence directory for the JSON summary
 */
export async function nativeTrial({ binary, env, cookie, userId, organization, foreignOrganization, foreignOwner, sql, waitFor, evidence }) {
  const checks = [];
  const check = (name, actual, expected, detail = "") => {
    assert.deepEqual(actual, expected, `${name} ${detail}`);
    checks.push(name);
  };
  const start = (providers) => spawn(binary, [], {
    env: { ...env, OPENVIETGIS_BIND_ADDR: "127.0.0.1:8011", OPENVIETGIS_API_PUBLIC_BASE_URL: PUBLIC, OPENVIETGIS_SESSION_COOKIE_SECURE: "true", OPENVIETGIS_OIDC_PROVIDERS: providers },
    stdio: "inherit",
  });
  const ready = () => waitFor("native API", async () => { const r = await fetch(`${NATIVE}/api/v1/health/ready`); assert.equal(r.status, 200); }, 60);
  let api = start(env.OPENVIETGIS_OIDC_PROVIDERS);
  const restart = async (providers) => { api.kill(); await once(api, "exit"); api = start(providers); await ready(); };
  try {
    await ready();
    const csrf = (await call("/auth/csrf", { cookie })).json.token;
    assert.ok(csrf, "CSRF token for the Rauthy session");
    const grant = (host, challenge, extra = {}, token = csrf) => call(`/${host}/auth/grant`, {
      method: "POST", cookie, csrf: token,
      body: { client_id: HOSTS[host].client, redirect_uri: HOSTS[host].redirect, code_challenge: challenge, code_challenge_method: "S256", device_id: randomUUID(), consent: true, ...extra },
    });
    const exchange = (host, code, verifier, options = {}) => call(`/${host}/auth/exchange`, {
      method: "POST", ...options, body: { client_id: HOSTS[host].client, code, redirect_uri: HOSTS[host].redirect, code_verifier: verifier },
    });
    const refresh = (host, token) => call(`/${host}/auth/refresh`, { method: "POST", body: { client_id: HOSTS[host].client, refresh_token: token } });
    const session = (host, token) => call(`/${host}/auth/session`, { token });
    const mint = async (host) => {
      const p = pkce();
      const g = await grant(host, p.challenge);
      assert.equal(g.status, 200, g.text);
      const e = await exchange(host, g.json.code, p.verifier);
      assert.equal(e.status, 200, e.text);
      return e.json;
    };

    for (const host of Object.keys(HOSTS)) {
      const other = host === "desktop" ? "mobile" : "desktop";
      // PKCE grant: CSRF, consent, redirect and method are enforced.
      const p = pkce();
      check(`${host}.grant.csrf`, (await grant(host, p.challenge, {}, "forged")).status, 403);
      check(`${host}.grant.no_consent`, (await grant(host, p.challenge, { consent: false })).status, 403);
      check(`${host}.grant.redirect`, (await grant(host, p.challenge, { redirect_uri: `${PUBLIC}/evil` })).status, 403);
      check(`${host}.grant.plain`, (await grant(host, p.challenge, { code_challenge_method: "plain" })).status, 403);
      // A wrong verifier burns the code; browser-context exchange is refused.
      let g = await grant(host, p.challenge);
      check(`${host}.grant`, [g.status, g.cacheControl], [200, "private, no-store"]);
      check(`${host}.exchange.wrong_verifier`, (await exchange(host, g.json.code, pkce().verifier)).status, 401);
      check(`${host}.exchange.burned`, (await exchange(host, g.json.code, p.verifier)).status, 401);
      g = await grant(host, p.challenge);
      check(`${host}.exchange.browser_origin`, (await exchange(host, g.json.code, p.verifier, { origin: PUBLIC })).status, 401);
      const t1 = (await exchange(host, g.json.code, p.verifier)).json;
      check(`${host}.exchange.replay`, (await exchange(host, g.json.code, p.verifier)).status, 401);
      // Issuer, subject and audience: the canonical internal user, this API, this client.
      const s = await session(host, t1.access_token);
      check(`${host}.session`, [s.status, s.json.sub, s.json.iss], [200, userId, PUBLIC]);
      if (host === "desktop") check("desktop.audience", s.json.aud, HOSTS.desktop.client);
      check(`${host}.audience.cross_host`, (await session(other, t1.access_token)).status, 401);
      check(`${host}.access_not_browser`, (await call("/me", { token: t1.access_token })).status, 401);
      // Refresh rotation; reuse of a rotated refresh token revokes the family.
      const r = await refresh(host, t1.refresh_token);
      check(`${host}.refresh`, r.status, 200, r.text);
      const t2 = r.json;
      check(`${host}.refresh.old_access`, (await session(host, t1.access_token)).status, 401);
      check(`${host}.refresh.new_access`, (await session(host, t2.access_token)).status, 200);
      check(`${host}.refresh.cross_host`, (await refresh(other, t2.refresh_token)).status, 401);
      check(`${host}.refresh.reuse`, (await refresh(host, t1.refresh_token)).status, 401);
      check(`${host}.refresh.reuse_revokes_family`, (await session(host, t2.access_token)).status, 401);
      // Access expiry ends the access token; refresh still works until idle expiry.
      const t3 = await mint(host);
      sql(`UPDATE identity.mobile_sessions SET access_expires_at = now() - interval '1 second' WHERE id = '${t3.session_id}'`);
      check(`${host}.access_expired`, (await session(host, t3.access_token)).status, 401);
      const t4 = (await refresh(host, t3.refresh_token)).json;
      check(`${host}.refresh_after_access_expiry`, (await session(host, t4.access_token)).status, 200);
      sql(`UPDATE identity.mobile_sessions SET idle_expires_at = now() - interval '1 second' WHERE id = '${t4.session_id}'`);
      check(`${host}.idle_expired`, (await refresh(host, t4.refresh_token)).status, 401);
      // Revoke by access token, and by refresh token after the access token expired.
      const t5 = await mint(host);
      const revoked = await call(`/${host}/auth/revoke`, { method: "POST", token: t5.access_token });
      check(`${host}.revoke.access`, [revoked.status, revoked.cacheControl], [200, "private, no-store"]);
      check(`${host}.revoke.access_effect`, (await session(host, t5.access_token)).status, 401);
      const t6 = await mint(host);
      sql(`UPDATE identity.mobile_sessions SET access_expires_at = now() - interval '1 second' WHERE id = '${t6.session_id}'`);
      check(`${host}.revoke.expired_access_refused`, (await call(`/${host}/auth/revoke`, { method: "POST", token: t6.access_token })).status, 401);
      check(`${host}.revoke.refresh`, (await call(`/${host}/auth/revoke`, { method: "POST", body: { client_id: HOSTS[host].client, refresh_token: t6.refresh_token } })).status, 200);
      check(`${host}.revoke.refresh_effect`, (await refresh(host, t6.refresh_token)).status, 401);
    }

    // Cross-tenant: an own project is readable, a foreign one is not distinguishable from absent.
    const created = await call(`/organizations/${organization}/projects`, {
      method: "POST", cookie, csrf, body: { name: "Native trial", slug: `native-${randomUUID().slice(0, 8)}` },
    });
    check("project.create", created.status, 201, created.text);
    const own = { org: organization, project: created.json.id };
    const foreign = { org: foreignOrganization, project: randomUUID() };
    sql(`INSERT INTO workspace.projects (id, organization_id, workspace_id, name, slug, status, created_by_actor_type, created_by_actor_id, created_at, updated_at) VALUES ('${foreign.project}', '${foreign.org}', NULL, 'Foreign', 'foreign-${foreign.project.slice(0, 8)}', 'active', 'human', '${foreignOwner}', now(), now())`);
    const mobile = await mint("mobile");
    const layers = (scope) => call(`/mobile/organizations/${scope.org}/projects/${scope.project}/layers`, { token: mobile.access_token });
    check("mobile.tenant.own", (await layers(own)).status, 200);
    check("mobile.tenant.foreign", (await layers(foreign)).status, 404);
    check("mobile.tenant.mixed", (await layers({ org: own.org, project: foreign.project })).status, 404);
    check("mobile.tenant.unknown", (await layers({ org: randomUUID(), project: randomUUID() })).status, 404);
    const desktop = await mint("desktop");
    const delta = async (scope) => (await call(`/desktop/organizations/${scope.org}/projects/${scope.project}/managed/delta?session_id=${randomUUID()}`, { token: desktop.access_token })).json?.detail;
    // Own project passes the tenant check and stops at the offline enrollment allowlist.
    check("desktop.tenant.own_reaches_enrollment", await delta(own), "desktop enrollment or permission required");
    check("desktop.tenant.foreign", await delta(foreign), "desktop project request rejected");
    check("desktop.tenant.mobile_token", (await call(`/desktop/organizations/${own.org}/projects/${own.project}/managed/delta?session_id=${randomUUID()}`, { token: mobile.access_token })).status, 401);

    // Retired issuer: once Rauthy leaves the configuration, its sessions' tokens fail closed.
    await restart(JSON.stringify(OTHER));
    check("retired.desktop.access", (await session("desktop", desktop.access_token)).status, 401);
    check("retired.mobile.access", (await session("mobile", mobile.access_token)).status, 401);
    check("retired.mobile.refresh", (await refresh("mobile", mobile.refresh_token)).status, 401);
    check("retired.grant", (await grant("mobile", pkce().challenge)).status, 401);
    // Managed (lease-bound) and project routes refuse it as well, before any tenant or enrollment check.
    check("retired.desktop.managed", (await call(`/desktop/organizations/${own.org}/projects/${own.project}/managed/delta?session_id=${randomUUID()}`, { token: desktop.access_token })).status, 401);
    check("retired.mobile.layers", (await layers(own)).status, 401);
    await restart(env.OPENVIETGIS_OIDC_PROVIDERS);
    check("retired.restored_configuration", (await session("desktop", desktop.access_token)).status, 200);

    // Logout everywhere ends the browser session and every native session minted from it.
    const loggedOut = await call("/auth/logout-all", { method: "POST", cookie, csrf });
    check("logout_all", loggedOut.status < 400, true, loggedOut.text);
    check("logout_all.desktop", (await session("desktop", desktop.access_token)).status, 401);
    check("logout_all.mobile", (await session("mobile", mobile.access_token)).status, 401);
    check("logout_all.refresh", (await refresh("mobile", mobile.refresh_token)).status, 401);
    check("logout_all.browser", (await call("/me", { cookie })).status, 401);

    writeFileSync(path.join(evidence, "native.json"), JSON.stringify({ result: "passed", checks }, null, 2));
    console.log(`Native Desktop/Mobile qualification passed: ${checks.length} checks`);
    return checks;
  } finally {
    api.kill();
  }
}
