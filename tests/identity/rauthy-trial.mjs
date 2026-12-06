// SPEC 085 Part A §2 rehearsal on a disposable stack: legacy-issuer accounts are linked to a
// real Rauthy, users sign in through its hosted page, then the migration is rolled back.
// Synthetic data only. Run through `ovg-ops run-with-test-database` after
// `cargo build -p openvietgis-api-rust`; needs docker and openssl.
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { randomBytes, randomUUID } from "node:crypto";
import { chmodSync, copyFileSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { request as httpsRequest } from "node:https";
import { tmpdir } from "node:os";
import path from "node:path";
import { chromium } from "@playwright/test";
import { nativeTrial } from "./native-trial.mjs";

assert.equal(process.env.OPENVIETGIS_ENVIRONMENT, "test", "never run against a live environment");
const API = "http://127.0.0.1:8010";
const ISSUER = "https://localhost:18443/auth/v1/";
const LEGACY = "https://legacy.invalid/realms/openvietgis";
const work = mkdtempSync(path.join(tmpdir(), "ovg-rauthy-trial-"));
const evidence = path.resolve("dist/rauthy-trial");
mkdirSync(evidence, { recursive: true });
const secret = (bytes = 32) => randomBytes(bytes).toString("hex");
const password = () => `Aa1!${secret(16)}`;
const dir = (name) => { const p = path.join(work, name); mkdirSync(p, { recursive: true }); return p; };
const compose = ["compose", "-f", "infra/dev/compose.yaml", "-f", "infra/dev/compose.rauthy.yaml"];
const timings = {};
const timed = async (name, fn) => { const start = performance.now(); const out = await fn(); timings[name] = Math.round(performance.now() - start); return out; };

// --- Rauthy material: private CA, empty data directory, runtime-only secrets and users.
const tls = dir("tls"), data = dir("data"), bootstrap = dir("bootstrap");
const openssl = (...args) => execFileSync("openssl", args, { cwd: tls, stdio: ["ignore", "ignore", "inherit"] });
openssl("req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2", "-subj", "/CN=OVG trial CA", "-keyout", "ca.key", "-out", "ca.pem",
  "-addext", "basicConstraints=critical,CA:TRUE", "-addext", "keyUsage=critical,keyCertSign");
openssl("req", "-newkey", "rsa:2048", "-nodes", "-subj", "/CN=localhost", "-keyout", "tls.key", "-out", "leaf.csr");
writeFileSync(path.join(tls, "leaf.ext"), "subjectAltName=DNS:localhost,IP:127.0.0.1\nbasicConstraints=CA:FALSE\nextendedKeyUsage=serverAuth\n");
openssl("x509", "-req", "-in", "leaf.csr", "-CA", "ca.pem", "-CAkey", "ca.key", "-CAcreateserial", "-days", "2", "-extfile", "leaf.ext", "-out", "leaf.pem");
writeFileSync(path.join(tls, "tls.crt"), readFileSync(path.join(tls, "leaf.pem"), "utf8") + readFileSync(path.join(tls, "ca.pem"), "utf8"));
const ca = path.join(tls, "ca.pem");

const people = ["alice", "bob", "carol"].map((name, index) => ({
  name, rauthyId: `ovgtrial${name}`.padEnd(24, String(index)).slice(0, 24), email: `${name}@trial.invalid`,
  password: password(), legacySubject: `legacy-${name}`, userId: randomUUID(),
}));
const [alice, bob, carol] = people;
writeFileSync(path.join(bootstrap, "users.json"), JSON.stringify(people.map((p) => ({
  id: p.rauthyId, email: p.email, given_name: p.name, password: { Plain: p.password }, roles: ["user"], enabled: true, email_verified: true,
}))));
const clientSecret = secret(32);
const clients = JSON.parse(readFileSync("infra/dev/rauthy/bootstrap/clients.json", "utf8"));
clients[0].secret = { Plain: clientSecret };
writeFileSync(path.join(bootstrap, "clients.json"), JSON.stringify(clients));
const envFile = path.join(work, "rauthy.env");
writeFileSync(envFile, [`ENC_KEYS=trial1/${randomBytes(32).toString("base64")}`, "ENC_KEY_ACTIVE=trial1",
  `HQL_SECRET_RAFT=${secret()}`, `HQL_SECRET_API=${secret()}`, ""].join("\n"));
const config = path.join(work, "config.toml");
copyFileSync("infra/dev/rauthy/config.toml", config);
// The container runs as UID 10001; everything here is disposable.
for (const p of [work, tls, data, bootstrap]) chmodSync(p, 0o777);
for (const p of [config, ca, path.join(tls, "tls.crt"), path.join(tls, "tls.key"), path.join(bootstrap, "users.json"), path.join(bootstrap, "clients.json")]) chmodSync(p, 0o644);

const dockerEnv = { ...process.env, OVG_RAUTHY_ENV_FILE: envFile, OVG_RAUTHY_CONFIG_FILE: config, OVG_RAUTHY_BOOTSTRAP_DIR: bootstrap, OVG_RAUTHY_038_DATA_DIR: data, OVG_RAUTHY_TLS_DIR: tls };
const docker = (...args) => execFileSync("docker", [...compose, ...args], { env: dockerEnv, encoding: "utf8", maxBuffer: 1 << 26 });
const sql = (statement) => execFileSync("docker", [...compose, "exec", "-T", "postgres-test", "psql", "-v", "ON_ERROR_STOP=1", "-U", "openvietgis", "-d", "openvietgis_test", "-tAc", statement], { env: dockerEnv, encoding: "utf8" }).trim();

const discovery = () => new Promise((resolve, reject) => {
  httpsRequest(`${ISSUER}.well-known/openid-configuration`, { ca: readFileSync(ca) }, (response) => {
    let body = ""; response.on("data", (c) => (body += c)); response.on("end", () => (response.statusCode === 200 ? resolve(JSON.parse(body)) : reject(new Error(`discovery ${response.statusCode}`))));
  }).on("error", reject).end();
});
const waitFor = async (what, probe, seconds = 120) => {
  const deadline = Date.now() + seconds * 1000;
  for (;;) {
    try { return await probe(); } catch (error) { if (Date.now() > deadline) throw new Error(`${what} not ready: ${error.message}`); }
    await new Promise((r) => setTimeout(r, 1000));
  }
};

const runtimeUrl = process.env.OPENVIETGIS_RUNTIME_DATABASE_URL.replace("postgresql+psycopg://", "postgresql://");
const apiBinary = path.resolve("target/debug/openvietgis-api-rust");
const apiEnv = {
  ...process.env, OPENVIETGIS_BIND_ADDR: "127.0.0.1:8010", OPENVIETGIS_DATABASE_URL: runtimeUrl, OPENVIETGIS_ARTIFACT_STORE_DIR: dir("artifacts"),
  OPENVIETGIS_API_PUBLIC_BASE_URL: API, OPENVIETGIS_WEB_BASE_URL: API, OPENVIETGIS_SESSION_COOKIE_SECURE: "false",
  OPENVIETGIS_APPLICATION_SESSION_SECRET: secret(), OPENVIETGIS_CSRF_SECRET: secret(),
  OPENVIETGIS_OIDC_PROVIDERS: JSON.stringify({ rauthy: { issuer: ISSUER, display_name: "Rauthy", client_id: "openvietgis", client_secret: clientSecret, development_loopback_ca_file: ca, require_existing_link: true } }),
};
const cli = (...args) => JSON.parse(execFileSync(apiBinary, args, { env: apiEnv, encoding: "utf8" }));

let api, browser;
try {
  await timed("rauthy_start_ms", async () => { docker("up", "-d", "rauthy-mail", "rauthy"); await waitFor("Rauthy", discovery, 180); });

  // --- Accounts that exist today only under the legacy issuer.
  const organization = randomUUID();
  for (const p of people) {
    sql(`INSERT INTO identity.users (id, display_name, status, created_at, updated_at) VALUES ('${p.userId}', 'Trial ${p.name}', 'active', now(), now())`);
    sql(`INSERT INTO identity.identity_links (id, user_id, issuer, subject, email_verified, created_at) VALUES ('${randomUUID()}', '${p.userId}', '${LEGACY}', '${p.legacySubject}', false, now())`);
  }
  sql(`INSERT INTO org.organizations (id, name, slug, status, created_by_actor_type, created_by_actor_id, created_at, updated_at) VALUES ('${organization}', 'Trial org', 'trial-${organization.slice(0, 8)}', 'active', 'human', '${alice.userId}', now(), now())`);
  sql(`INSERT INTO org.organization_memberships (id, organization_id, user_id, role, status, created_at, activated_at) VALUES ('${randomUUID()}', '${organization}', '${alice.userId}', 'owner', 'active', now(), now())`);
  const userCount = () => Number(sql("SELECT count(*) FROM identity.users"));
  const before = userCount();

  api = spawn(apiBinary, [], { env: apiEnv, stdio: "inherit" });
  await waitFor("API", async () => { const r = await fetch(`${API}/api/v1/health/ready`); assert.equal(r.status, 200); }, 60);
  browser = await chromium.launch();

  // Signs in on Rauthy's hosted page; resolves with the API's callback status and the session.
  async function signIn(person) {
    const context = await browser.newContext({ ignoreHTTPSErrors: true });
    const page = await context.newPage();
    try {
      const callback = page.waitForResponse((r) => r.url().startsWith(`${API}/api/v1/auth/callback/rauthy`), { timeout: 60_000 });
      await page.goto(`${API}/api/v1/auth/login/rauthy?return_to=/`);
      const email = page.locator('input[type="email"], input[name="email"]').first();
      await email.fill(person.email);
      const secretField = page.locator('input[type="password"]').first();
      if (!(await secretField.isVisible())) await email.press("Enter");
      await secretField.fill(person.password);
      await secretField.press("Enter");
      const response = await callback;
      const status = response.status();
      const body = status >= 400 ? await response.text() : "";
      return { context, status, body };
    } catch (error) {
      await page.screenshot({ path: path.join(evidence, `${person.name}-failure.png`), fullPage: true }).catch(() => {});
      writeFileSync(path.join(evidence, `${person.name}-failure.html`), await page.content().catch(() => ""));
      throw error;
    }
  }
  const me = async (context) => { const r = await context.request.get(`${API}/api/v1/me`); return { status: r.status(), body: r.ok() ? await r.json() : null }; };

  // 1. Before migration an unlinked subject is refused and creates nothing.
  const early = await signIn(alice);
  assert.equal(early.status, 400, early.body);
  assert.match(early.body, /not linked to an existing account/);
  assert.equal(userCount(), before, "refused sign-in must not create a user");

  // 2. Dry run, then apply the reviewed digest. Carol is deliberately left unmapped.
  const mapping = path.join(work, "mapping.json");
  writeFileSync(mapping, JSON.stringify({ source_issuer: LEGACY, target_issuer: ISSUER, mappings: [alice, bob].map((p) => ({ source_subject: p.legacySubject, target_subject: p.rauthyId })) }));
  const plan = await timed("plan_ms", async () => cli("--identity-migration", "plan", mapping));
  assert.equal(plan.counts.to_link, 2, JSON.stringify(plan));
  assert.equal(plan.counts.blocking_findings, 0, JSON.stringify(plan.findings));
  const receipt = await timed("apply_ms", async () => cli("--identity-migration", "apply", mapping, bob.userId, plan.plan_digest));
  writeFileSync(path.join(evidence, "plan.json"), JSON.stringify(plan, null, 2));
  writeFileSync(path.join(evidence, "receipt.json"), JSON.stringify(receipt, null, 2));
  assert.equal(userCount(), before, "migration must not create users");

  // 3. The same internal user and memberships through the new issuer.
  const signedIn = await timed("sign_in_ms", () => signIn(alice));
  assert.ok(signedIn.status < 400, signedIn.body);
  const profile = await me(signedIn.context);
  assert.equal(profile.status, 200);
  assert.equal(profile.body.id, alice.userId, "internal user ID must be preserved");
  const organizations = await (await signedIn.context.request.get(`${API}/api/v1/me/organizations`)).json();
  assert.ok(JSON.stringify(organizations).includes(organization), "membership must be preserved");
  const unmapped = await signIn(carol);
  assert.equal(unmapped.status, 400, "unmapped account stays refused");

  // 4. Operator suspension ends the session and blocks sign-in; restore re-enables it.
  cli("--identity-account", "suspend", alice.userId, bob.userId);
  assert.equal((await me(signedIn.context)).status, 401, "suspension must end the session");
  assert.ok((await signIn(alice)).status >= 400, "suspended account must not sign in");
  cli("--identity-account", "restore", alice.userId, bob.userId);
  const restored = await signIn(alice);
  assert.ok(restored.status < 400, restored.body);

  // 4b. Desktop/Mobile on a browser session Rauthy really issued (bob, so alice's session
  // stays for the rollback check). Needs the API built with the native candidate features.
  let nativeChecks = null;
  if (process.env.OVG_NATIVE_API_BINARY) {
    const bobOrganization = randomUUID();
    sql(`INSERT INTO org.organizations (id, name, slug, status, created_by_actor_type, created_by_actor_id, created_at, updated_at) VALUES ('${bobOrganization}', 'Native org', 'native-${bobOrganization.slice(0, 8)}', 'active', 'human', '${bob.userId}', now(), now())`);
    sql(`INSERT INTO org.organization_memberships (id, organization_id, user_id, role, status, created_at, activated_at) VALUES ('${randomUUID()}', '${bobOrganization}', '${bob.userId}', 'owner', 'active', now(), now())`);
    const bobSession = await signIn(bob);
    assert.ok(bobSession.status < 400, bobSession.body);
    const cookie = (await bobSession.context.cookies()).find((c) => c.name === "ovg_session");
    assert.ok(cookie, "Rauthy sign-in sets the session cookie");
    nativeChecks = await timed("native_ms", () => nativeTrial({
      binary: path.resolve(process.env.OVG_NATIVE_API_BINARY), env: apiEnv, cookie: `${cookie.name}=${cookie.value}`,
      userId: bob.userId, organization: bobOrganization, foreignOrganization: organization, foreignOwner: alice.userId,
      sql, waitFor, evidence,
    }));
  }

  // 5. Rollback removes only the migrated links and ends sessions issued through them.
  const receiptFile = path.join(work, "receipt.json");
  writeFileSync(receiptFile, JSON.stringify(receipt));
  const report = await timed("rollback_ms", async () => cli("--identity-migration", "rollback", receiptFile, bob.userId));
  writeFileSync(path.join(evidence, "rollback.json"), JSON.stringify(report, null, 2));
  assert.equal((await me(restored.context)).status, 401, "rollback must end the migrated session");
  assert.equal((await signIn(alice)).status, 400, "rolled-back subject must be refused again");
  assert.equal(Number(sql(`SELECT count(*) FROM identity.identity_links WHERE issuer = '${LEGACY}'`)), 3, "legacy links stay");
  assert.equal(userCount(), before);

  writeFileSync(path.join(evidence, "summary.json"), JSON.stringify({ result: "passed", commit: process.env.GITHUB_SHA ?? null, timings, native_checks: nativeChecks?.length ?? null }, null, 2));
  console.log("Rauthy migration rehearsal passed", timings);
} catch (error) {
  try { writeFileSync(path.join(evidence, "rauthy.log"), docker("logs", "--no-color", "--tail", "200", "rauthy")); } catch { /* container never started */ }
  throw error;
} finally {
  await browser?.close();
  api?.kill();
  try { docker("rm", "-sf", "rauthy", "rauthy-mail"); } catch { /* nothing to remove */ }
}
