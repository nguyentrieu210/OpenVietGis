// SPEC 103 FR-007: Cloud Drive upload and raster publication in a real browser on a disposable
// stack: PostGIS test database, job-local SeaweedFS (synthetic keys), loopback API with the
// raster worker beside it, and the built Web app behind `vite preview` and its /api proxy.
// Run from the repository root through `ovg-ops run-with-test-database` after building the API,
// `ovg-raster-worker` and the Web app (see .github/workflows/rauthy-migration-trial.yml).
// Evidence holds statuses, sizes and timings only: never cookies, keys, object keys or signed URLs.
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { createHash, randomBytes, randomUUID } from "node:crypto";
import { closeSync, existsSync, mkdirSync, mkdtempSync, openSync, readFileSync, readSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { chromium, expect } from "@playwright/test";

const env = process.env;
assert.equal(env.OPENVIETGIS_ENVIRONMENT, "test", "never run against a live environment");
const API = "http://127.0.0.1:8011";
const WEB = env.OVG_CLOUD_WEB_ORIGIN ?? "http://127.0.0.1:4198";
const S3 = new URL(env.OPENVIETGIS_OBJECT_STORE_ENDPOINT ?? "http://invalid");
const BUCKET = env.OPENVIETGIS_OBJECT_STORE_BUCKET ?? "";
// Job-local fixtures only: never a managed provider or a shared QA endpoint.
assert.ok(S3.protocol === "http:" && S3.hostname === "127.0.0.1" && new URL(WEB).hostname === "127.0.0.1", "loopback fixtures only");
assert.match(BUCKET, /^[a-z0-9-]{3,63}$/);
const keys = JSON.parse(readFileSync(env.OVG_S3_QA_KEYS ?? "", "utf8"));
const MiB = 1024 * 1024;
const fixtures = { small: env.OVG_CLOUD_SMALL ?? "", large: env.OVG_CLOUD_LARGE ?? "" };
assert.ok(statSync(fixtures.small).size < 64 * MiB, "small fixture takes the staged path");
assert.ok(statSync(fixtures.large).size > 64 * MiB, "large fixture takes the brokered path");
const apiBinary = path.resolve("target/debug/openvietgis-api-rust");
assert.ok(existsSync(path.join(path.dirname(apiBinary), "ovg-raster-worker")), "the API finds its worker beside it");

const evidenceDir = path.resolve("dist/cloud-smoke");
mkdirSync(evidenceDir, { recursive: true });
const evidence = { spec: "SPEC 103 FR-007", sha: env.GITHUB_SHA ?? null, web: "vite preview of the built app, /api proxied to the loopback API", ok: false, reached: [] };
// How far the real path got, so a failing provider step is reported as such rather than as a timeout.
const reach = (step) => { evidence.reached.push(step); console.log(`cloud smoke: ${step}`); };
const work = mkdtempSync(path.join(tmpdir(), "ovg-cloud-smoke-"));
const sql = (statement) => execFileSync("docker", ["compose", "-f", "infra/dev/compose.yaml", "exec", "-T", "postgres-test",
  "psql", "-v", "ON_ERROR_STOP=1", "-U", "openvietgis", "-d", "openvietgis_test", "-tAc", statement], { encoding: "utf8" }).trim();
const q = (value) => `'${String(value).replaceAll("'", "''")}'`;
const since = (start) => Math.round(performance.now() - start);
const waitFor = async (what, probe, seconds) => {
  const deadline = Date.now() + seconds * 1000;
  for (;;) {
    try { return await probe(); } catch (error) { if (Date.now() > deadline) throw new Error(`${what} not ready: ${error.message}`); }
    await new Promise((r) => setTimeout(r, 1000));
  }
};

// --- Seed: an editor (project grant) in one organization with a Cloud quota, an outsider owning
// another organization. Fresh IDs, so earlier suites in the same database do not interfere.
const actor = (role) => {
  const secret = `ovg_s_${randomBytes(32).toString("base64url")}`;
  const session = randomUUID();
  return { role, id: randomUUID(), link: randomUUID(), session, digest: createHash("sha256").update(secret).digest("hex"),
    cookie: `ovgs_${session.replaceAll("-", "")}.${secret}` };
};
const [owner, editor, outsider] = ["owner", "editor", "outsider"].map(actor);
const [org, project, workspace, otherOrg, otherProject, otherWorkspace, member] = Array.from({ length: 7 }, randomUUID);
const tag = randomBytes(4).toString("hex");
const seed = [];
for (const a of [owner, editor, outsider]) {
  const label = `Cloud smoke ${a.role}`, email = `${a.role}-${tag}@cloud-smoke.example.test`;
  seed.push(`INSERT INTO identity.users (id,display_name,email_snapshot,status,created_at,updated_at) VALUES (${q(a.id)},${q(label)},${q(email)},'active',now(),now())`,
    `INSERT INTO identity.identity_links (id,user_id,issuer,subject,email_snapshot,email_verified,display_name_snapshot,created_at) VALUES (${q(a.link)},${q(a.id)},'https://cloud-smoke.example.test',${q(a.id)},${q(email)},true,${q(label)},now())`,
    `INSERT INTO identity.web_sessions (id,user_id,identity_link_id,secret_hash,issued_at,expires_at) VALUES (${q(a.session)},${q(a.id)},${q(a.link)},decode(${q(a.digest)},'hex'),now(),now()+interval '4 hours')`);
}
for (const [oid, pid, wid, who] of [[org, project, workspace, owner], [otherOrg, otherProject, otherWorkspace, outsider]]) {
  const label = `Cloud smoke ${who.role} ${tag}`, slug = `cloud-smoke-${oid}`;
  seed.push(`INSERT INTO org.organizations (id,name,slug,status,created_by_actor_type,created_by_actor_id,created_at,updated_at) VALUES (${q(oid)},${q(label)},${q(slug)},'active','human',${q(who.id)},now(),now())`,
    `INSERT INTO org.organization_memberships (id,organization_id,user_id,role,status,created_at,activated_at) VALUES (${q(randomUUID())},${q(oid)},${q(who.id)},'owner','active',now(),now())`,
    `INSERT INTO workspace.workspaces (id,organization_id,name,slug,status,created_by_actor_type,created_by_actor_id,created_at,updated_at) VALUES (${q(wid)},${q(oid)},${q(label)},${q(slug)},'active','human',${q(who.id)},now(),now())`,
    `INSERT INTO workspace.projects (id,organization_id,workspace_id,name,slug,status,created_by_actor_type,created_by_actor_id,created_at,updated_at) VALUES (${q(pid)},${q(oid)},${q(wid)},${q(label)},${q(slug)},'active','human',${q(who.id)},now(),now())`);
}
seed.push(`INSERT INTO org.organization_memberships (id,organization_id,user_id,role,status,created_at,activated_at) VALUES (${q(member)},${q(org)},${q(editor.id)},'member','active',now(),now())`,
  `INSERT INTO org.resource_grants (id,organization_id,subject_kind,membership_id,scope_kind,project_id,role,created_at,created_by_actor_type,created_by_actor_id) VALUES (${q(randomUUID())},${q(org)},'membership',${q(member)},'project',${q(project)},'editor',now(),'human',${q(owner.id)})`,
  // ADR-010 ledger (0078): no quota row means no Cloud storage for the organization.
  `INSERT INTO transfers.cloud_quotas (organization_id,limit_bytes) VALUES (${q(org)},${1024 * MiB})`,
  `UPDATE platform.installation_state SET initialized_at=now(),initial_organization_id=${q(org)},initialized_by_user_id=${q(owner.id)},updated_at=now() WHERE singleton_key='installation' AND initialized_at IS NULL`);
sql(`DO $$ BEGIN IF current_database()<>'openvietgis_test' THEN RAISE EXCEPTION 'unexpected database'; END IF; END $$; ${seed.join(";\n")};`);

const runtimeUrl = env.OPENVIETGIS_RUNTIME_DATABASE_URL.replace("postgresql+psycopg://", "postgresql://");
const apiEnv = { ...env, OPENVIETGIS_BIND_ADDR: "127.0.0.1:8011", OPENVIETGIS_DATABASE_URL: runtimeUrl,
  OPENVIETGIS_ARTIFACT_STORE_DIR: path.join(work, "artifacts"), OPENVIETGIS_API_PUBLIC_BASE_URL: API, OPENVIETGIS_WEB_BASE_URL: WEB,
  OPENVIETGIS_SESSION_COOKIE_SECURE: "false", OPENVIETGIS_CLOUD_UPLOADS_CANDIDATE: "1", OPENVIETGIS_CLOUD_UPLOADS_WRITE_CANDIDATE: "1",
  OPENVIETGIS_OBJECT_STORE_ACCESS_KEY_ID: keys.access_key_id, OPENVIETGIS_OBJECT_STORE_SECRET_ACCESS_KEY: keys.secret_access_key };
mkdirSync(apiEnv.OPENVIETGIS_ARTIFACT_STORE_DIR);
const base = `/api/v1/organizations/${org}/projects/${project}`;
let api, web, browser, page;
try {
  api = spawn(apiBinary, [], { env: apiEnv, stdio: "inherit" });
  // The built app on the CORS origin; its preview proxies /api to the loopback API (vite.config.ts).
  // The keys stay in apiEnv only.
  web = spawn(process.execPath, [path.resolve("apps/frontend/node_modules/vite/bin/vite.js"), "preview", "--host", "127.0.0.1",
    "--port", new URL(WEB).port, "--strictPort"], { cwd: "apps/frontend", env: { ...env, OPENVIETGIS_API_PROXY_PORT: new URL(API).port }, stdio: "inherit" });
  await waitFor("API", async () => assert.equal((await fetch(`${API}/api/v1/health/ready`)).status, 200), 60);
  await waitFor("Web", async () => assert.equal((await fetch(`${WEB}/api/v1/health/ready`)).status, 200), 60);

  browser = await chromium.launch({ args: ["--use-angle=swiftshader", "--enable-unsafe-swiftshader"] });
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, serviceWorkers: "block" });
  await context.addCookies([{ name: "ovg_session", value: editor.cookie, url: WEB, httpOnly: true, sameSite: "Lax" }]);
  page = await context.newPage();
  // Signed part PUTs go straight to the bucket: count outcomes only, never record their URLs.
  const parts = evidence.s3_parts = { accepted: 0, refused: [], failed: 0 };
  page.on("response", (r) => {
    if (new URL(r.url()).host === S3.host && r.request().method() === "PUT") r.ok() ? parts.accepted++ : parts.refused.push(r.status());
  });
  page.on("requestfailed", (r) => { if (new URL(r.url()).host === S3.host) parts.failed++; });
  const started = performance.now();
  await page.goto(`${WEB}/app/organizations/${org}/projects/${project}/transfers`);
  const tool = page.getByRole("region", { exact: true, name: "Nhập / xuất dữ liệu GIS" });
  await expect(tool).toBeVisible({ timeout: 90_000 });
  await tool.getByRole("tab", { name: "Cloud Drive (thử nghiệm)" }).click();
  const panel = tool.getByTestId("cloud-upload-panel");
  await expect(panel).toBeVisible({ timeout: 30_000 });
  evidence.open_ms = since(started);
  reach("cloud drive opened");
  const sessions = tool.getByRole("region", { name: "Phiên tải lên của bạn" });

  const upload = async (file) => {
    const name = path.basename(file);
    await panel.getByLabel("Tệp", { exact: true }).setInputFiles(file);
    await panel.getByText("Tôi đồng ý tải tệp này lên kho Cloud của tổ chức cho dự án hiện tại.").click();
    await expect(panel.getByRole("checkbox", { name: /Tôi đồng ý tải tệp này/ })).toBeChecked();
    const created = page.waitForResponse((r) => new URL(r.url()).pathname === `${base}/cloud-uploads` && r.request().method() === "POST", { timeout: 120_000 });
    // Registered before the click: a one-part upload can complete before the start reply is read.
    const completing = page.waitForResponse((r) => { const p = new URL(r.url()).pathname;
      return p.startsWith(`${base}/cloud-uploads/`) && p.endsWith("/complete") && r.request().method() === "POST"; }, { timeout: 180_000 });
    completing.catch(() => undefined); // awaited below; only silences an early exit's rejection
    const start = performance.now();
    await panel.getByRole("button", { name: "Bắt đầu tải lên" }).click();
    const response = await created;
    assert.equal(response.status(), 201, "a new upload session");
    const { id } = await response.json();
    reach(`${name}: session started`);
    const completed = await completing;
    assert.equal(new URL(completed.url()).pathname, `${base}/cloud-uploads/${id}/complete`);
    // Typed refusal codes are not secret; the body itself is never kept.
    const code = /"code"\s*:\s*"([A-Z0-9_]+)"/.exec(await completed.text())?.[1] ?? null;
    reach(`${name}: parts sent (${parts.accepted} accepted), complete ${completed.status()}${code ? ` ${code}` : ""}`);
    assert.equal(completed.status(), 200, `complete answered ${completed.status()} ${code ?? ""}`);
    await expect(panel.getByText("Đã lưu và kiểm tra trên kho Cloud. Tệp chưa phải là lớp bản đồ.", { exact: true })).toBeVisible({ timeout: 60_000 });
    reach(`${name}: committed`);
    return { id, name, bytes: statSync(file).size, upload_ms: since(start) };
  };
  const publish = async (item) => {
    await sessions.getByRole("row").filter({ hasText: item.name }).getByRole("button", { name: "Đăng ảnh màu" }).click();
    const done = page.waitForResponse((r) => new URL(r.url()).pathname === `${base}/raster/layers/from-cloud-upload` && r.request().method() === "POST", { timeout: 300_000 });
    const start = performance.now();
    // Popconfirm OK in the vi-VN Arco locale, or en-US if the account prefers English.
    await page.getByRole("button", { name: /^(Đảm bảo|OK)$/ }).filter({ visible: true }).click();
    const response = await done;
    assert.equal(response.status(), 201, "the first publication creates the layer");
    const layer = await response.json();
    await expect(sessions.getByText(`Đã đăng lớp raster «${item.name.replace(/\.tiff?$/i, "")}» lên bản đồ dự án.`, { exact: true })).toBeVisible();
    reach(`${item.name}: published`);
    return { ...item, layer, publish_ms: since(start) };
  };
  const listed = async (id) => (await (await context.request.get(`${WEB}${base}/raster/layers`)).json()).items.some((l) => l.id === id);

  // Small GeoTIFF: staged whole and hashed (FR-003).
  const small = await publish(await upload(fixtures.small));
  assert.equal(small.layer.source.kind, "cloud_object");
  assert.equal(small.layer.source.sha256, createHash("sha256").update(readFileSync(fixtures.small)).digest("hex"), "server hash equals the local file");
  assert.ok(await listed(small.layer.id), "the layer is in the project raster list");

  // COG above 64 MiB: published from an internal overview through the range broker (FR-004).
  await panel.getByRole("button", { name: "Tải tệp khác" }).click();
  const large = await publish(await upload(fixtures.large));
  const level = large.layer.source_raster;
  assert.ok(Number.isInteger(level?.overview_level), "published from an internal overview");
  assert.deepEqual(level.published_size, [1280, 1280], "finest level within the 4,194,304 px RGB budget");
  assert.equal(large.layer.source.sha256, null, "not read whole, so not hashed");
  assert.equal(large.layer.source.bytes, large.bytes);
  assert.ok(await listed(large.layer.id), "the layer is in the project raster list");
  const summary = (item) => ({ bytes: item.bytes, upload_ms: item.upload_ms, publish_ms: item.publish_ms, publish_status: 201, listed: true,
    sha256: item.layer.source.sha256 ? "verified" : null, source_raster: item.layer.source_raster ?? null });
  Object.assign(evidence, { small: summary(small), large: summary(large) });

  // API boundaries with the editor's own session.
  const editorRequest = context.request;
  const mutate = async (request, url, data) => {
    const { token } = await (await request.get(`${WEB}/api/v1/auth/csrf`)).json();
    return request.post(`${WEB}${url}`, { headers: { "x-openvietgis-csrf": token }, data, timeout: 300_000 });
  };
  const repeat = await mutate(editorRequest, `${base}/raster/layers/from-cloud-upload`, { upload_id: large.id, name: "repeat", render: "rgb" });
  assert.equal(repeat.status(), 200, "repeat publication answers the existing layer");
  assert.equal((await repeat.json()).id, large.layer.id);
  const layerPath = `${base}/raster/layers/${large.layer.id}`;
  const tile = await editorRequest.get(`${WEB}${layerPath}/tiles/0/0/0.png`);
  assert.equal(tile.status(), 200);
  assert.equal(tile.headers()["content-type"], "image/png");
  assert.deepEqual([...(await tile.body()).subarray(0, 4)], [0x89, 0x50, 0x4e, 0x47]);
  const whole = await editorRequest.get(`${WEB}${layerPath}/file`);
  assert.equal(whole.status(), 409, "whole-file read of a cloud raster");
  assert.ok((await whole.text()).includes("RASTER_SOURCE_RANGE_ONLY"));
  const ranged = await editorRequest.get(`${WEB}${layerPath}/file`, { headers: { Range: "bytes=0-15" } });
  assert.equal(ranged.status(), 206);
  assert.equal(ranged.headers()["content-range"], `bytes 0-15/${large.bytes}`);
  const head = Buffer.alloc(16), fd = openSync(fixtures.large, "r");
  try { readSync(fd, head, 0, 16, 0); } finally { closeSync(fd); }
  assert.deepEqual(await ranged.body(), head, "the pinned original's first bytes");
  evidence.api = { repeat_publish: 200, same_layer: true, tile: 200, whole_file: 409, whole_file_code: "RASTER_SOURCE_RANGE_ONLY", range: 206 };
  reach("repeat publish, tile, range-only and range read");

  // FR-006: each publication stored and pinned its WebP PMTiles archive, served as XYZ and TileJSON.
  for (const item of [small, large]) {
    assert.equal(item.layer.webp?.format, "pmtiles", `${item.name} has a pinned WebP archive`);
    assert.equal(item.layer.webp.tile_format, "webp");
    assert.equal(item.layer.webp.tiles, item.layer.tile_count, "one WebP tile per PNG tile");
  }
  const webp = await editorRequest.get(`${WEB}${layerPath}/tiles/0/0/0.webp`);
  assert.equal(webp.status(), 200);
  assert.equal(webp.headers()["content-type"], "image/webp");
  const riff = await webp.body();
  assert.deepEqual([riff.subarray(0, 4).toString("latin1"), riff.subarray(8, 12).toString("latin1")], ["RIFF", "WEBP"]);
  const absent = await editorRequest.get(`${WEB}${layerPath}/tiles/1/0/1.webp`);
  assert.equal(absent.status(), 404, "a tile outside the archive is not found");
  const tilejson = await editorRequest.get(`${WEB}${layerPath}/tilejson`);
  assert.equal(tilejson.status(), 200);
  const tj = await tilejson.json();
  assert.equal(tj.tilejson, "3.0.0");
  assert.equal(tj.format, "webp");
  assert.ok(tj.tiles[0].endsWith(`${layerPath}/tiles/{z}/{x}/{y}.webp`), "tiles point at the WebP route");
  assert.deepEqual([tj.minzoom, tj.maxzoom, tj.bounds], [large.layer.webp.minzoom, large.layer.webp.maxzoom, large.layer.bounds]);
  evidence.webp = { tiles: large.layer.webp.tiles, tile: 200, tile_bytes: riff.length, outside_extent: absent.status(), tilejson: 200 };
  reach("WebP tile and TileJSON from the pinned archive");

  // Another tenant: no access to the upload or its publication, in either project scope.
  const other = await browser.newContext();
  await other.addCookies([{ name: "ovg_session", value: outsider.cookie, url: WEB, httpOnly: true, sameSite: "Lax" }]);
  const own = `/api/v1/organizations/${otherOrg}/projects/${otherProject}`;
  const body = { upload_id: large.id, name: "foreign", render: "rgb" };
  const foreign = {
    upload_in_victim_scope: (await other.request.get(`${WEB}${base}/cloud-uploads/${large.id}`)).status(),
    upload_in_own_scope: (await other.request.get(`${WEB}${own}/cloud-uploads/${large.id}`)).status(),
    publish_in_victim_scope: (await mutate(other.request, `${base}/raster/layers/from-cloud-upload`, body)).status(),
    publish_in_own_scope: (await mutate(other.request, `${own}/raster/layers/from-cloud-upload`, body)).status(),
    webp_tile_in_victim_scope: (await other.request.get(`${WEB}${layerPath}/tiles/0/0/0.webp`)).status(),
    tilejson_in_victim_scope: (await other.request.get(`${WEB}${layerPath}/tilejson`)).status(),
  };
  await other.close();
  // Repository convention: a foreign scope may answer 403 or 404; a foreign ID in one's own scope is 404.
  const victim = [foreign.upload_in_victim_scope, foreign.publish_in_victim_scope, foreign.webp_tile_in_victim_scope, foreign.tilejson_in_victim_scope];
  assert.ok(victim.every((status) => [403, 404].includes(status)), JSON.stringify(foreign));
  assert.equal(foreign.upload_in_own_scope, 404);
  assert.equal(foreign.publish_in_own_scope, 404);
  evidence.outsider = foreign;
  reach("outsider refused");

  // No anonymous object or bucket read on the provider.
  const key = sql(`SELECT object_key FROM transfers.cloud_upload_sessions WHERE id=${q(large.id)}`);
  assert.ok(key.length > 0);
  const simple = (id) => id.replaceAll("-", "");
  const archive = `orgs/${simple(org)}/projects/${simple(project)}/artifacts/${simple(large.layer.id)}/v1/tiles.pmtiles`;
  const anonymous = async (url) => { const r = await fetch(url, { redirect: "manual" }); await r.body?.cancel(); return r.status; };
  evidence.unsigned = {
    object: await anonymous(new URL(`/${BUCKET}/${key.split("/").map(encodeURIComponent).join("/")}`, S3)),
    archive: await anonymous(new URL(`/${BUCKET}/${archive}`, S3)),
    listing: await anonymous(new URL(`/${BUCKET}?list-type=2`, S3)),
  };
  assert.ok(Object.values(evidence.unsigned).every((status) => [401, 403].includes(status)), JSON.stringify(evidence.unsigned));

  // Signed HEAD with the job-local keys (child environment only, output discarded): the pinned
  // archive is stored, and deleting the layer removes it while the cloud original stays.
  const stored = (objectKey) => {
    try {
      execFileSync("aws", ["--endpoint-url", S3.origin, "s3api", "head-object", "--bucket", BUCKET, "--key", objectKey], { stdio: "ignore",
        env: { ...env, AWS_ACCESS_KEY_ID: keys.access_key_id, AWS_SECRET_ACCESS_KEY: keys.secret_access_key, AWS_DEFAULT_REGION: env.OPENVIETGIS_OBJECT_STORE_REGION ?? "us-east-1" } });
      return true;
    } catch { return false; }
  };
  assert.ok(stored(archive), "the pinned WebP archive is in the bucket");
  const { token } = await (await editorRequest.get(`${WEB}/api/v1/auth/csrf`)).json();
  const removed = await editorRequest.delete(`${WEB}${layerPath}`, { headers: { "x-openvietgis-csrf": token } });
  evidence.delete = { status: removed.status(), archive_removed: !stored(archive), original_kept: stored(key) };
  assert.ok(evidence.delete.status === 204 && evidence.delete.archive_removed && evidence.delete.original_kept, JSON.stringify(evidence.delete));
  reach("layer delete removed its archive and kept the original");
  evidence.ok = true;
  console.log("PASS SPEC 103 Cloud Drive upload, publication and boundaries in a real browser");
} catch (error) {
  await page?.screenshot({ path: path.join(evidenceDir, "failure.png") }).catch(() => undefined);
  throw error;
} finally {
  writeFileSync(path.join(evidenceDir, "cloud-smoke.json"), `${JSON.stringify(evidence, null, 2)}\n`);
  await browser?.close();
  web?.kill();
  api?.kill();
}
