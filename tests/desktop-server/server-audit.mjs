/**
 * Actual Desktop API/PostGIS acceptance. No HTTP response is mocked.
 * prepare creates the native fixture through existing Web APIs; audit uses
 * separate native devices and ephemeral browser sessions, revoked on exit.
 */
import assert from 'node:assert/strict';
import { createHash, createPublicKey, randomBytes, randomUUID, verify } from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, realpathSync, writeFileSync } from 'node:fs';
import { dirname, isAbsolute, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

process.umask(0o077);
const mode = process.argv[2];
assert.ok(['prepare', 'audit'].includes(mode), 'Use prepare or audit');
const repo = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
const fixturePath = process.env.OVG_DESKTOP_TEST_FIXTURE ?? '/opt/ovg-083-desktop-core-runtime/fixture.json';
const oldFixturePath = process.env.OVG_DESKTOP_TEST_SOURCE_FIXTURE ?? '/opt/ovg-083-real-sync-runtime/fixture.json';
const container = 'ovg083-real-sync-db';
const client = 'openvietgis-desktop';
const origin = 'https://desktop-acceptance.example.invalid';
const api = new URL('http://127.0.0.1:18583');
const checks = [];
const sessionsToRevoke = [];
let phase = 'isolation';
let sourceId;
let fixture;
let lastResponse = null;
function privatePath(path) {
  assert.ok(isAbsolute(path), 'Private absolute path required');
  mkdirSync(dirname(path), { recursive: true, mode: 0o700 });
  const actual = resolve(realpathSync(dirname(path)), path.split('/').at(-1));
  assert.ok(relative(realpathSync(repo), actual).startsWith('../'), 'Private files must be outside repository');
  return actual;
}
privatePath(fixturePath);
privatePath(oldFixturePath);
const uuid = value => {
  assert.ok(typeof value === 'string' && /^[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/.test(value), 'Canonical UUID required');
  return value;
};
const q = value => "'" + String(value).replaceAll("'", "''") + "'";
function docker(args, options = {}) {
  const r = spawnSync('docker', args, { encoding: 'utf8', timeout: 30_000, ...options });
  assert.equal(r.status, 0, 'Owned test database operation failed');
  return r.stdout.trim();
}
function psql(sql) {
  return docker(['exec', '-i', container, 'psql', '-XAt', '--set', 'ON_ERROR_STOP=1',
    '-U', 'openvietgis', '-d', 'openvietgis_test'], { input: sql });
}
function dbJson(sql) {
  return JSON.parse(psql(sql).split('\n').find(line => line.startsWith('{') || line.startsWith('[')));
}
function guardDatabase() {
  const observed = JSON.parse(docker(['inspect', container, '--format',
    '{"running":{{.State.Running}},"task":{{json (index .Config.Labels "ovg.task")}},"ports":{{json .HostConfig.PortBindings}}}']));
  assert.equal(observed.running, true, 'Dedicated database must be running');
  assert.equal(observed.task, '083-real-sync', 'Dedicated database label required');
  assert.deepEqual(observed.ports['5432/tcp'], [{ HostIp: '127.0.0.1', HostPort: '54332' }]);
  const role = dbJson("SELECT json_build_object('db',current_database(),'super',rolsuper,'bypass',rolbypassrls,'createdb',rolcreatedb,'createrole',rolcreaterole,'inherit',rolinherit) FROM pg_roles WHERE rolname='openvietgis_runtime'");
  assert.equal(role.db, 'openvietgis_test');
  assert.ok(['super', 'bypass', 'createdb', 'createrole', 'inherit'].every(k => role[k] === false), 'Restricted runtime role required');
  const protectedTables = psql("BEGIN; SET LOCAL ROLE openvietgis_runtime; SELECT row_security_active('spatial.reference_features'::regclass) AND row_security_active('editing.changesets'::regclass); ROLLBACK;");
  assert.ok(protectedTables.split('\n').includes('t'), 'Runtime RLS must remain active');
}
async function http(method, path, body, headers = {}) {
  const r = await fetch(new URL(path, api), {
    method, headers: { ...headers, ...(body === undefined ? {} : { 'Content-Type': 'application/json' }) },
    ...(body === undefined ? {} : { body: JSON.stringify(body) }),
    redirect: 'manual', signal: AbortSignal.timeout(30_000),
  });
  const text = await r.text();
  let value = null;
  try { value = text ? JSON.parse(text) : null; } catch { /* status remains observable */ }
  lastResponse = { method, path, status: r.status };
  return { status: r.status, body: value, cache: r.headers.get('cache-control') };
}
function web(actor, method, path, body) {
  return http(method, path, body, {
    Cookie: 'ovg_session=' + actor.session_cookie,
    ...(method === 'GET' ? {} : { 'x-openvietgis-csrf': actor.csrf }),
  });
}
function native(tokens, method, path, body, extra = {}) {
  return http(method, path, body, { Authorization: 'Bearer ' + tokens.access_token, ...extra });
}
function expected(response, status, label) {
  assert.equal(response.status, status, label + ': unexpected HTTP status');
  return response.body;
}
async function authenticateWeb(actor) {
  const identity = expected(await web(actor, 'GET', '/api/v1/me'), 200, 'Web identity');
  assert.equal(identity.id, actor.id, 'Expected current human identity');
  const csrf = expected(await web(actor, 'GET', '/api/v1/auth/csrf'), 200, 'CSRF');
  assert.ok(typeof csrf.token === 'string' && csrf.token.length > 20, 'CSRF token required');
  actor.csrf = csrf.token;
}
function scoped(org = fixture.organization_id, project = fixture.project_id) {
  return '/api/v1/desktop/organizations/' + uuid(org) + '/projects/' + uuid(project) + '/managed';
}
function webProject(org, project) {
  return '/api/v1/organizations/' + uuid(org) + '/projects/' + uuid(project);
}
async function createPointLayer(owner, org, project, name, feature) {
  const base = webProject(org, project);
  const ids = expected(await web(owner, 'POST', base + '/layers/manual', {
    operation_id: randomUUID(), name: name + ' ' + randomUUID(), geometry_family: 'Point',
    fields: [
      { field_id: 'name', name: 'Name', type: 'text', nullable: false },
      { field_id: 'rank', name: 'Rank', type: 'integer', nullable: false },
    ],
  }), 201, 'Create synthetic layer');
  const layer = expected(await web(owner, 'GET', base + '/layers/' + uuid(ids.layer_id)), 200, 'Read synthetic layer');
  expected(await web(owner, 'POST', base + '/sources/' + uuid(ids.source_id) + '/changesets', {
    operation_id: randomUUID(), base_content_revision: layer.source.content_revision,
    base_schema_revision: layer.source.schema_revision, summary: 'Desktop acceptance seed',
    operations: [{ op_type: 'create', feature_id: feature, geometry: { type: 'Point', coordinates: [106.65, 10.75] }, properties: { name: 'Original', rank: 1 } }],
  }), 201, 'Create synthetic point');
  return { layer_id: ids.layer_id, source_id: ids.source_id };
}
function sourceState() {
  return dbJson("SELECT json_build_object('revision',(SELECT content_revision FROM spatial.data_sources WHERE id=" + q(uuid(sourceId)) + "),"
    + "'changesets',(SELECT count(*) FROM editing.changesets WHERE source_id=" + q(sourceId) + "),"
    + "'features',(SELECT COALESCE(json_agg(json_build_object('id',feature_id,'properties',attributes,'srid',ST_SRID(geometry),'x',ST_X(geometry),'y',ST_Y(geometry)) ORDER BY feature_id),'[]') FROM spatial.reference_features WHERE source_id=" + q(sourceId) + "));");
}
function cloneBrowser(actor) {
  const match = /^ovgs_([0-9a-f]{32})\./.exec(actor.session_cookie);
  assert.ok(match, 'Canonical browser session fixture required');
  const id = randomUUID(), secret = 'ovg_s_' + randomBytes(32).toString('base64url');
  const oldId = match[1].replace(/(.{8})(.{4})(.{4})(.{4})(.{12})/, '$1-$2-$3-$4-$5');
  const digest = createHash('sha256').update(secret).digest('hex');
  const created = psql("INSERT INTO identity.web_sessions(id,user_id,identity_link_id,secret_hash,issued_at,expires_at) "
    + "SELECT " + q(id) + ",user_id,identity_link_id,decode(" + q(digest) + ",'hex'),clock_timestamp(),clock_timestamp()+interval '2 hours' "
    + "FROM identity.web_sessions WHERE id=" + q(uuid(oldId)) + " AND user_id=" + q(uuid(actor.id)) + " AND revoked_at IS NULL AND expires_at>clock_timestamp() RETURNING id;");
  assert.ok(created.split('\n').includes(id), 'Disposable browser session must inherit verified identity');
  sessionsToRevoke.push(id);
  return { id: actor.id, session_id: id, session_cookie: 'ovgs_' + id.replaceAll('-', '') + '.' + secret };
}
async function issueCode(actor, device, overrides = {}, csrf = true) {
  const verifier = randomBytes(32).toString('base64url');
  const input = {
    client_id: client, redirect_uri: origin + '/desktop/callback',
    code_challenge: createHash('sha256').update(verifier).digest('base64url'),
    code_challenge_method: 'S256', device_id: uuid(device), consent: true, ...overrides,
  };
  const response = csrf
    ? await web(actor, 'POST', '/api/v1/desktop/auth/grant', input)
    : await http('POST', '/api/v1/desktop/auth/grant', input, { Cookie: 'ovg_session=' + actor.session_cookie });
  return { response, verifier };
}
async function exchangeCode(code, verifier, overrides = {}, headers = {}) {
  return http('POST', '/api/v1/desktop/auth/exchange', {
    client_id: client, redirect_uri: origin + '/desktop/callback',
    code, code_verifier: verifier, ...overrides,
  }, headers);
}
async function login(actor, device) {
  const { response, verifier } = await issueCode(actor, device);
  const code = expected(response, 200, 'Native consent').code;
  const tokens = expected(await exchangeCode(code, verifier), 200, 'Native PKCE exchange');
  assert.equal(tokens.aud, client); assert.equal(tokens.iss, origin);
  assert.equal(tokens.sub, actor.id); assert.equal(tokens.device_id, device);
  assert.equal(tokens.token_type, 'Bearer');
  assert.ok(tokens.expires_in > 0 && tokens.expires_in <= 600);
  uuid(tokens.session_id);
  return tokens;
}
function derived(tokens) {
  const issuer = Buffer.from(origin), length = Buffer.alloc(4); length.writeUInt32BE(issuer.length);
  const hash = createHash('sha256').update(Buffer.from('ovg-desktop-managed-session-v1\0'))
    .update(Buffer.from('openvietgis-desktop\0')).update(length).update(issuer);
  for (const id of [tokens.session_id, tokens.device_id, tokens.sub, fixture.organization_id, fixture.project_id]) {
    hash.update(Buffer.from(uuid(id).replaceAll('-', ''), 'hex'));
  }
  const bytes = hash.digest().subarray(0, 16);
  bytes[6] = (bytes[6] & 15) | 128; bytes[8] = (bytes[8] & 63) | 128;
  const s = bytes.toString('hex');
  return s.slice(0, 8) + '-' + s.slice(8, 12) + '-' + s.slice(12, 16) + '-' + s.slice(16, 20) + '-' + s.slice(20);
}
function proof(response, tokens, challenge, layer, requestEdit) {
  assert.equal(response.profile, 'desktop_managed_v1');
  const payload = Buffer.from(response.lease, 'base64'), signature = Buffer.from(response.signature, 'base64');
  assert.ok(/^[0-9a-f]{64}$/.test(fixture.public_key_hex), 'Private fixture must pin signing public key');
  const publicKey = createPublicKey({ key: Buffer.concat([Buffer.from('302a300506032b6570032100', 'hex'), Buffer.from(fixture.public_key_hex, 'hex')]), format: 'der', type: 'spki' });
  assert.ok(verify(null, payload, publicKey, signature), 'Lease signature');
  const message = 'ovg-desktop-offline-v1:' + challenge + ':' + createHash('sha256').update(payload).digest('hex');
  assert.ok(verify(null, Buffer.from(message), publicKey, Buffer.from(response.challenge_signature, 'base64')), 'Bootstrap challenge proof');
  const claims = JSON.parse(payload);
  const scope = { origin, issuer: origin, subject: tokens.sub, organization: fixture.organization_id, project: fixture.project_id, device: tokens.device_id, session: derived(tokens) };
  assert.deepEqual(response.scope, scope); assert.deepEqual(claims.scope, scope);
  assert.equal(claims.key_id, fixture.key_id); assert.equal(claims.issued_ms, response.server_ms);
  assert.equal(claims.can_edit, requestEdit);
  assert.ok(claims.expires_ms > claims.issued_ms && claims.expires_ms - claims.issued_ms <= 300_000);
  const packageBytes = Buffer.from(response.package, 'base64');
  assert.equal(createHash('sha256').update(packageBytes).digest('hex'), claims.package_digest);
  const pages = JSON.parse(packageBytes);
  assert.equal(pages.length, 1); assert.equal(pages[0].layer_id, layer);
  assert.equal(pages[0].crs_code, 4326); assert.equal(pages[0].has_more, false);
  assert.equal(pages[0].permission_epoch, claims.permission_epoch);
  assert.equal(response.session.id, scope.session);
  assert.equal(response.session.actor_id, tokens.sub);
  return { response, claims, page: pages[0], scope };
}
async function bootstrap(tokens, layer, requestEdit = true) {
  const challenge = randomBytes(16).toString('hex');
  const response = expected(await native(tokens, 'POST', scoped() + '/bootstrap', {
    layers: [layer], challenge, consent: true, request_edit: requestEdit,
    device_label: 'Desktop API audit', client_version: 'candidate-v1',
  }), 200, 'Signed bootstrap');
  return proof(response, tokens, challenge, layer, requestEdit);
}
function intent(pack, properties = { name: 'Concurrent desktop edit', rank: 2 }) {
  return {
    session_id: pack.scope.session, source_id: pack.page.source_id,
    base_content_revision: pack.page.content_revision, base_schema_revision: pack.page.schema_revision,
    operation_id: 'desktop-' + pack.scope.session + '-' + randomUUID(), allow_deletes: false,
    operations: [{ op_type: 'create', feature_id: 'desktop_audit_local', geometry: { type: 'Point', coordinates: [106.7, 10.8] }, properties }],
  };
}
function changedState(sql, restore, work) {
  return (async () => {
    psql(sql);
    try { return await work(); } finally { psql(restore); }
  })();
}
function activeEditorGrant(org, project, user) {
  const rows = dbJson("SELECT COALESCE(json_agg(json_build_object('id',g.id,'role',g.role)),'[]') FROM org.resource_grants g JOIN org.organization_memberships m ON m.organization_id=g.organization_id AND m.id=g.membership_id WHERE g.organization_id=" + q(uuid(org)) + " AND g.project_id=" + q(uuid(project)) + " AND m.user_id=" + q(uuid(user)) + " AND m.status='active' AND g.subject_kind='membership' AND g.scope_kind='project' AND g.revoked_at IS NULL;");
  assert.equal(rows.length, 1, 'One current isolated project grant required');
  assert.equal(rows[0].role, 'editor', 'Current synthetic editor grant required');
  return uuid(rows[0].id);
}
function sessionRows(id) {
  return dbJson("SELECT json_build_object('count',count(*),'active',bool_and(state='active' AND revoked_at IS NULL)) FROM integration_hub.managed_sessions WHERE id=" + q(uuid(id)));
}

async function prepare() {
  phase = 'prepare';
  assert.ok(!existsSync(fixturePath), 'Refusing to overwrite private fixture');
  const old = JSON.parse(readFileSync(oldFixturePath, 'utf8'));
  const actors = old.actors.map(a => ({ id: uuid(a.id), role: a.role, session_cookie: a.session_cookie, ...(a.grant_id ? { grant_id: uuid(a.grant_id) } : {}) }));
  actors[1].grant_id = activeEditorGrant(old.organization_id, old.project_id, actors[1].id);
  const owner = { ...actors[0] };
  await authenticateWeb(owner);
  const ids = await createPointLayer(owner, uuid(old.organization_id), uuid(old.project_id), 'Desktop native core', 'point_a');
  fixture = {
    origin, tls_port: 19443, api_base_url: api.origin,
    web_dist: resolve(repo, 'apps/frontend/dist'), evidence_dir: resolve(dirname(fixturePath), 'validation'),
    organization_id: old.organization_id, project_id: old.project_id, actors,
    outsider: old.outsider, editor_grant_id: actors[1].grant_id,
    device_a: randomUUID(), device_b: randomUUID(),
    audit_device_a: randomUUID(), audit_device_b: randomUUID(),
    layer_id: ids.layer_id, source_id: ids.source_id, feature_id: 'point_a',
  };
  writeFileSync(privatePath(fixturePath), JSON.stringify(fixture, null, 2) + '\n', { mode: 0o600, flag: 'wx' });
  console.log(JSON.stringify({ status: 'prepared', organization_id: fixture.organization_id, project_id: fixture.project_id, layer_id: fixture.layer_id, source_id: fixture.source_id, native_devices: 2, independent_audit_devices: 2 }));
}

async function audit() {
  fixture = JSON.parse(readFileSync(fixturePath, 'utf8'));
  assert.equal(fixture.origin, origin); assert.equal(new URL(fixture.api_base_url).origin, api.origin);
  fixture.editor_grant_id = activeEditorGrant(fixture.organization_id, fixture.project_id, fixture.actors[1].id);
  fixture.actors[1].grant_id = fixture.editor_grant_id;
  writeFileSync(fixturePath, JSON.stringify(fixture, null, 2) + '\n', { mode: 0o600 });
  const output = privatePath(resolve(fixture.evidence_dir, 'desktop-server-audit.json'));
  const started = new Date().toISOString();
  const owner = cloneBrowser(fixture.actors[0]), editor = cloneBrowser(fixture.actors[1]), outsider = cloneBrowser(fixture.outsider);
  const beforeShared = dbJson("SELECT json_build_object('project',(SELECT status FROM workspace.projects WHERE id=" + q(uuid(fixture.project_id)) + "),"
    + "'membership',(SELECT status FROM org.organization_memberships WHERE organization_id=" + q(uuid(fixture.organization_id)) + " AND user_id=" + q(uuid(editor.id)) + "),"
    + "'grant',(SELECT role FROM org.resource_grants WHERE id=" + q(uuid(fixture.editor_grant_id)) + "),"
    + "'revoked',(SELECT revoked_at FROM org.resource_grants WHERE id=" + q(fixture.editor_grant_id) + "));");
  try {
    for (const actor of [owner, editor, outsider]) await authenticateWeb(actor);
    checks.push('Three disposable real browser sessions authenticate with CSRF; native fixture sessions stay unchanged');
    const ids = await createPointLayer(owner, fixture.organization_id, fixture.project_id, 'Desktop server audit', 'audit_point');
    sourceId = ids.source_id;
    phase = 'consent and PKCE';
    expected((await issueCode(owner, fixture.audit_device_a, {}, false)).response, 403, 'Missing CSRF denied');
    expected((await issueCode(owner, fixture.audit_device_a, { consent: false })).response, 403, 'Missing consent denied');
    expected((await issueCode(owner, fixture.audit_device_a, { client_id: 'openvietgis-mobile' })).response, 403, 'Other client denied');
    expected((await issueCode(owner, fixture.audit_device_a, { redirect_uri: origin + '/mobile/callback' })).response, 403, 'Other redirect denied');
    const issued = await issueCode(owner, fixture.audit_device_a);
    const code = expected(issued.response, 200, 'PKCE grant').code;
    expected(await exchangeCode(code, issued.verifier, {}, { Origin: origin }), 401, 'Browser origin denied at exchange');
    expected(await exchangeCode(code, issued.verifier, { client_id: 'openvietgis-mobile' }), 401, 'Other exchange audience denied');
    expected(await exchangeCode(code, randomBytes(32).toString('base64url')), 401, 'Wrong verifier denied');
    expected(await exchangeCode(code, issued.verifier), 401, 'Wrong verifier burns the code');
    const reissued = await issueCode(owner, fixture.audit_device_a);
    const fresh = expected(reissued.response, 200, 'PKCE grant').code;
    const a = expected(await exchangeCode(fresh, reissued.verifier), 200, 'PKCE exchange');
    expected(await exchangeCode(fresh, reissued.verifier), 401, 'Grant replay denied');
    assert.equal(a.aud, client); assert.equal(a.sub, owner.id); assert.equal(a.device_id, fixture.audit_device_a);
    const b = await login(owner, fixture.audit_device_b);
    const c = await login(owner, fixture.audit_device_a);
    const e = await login(editor, fixture.audit_device_b);
    const out = await login(outsider, fixture.audit_device_b);
    checks.push('Actual consent, CSRF, single-use S256 exchange and Desktop audience constraints pass');

    phase = 'credential isolation';
    expected(await native(a, 'GET', '/api/v1/desktop/auth/session'), 200, 'Native identity');
    expected(await native(a, 'GET', '/api/v1/desktop/auth/session', undefined, { Cookie: 'fixture=1' }), 401, 'Cookie/native mix denied');
    expected(await native(a, 'GET', '/api/v1/desktop/auth/session', undefined, { Origin: origin }), 401, 'Origin/native mix denied');
    expected(await native(a, 'GET', '/api/v1/me'), 401, 'Native token is not Web cookie authority');
    expected(await native(a, 'GET', webProject(fixture.organization_id, fixture.project_id) + '/integration-hub/managed/sessions'), 401, 'Native token is not legacy service authority');
    await changedState("UPDATE identity.mobile_sessions SET audience='openvietgis-mobile' WHERE id=" + q(uuid(b.session_id)) + ";",
      "UPDATE identity.mobile_sessions SET audience='openvietgis-desktop' WHERE id=" + q(b.session_id) + ";",
      async () => expected(await native(b, 'GET', '/api/v1/desktop/auth/session'), 401, 'Stored Mobile audience cannot access Desktop'));
    checks.push('Dedicated native credentials reject browser/service fallback, browser headers and a valid stored Mobile audience');

    phase = 'signed bootstrap and session binding';
    const pa = await bootstrap(a, ids.layer_id), pb = await bootstrap(b, ids.layer_id), pc = await bootstrap(c, ids.layer_id);
    await bootstrap(e, ids.layer_id);
    const again = await bootstrap(a, ids.layer_id);
    assert.equal(again.scope.session, pa.scope.session); assert.equal(sessionRows(pa.scope.session).count, 1);
    assert.notEqual(pa.scope.session, pb.scope.session); assert.notEqual(pa.scope.session, pc.scope.session);
    expected(await native(b, 'GET', scoped() + '/sessions/' + pa.scope.session), 404, 'Other device session denied');
    expected(await native(c, 'GET', scoped() + '/sessions/' + pa.scope.session), 404, 'Other authentication session denied');
    expected(await native(b, 'GET', scoped() + '/delta?session_id=' + pa.scope.session + '&cursor=0'), 404, 'Other session delta denied');
    expected(await native(out, 'POST', scoped() + '/bootstrap', { layers: [ids.layer_id], challenge: randomBytes(16).toString('hex'), consent: true, request_edit: true }), 404, 'Other tenant bootstrap denied');
    checks.push('Signed package, challenge, exact scope and independent UUIDv8 derivation agree; repeat bootstrap creates one session');

    phase = 'concurrent commit and receipt';
    const before = sourceState(), body = intent(pa);
    const results = await Promise.all(Array.from({ length: 8 }, () => native(a, 'POST', scoped() + '/commits', body)));
    for (const r of results) {
      expected(r, 201, 'Concurrent exact commit');
      assert.equal(r.body.changeset_id, results[0].body.changeset_id);
      assert.equal(r.body.operation_count, 1);
    }
    const saved = results[0].body, after = sourceState();
    assert.equal(after.changesets, before.changesets + 1); assert.equal(after.features.length, 2);
    assert.deepEqual(after.features.find(f => f.id === 'desktop_audit_local'), { id: 'desktop_audit_local', properties: { name: 'Concurrent desktop edit', rank: 2 }, srid: 4326, x: 106.7, y: 10.8 });
    const found = expected(await native(a, 'GET', scoped() + '/commits/' + body.operation_id), 200, 'Durable receipt recovery');
    assert.equal(found.changeset_id, saved.changeset_id);
    assert.equal(found.event_cursor, saved.event_cursor);
    const changed = structuredClone(body); changed.operations[0].properties.name = 'Different intent';
    expected(await native(a, 'POST', scoped() + '/commits', changed), 409, 'Changed bytes with same operation ID denied');
    assert.deepEqual(sourceState(), after);
    for (const t of [b, c, e, out]) {
      const denied = await native(t, 'GET', scoped() + '/commits/' + body.operation_id);
      assert.ok([403, 404].includes(denied.status), 'Receipt must remain actor, session, device and tenant bound');
    }
    expected(await native(b, 'POST', scoped() + '/commits', body), 404, 'Other native session cannot submit original body');
    const stale = intent(pb); stale.operations[0].feature_id = 'stale_candidate';
    expected(await native(b, 'POST', scoped() + '/commits', stale), 409, 'Stale source revision conflicts');
    assert.deepEqual(sourceState(), after);
    const replay = expected(await native(b, 'GET', scoped() + '/delta?session_id=' + pb.scope.session + '&cursor=' + pb.page.cursor), 200, 'Real second-client delta');
    assert.equal(replay.reset_required, false);
    assert.ok(replay.changes.some(change => change.source_id === ids.source_id && change.upserts.some(f => f.feature_id === 'desktop_audit_local')), 'Committed feature reaches second client');
    checks.push('Eight identical concurrent commits produce one PostGIS changeset and receipt; changed intent and stale revision return409 without changing sampled feature/revision/changeset state');
    checks.push('Receipt reads are native-session/device/actor/tenant bound and second client receives real delta');

    phase = 'current permissions and lifecycle';
    const current = await bootstrap(e, ids.layer_id);
    const editBody = intent(current); editBody.operations[0].feature_id = 'must_not_be_created';
    const grantWhere = ' WHERE id=' + q(fixture.editor_grant_id) + ' AND organization_id=' + q(fixture.organization_id);
    await changedState("UPDATE org.resource_grants SET role='viewer'" + grantWhere,
      'UPDATE org.resource_grants SET role=' + q(beforeShared.grant) + grantWhere,
      async () => {
        const session = expected(await native(e, 'GET', scoped() + '/sessions/' + current.scope.session), 200, 'Viewer retains read');
        assert.equal(session.capabilities.can_edit, false);
        expected(await native(e, 'POST', scoped() + '/commits', editBody), 403, 'Current edit grant required');
        const readOnly = await bootstrap(e, ids.layer_id, false); assert.equal(readOnly.claims.can_edit, false);
      });
    await changedState("UPDATE org.resource_grants SET revoked_at=clock_timestamp()" + grantWhere,
      'UPDATE org.resource_grants SET revoked_at=' + (beforeShared.revoked ? q(beforeShared.revoked) + '::timestamptz' : 'NULL') + grantWhere,
      async () => expected(await native(e, 'GET', scoped() + '/sessions/' + current.scope.session), 403, 'Revoked project grant denied'));
    const memberWhere = ' WHERE organization_id=' + q(fixture.organization_id) + ' AND user_id=' + q(editor.id);
    await changedState("UPDATE org.organization_memberships SET status='suspended'" + memberWhere,
      'UPDATE org.organization_memberships SET status=' + q(beforeShared.membership) + memberWhere,
      async () => expected(await native(e, 'GET', scoped() + '/sessions/' + current.scope.session), 404, 'Suspended membership denied'));
    const projectWhere = ' WHERE organization_id=' + q(fixture.organization_id) + ' AND id=' + q(fixture.project_id);
    await changedState("UPDATE workspace.projects SET status='archived'" + projectWhere,
      'UPDATE workspace.projects SET status=' + q(beforeShared.project) + projectWhere,
      async () => {
        const session = expected(await native(e, 'GET', scoped() + '/sessions/' + current.scope.session), 200, 'Archived project readable');
        assert.equal(session.capabilities.can_edit, false);
        expected(await native(e, 'POST', scoped() + '/commits', editBody), 409, 'Archived project cannot be edited');
      });
    assert.deepEqual(sourceState(), after);
    checks.push('Current editor downgrade, grant revocation, membership suspension and archived project all deny writes with shared state restored');

    phase = 'managed expiry and epoch revocation';
    expected(await web(owner, 'DELETE', webProject(fixture.organization_id, fixture.project_id) + '/integration-hub/managed/sessions/' + pa.scope.session), 200, 'Revoke own managed session');
    expected(await native(a, 'GET', scoped() + '/sessions/' + pa.scope.session), 403, 'Revoked managed session denied');
    expected(await native(a, 'POST', scoped() + '/bootstrap', { layers: [ids.layer_id], challenge: randomBytes(16).toString('hex'), consent: true, request_edit: true }), 403, 'Bootstrap cannot revive revoked managed session');
    assert.equal(sessionRows(pa.scope.session).count, 1); assert.equal(sessionRows(pa.scope.session).active, false);
    psql("UPDATE integration_hub.managed_sessions SET expires_at=clock_timestamp()-interval '1 second' WHERE id=" + q(pb.scope.session));
    expected(await native(b, 'POST', scoped() + '/bootstrap', { layers: [ids.layer_id], challenge: randomBytes(16).toString('hex'), consent: true, request_edit: true }), 401, 'Bootstrap cannot revive expired managed session');
    const epoch = dbJson("SELECT json_build_object('epoch',permission_epoch) FROM integration_hub.project_event_counters WHERE organization_id=" + q(fixture.organization_id) + " AND project_id=" + q(fixture.project_id)).epoch;
    assert.ok(Number.isSafeInteger(epoch));
    const counterWhere = ' WHERE organization_id=' + q(fixture.organization_id) + ' AND project_id=' + q(fixture.project_id);
    await changedState('UPDATE integration_hub.project_event_counters SET permission_epoch=permission_epoch+1' + counterWhere,
      'UPDATE integration_hub.project_event_counters SET permission_epoch=' + epoch + counterWhere,
      async () => expected(await native(c, 'POST', scoped() + '/bootstrap', { layers: [ids.layer_id], challenge: randomBytes(16).toString('hex'), consent: true, request_edit: true }), 403, 'Bootstrap cannot revive stale-epoch session'));
    checks.push('Bootstrap is idempotent and cannot revive revoked, expired or stale-epoch managed sessions');

    phase = 'authority deadline caps';
    const expiryBrowser = cloneBrowser(fixture.actors[0]); await authenticateWeb(expiryBrowser);
    const exp = await login(expiryBrowser, fixture.audit_device_a), expiryPack = await bootstrap(exp, ids.layer_id);
    const nativeDates = dbJson("SELECT json_build_object('access_expires_at',access_expires_at,'idle_expires_at',idle_expires_at,'absolute_expires_at',absolute_expires_at) FROM identity.mobile_sessions WHERE id=" + q(exp.session_id));
    const browserDates = dbJson("SELECT json_build_object('expires_at',expires_at) FROM identity.web_sessions WHERE id=" + q(expiryBrowser.session_id));
    const managedDates = dbJson("SELECT json_build_object('expires_at',expires_at) FROM integration_hub.managed_sessions WHERE id=" + q(expiryPack.scope.session));
    const deadlines = [
      ...['access_expires_at', 'idle_expires_at', 'absolute_expires_at'].map(column => ['identity.mobile_sessions', column, exp.session_id, nativeDates[column]]),
      ['identity.web_sessions', 'expires_at', expiryBrowser.session_id, browserDates.expires_at],
      ['integration_hub.managed_sessions', 'expires_at', expiryPack.scope.session, managedDates.expires_at],
    ];
    for (const [table, column, id, old] of deadlines) {
      await changedState('UPDATE ' + table + ' SET ' + column + "=clock_timestamp()+interval '40 seconds' WHERE id=" + q(id),
        'UPDATE ' + table + ' SET ' + column + '=' + q(old) + '::timestamptz WHERE id=' + q(id),
        async () => {
          const deadline = dbJson('SELECT json_build_object(\'ms\',floor(extract(epoch FROM ' + column + ')*1000)::bigint) FROM ' + table + ' WHERE id=' + q(id)).ms;
          const capped = await bootstrap(exp, ids.layer_id);
          assert.ok(capped.claims.expires_ms <= Number(deadline), 'Lease may not outlive any current authority deadline');
          assert.ok(capped.claims.expires_ms - capped.claims.issued_ms <= 40_000);
        });
    }
    psql("UPDATE identity.web_sessions SET revoked_at=clock_timestamp() WHERE id=" + q(expiryBrowser.session_id));
    expected(await native(exp, 'GET', '/api/v1/desktop/auth/session'), 401, 'Parent browser revocation invalidates native identity');
    checks.push('Lease is capped by native access/idle/absolute, parent browser and managed-session expiry; parent logout invalidates native access');

    phase = 'refresh replay and native revoke';
    const rotating = await login(owner, fixture.audit_device_a);
    const refreshBody = { client_id: client, refresh_token: rotating.refresh_token };
    const rotated = expected(await http('POST', '/api/v1/desktop/auth/refresh', refreshBody), 200, 'Native refresh rotation');
    assert.equal(rotated.session_id, rotating.session_id);
    assert.equal(derived(rotated), derived(rotating));
    expected(await native(rotating, 'GET', '/api/v1/desktop/auth/session'), 401, 'Old access revoked on rotation');
    expected(await native(rotated, 'GET', '/api/v1/desktop/auth/session'), 200, 'Rotated access valid');
    expected(await http('POST', '/api/v1/desktop/auth/refresh', refreshBody), 401, 'Refresh replay denied');
    expected(await native(rotated, 'GET', '/api/v1/desktop/auth/session'), 401, 'Refresh replay revokes family');
    expected(await native(c, 'POST', '/api/v1/desktop/auth/revoke', {}), 200, 'Native revoke');
    expected(await native(c, 'GET', '/api/v1/desktop/auth/session'), 401, 'Revoked native identity denied');
    expected(await web(owner, 'GET', '/api/v1/me'), 200, 'Native logout does not revoke browser session');
    checks.push('Refresh rotates credentials while preserving managed identity; replay revokes family; native logout leaves browser identity intact');

    const finalShared = dbJson("SELECT json_build_object('project',(SELECT status FROM workspace.projects WHERE id=" + q(fixture.project_id) + "),"
      + "'membership',(SELECT status FROM org.organization_memberships WHERE organization_id=" + q(fixture.organization_id) + " AND user_id=" + q(editor.id) + "),"
      + "'grant',(SELECT role FROM org.resource_grants WHERE id=" + q(fixture.editor_grant_id) + "),"
      + "'revoked',(SELECT revoked_at FROM org.resource_grants WHERE id=" + q(fixture.editor_grant_id) + "));");
    assert.deepEqual(finalShared, beforeShared);
    const receipt = { status: 'passed', started_at: started, completed_at: new Date().toISOString(), checks, concurrent_statuses: results.map(r => r.status), source_id: sourceId, distinct_native_fixture_devices: true, shared_permissions_restored: true, source_changesets_delta: after.changesets - before.changesets };
    writeFileSync(output, JSON.stringify(receipt, null, 2) + '\n', { mode: 0o600 });
    console.log(JSON.stringify({ status: 'passed', checks: checks.length, concurrent_statuses: receipt.concurrent_statuses, changesets_added: receipt.source_changesets_delta }));
  } catch (error) {
    writeFileSync(output, JSON.stringify({ status: 'failed', phase, last_response: lastResponse, started_at: started, checks, completed_at: new Date().toISOString() }, null, 2) + '\n', { mode: 0o600 });
    throw error;
  }
}
try {
  guardDatabase();
  if (mode === 'prepare') await prepare();
  else await audit();
} catch {
  console.error('Desktop API ' + mode + ' failed at ' + phase + '; inspect the private sanitized receipt.');
  process.exitCode = 1;
} finally {
  if (sessionsToRevoke.length) {
    try {
      psql('UPDATE identity.web_sessions SET revoked_at=clock_timestamp() WHERE id IN (' + sessionsToRevoke.map(id => q(uuid(id))).join(',') + ');');
    } catch {
      console.error('Disposable audit session cleanup failed.');
      process.exitCode = 1;
    }
  }
}
