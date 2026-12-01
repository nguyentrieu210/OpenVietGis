/** Seed an empty, isolated PostGIS acceptance database with real human sessions.
 * Runtime authentication, CSRF, project permissions and RLS remain unchanged.
 * This bootstrap does not qualify an external identity provider.
 */
import { createHash, randomBytes, randomUUID } from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, realpathSync, writeFileSync } from 'node:fs';
import { dirname, isAbsolute, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

process.umask(0o077);
const repo = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
const container = 'ovg083-real-sync-db';
const require = (ok, message) => { if (!ok) throw new Error(message); };
function parseUrl(value) {
  try { return new URL(value); } catch { throw new Error('Invalid private fixture URL configuration'); }
}
function origin(value) {
  const u = parseUrl(value);
  require(u.protocol === 'http:' && u.hostname === '127.0.0.1' && Number(u.port) >= 1024
    && !u.username && !u.password && u.pathname === '/' && !u.search && !u.hash,
  'Acceptance requires an explicit loopback HTTP origin');
  return u.origin;
}
function dsn(value, role) {
  const u = parseUrl(value);
  require(u.protocol === 'postgresql:' && u.hostname === '127.0.0.1' && u.port === '54332'
    && u.pathname === '/openvietgis_test' && u.username === role && u.password
    && !u.search && !u.hash, 'Refusing a database outside dedicated loopback54332/openvietgis_test');
  require(!['PGHOSTADDR','PGSERVICE','PGSERVICEFILE'].some(k => process.env[k]), 'Refusing libpq target overrides');
  return u;
}
function docker(args, options = {}) {
  const result = spawnSync('docker', args, { encoding:'utf8', timeout:30_000, ...options });
  if (result.status !== 0) throw new Error('Isolated database command failed; inspect private runtime logs');
  return result.stdout.trim();
}
function inspect() {
  const observed = JSON.parse(docker(['inspect', container, '--format',
    '{"running":{{.State.Running}},"task":{{json (index .Config.Labels "ovg.task")}},"ports":{{json .HostConfig.PortBindings}},"image":{{json .Image}}}']));
  require(observed.running && observed.task === '083-real-sync', 'Expected owned acceptance database container');
  require(JSON.stringify(observed.ports['5432/tcp']) === JSON.stringify([{HostIp:'127.0.0.1',HostPort:'54332'}]), 'Database must bind only loopback54332');
  return observed;
}
function psql(sql, runtime) {
  const args = ['exec','-i'];
  let env = process.env;
  if (runtime) {
    args.push('--env','PGPASSWORD');
    env = {...process.env, PGPASSWORD:decodeURIComponent(runtime.password)};
  }
  args.push(container, 'psql', '-XAt', '--set', 'ON_ERROR_STOP=1', '-U', runtime ? 'openvietgis_runtime' : 'openvietgis', '-d', 'openvietgis_test');
  if (runtime) args.push('-h','127.0.0.1');
  return docker(args, {input:sql, env});
}
function outputPath() {
  const value = process.env.OVG_OFFLINE_TEST_FIXTURE;
  require(value && isAbsolute(value), 'An absolute private fixture path is required');
  mkdirSync(dirname(value), {recursive:true,mode:0o700});
  const actual = resolve(realpathSync(dirname(value)), value.split('/').at(-1));
  const rel = relative(realpathSync(repo), actual);
  require(rel.startsWith('../') && isAbsolute(actual), 'Fixture secrets must be outside the repository');
  return actual;
}
const q = value => "'" + String(value).replaceAll("'", "''") + "'";
function seed() {
  dsn(process.env.OVG_OFFLINE_TEST_DATABASE_URL, 'openvietgis');
  const runtime = dsn(process.env.OVG_OFFLINE_TEST_RUNTIME_URL, 'openvietgis_runtime');
  const output = outputPath();
  const receiptPath = resolve(dirname(output), 'seed-receipt.json');
  require(!existsSync(output) && !existsSync(receiptPath), 'Refusing to overwrite an existing fixture');
  const web = origin(process.env.OVG_OFFLINE_TEST_WEB_URL);
  const api = origin(process.env.OVG_OFFLINE_TEST_API_URL);
  require(web !== api, 'Web and API acceptance origins must be distinct');
  const target = inspect();
  const role = JSON.parse(psql("SELECT json_build_object('database',current_database(),'role',session_user,'super',rolsuper,'createdb',rolcreatedb,'createrole',rolcreaterole,'inherit',rolinherit,'bypassrls',rolbypassrls) FROM pg_roles WHERE rolname=session_user;", runtime));
  require(role.database === 'openvietgis_test' && role.role === 'openvietgis_runtime'
    && ['super','createdb','createrole','inherit','bypassrls'].every(k => role[k] === false),
  'All restricted runtime role flags must be preserved');
  const now = new Date().toISOString();
  const expires = new Date(Date.now()+8*3600_000).toISOString();
  const actors = ['owner','editor','outsider'].map(role => {
    const id = randomUUID(), link = randomUUID(), session = randomUUID();
    const secret = 'ovg_s_'+randomBytes(32).toString('base64url');
    return {id,link,session,role,digest:createHash('sha256').update(secret).digest('hex'),session_cookie:`ovgs_${session.replaceAll('-','')}.${secret}`};
  });
  const [org,project,workspace,otherOrg,otherProject,otherWorkspace,member,grant] = Array.from({length:8},randomUUID);
  const sql = ["BEGIN;", "DO $$ BEGIN IF current_database()<>'openvietgis_test' OR session_user<>'openvietgis' OR EXISTS(SELECT 1 FROM identity.users) OR EXISTS(SELECT 1 FROM org.organizations) THEN RAISE EXCEPTION 'Refusing nonempty or unexpected test database'; END IF; END $$;"];
  for (const a of actors) {
    const label = 'Offline acceptance '+a.role, email = a.role+'@offline-acceptance.example.test';
    sql.push(`INSERT INTO identity.users (id,display_name,email_snapshot,status,created_at,updated_at) VALUES (${q(a.id)},${q(label)},${q(email)},'active',${q(now)},${q(now)});`);
    sql.push(`INSERT INTO identity.identity_links (id,user_id,issuer,subject,email_snapshot,email_verified,display_name_snapshot,created_at) VALUES (${q(a.link)},${q(a.id)},'https://offline-acceptance.example.test',${q(a.id)},${q(email)},true,${q(label)},${q(now)});`);
    sql.push(`INSERT INTO identity.web_sessions (id,user_id,identity_link_id,secret_hash,issued_at,expires_at) VALUES (${q(a.session)},${q(a.id)},${q(a.link)},decode(${q(a.digest)},'hex'),${q(now)},${q(expires)});`);
  }
  for (const [oid,pid,wid,owner] of [[org,project,workspace,actors[0]],[otherOrg,otherProject,otherWorkspace,actors[2]]]) {
    const label = 'Offline acceptance '+owner.role, slug = 'offline-'+oid;
    sql.push(`INSERT INTO org.organizations (id,name,slug,status,created_by_actor_type,created_by_actor_id,created_at,updated_at) VALUES (${q(oid)},${q(label)},${q(slug)},'active','human',${q(owner.id)},${q(now)},${q(now)});`);
    sql.push(`INSERT INTO org.organization_memberships (id,organization_id,user_id,role,status,created_at,activated_at) VALUES (${q(randomUUID())},${q(oid)},${q(owner.id)},'owner','active',${q(now)},${q(now)});`);
    sql.push(`INSERT INTO workspace.workspaces (id,organization_id,name,slug,status,created_by_actor_type,created_by_actor_id,created_at,updated_at) VALUES (${q(wid)},${q(oid)},${q(label)},${q(slug)},'active','human',${q(owner.id)},${q(now)},${q(now)});`);
    sql.push(`INSERT INTO workspace.projects (id,organization_id,workspace_id,name,slug,status,created_by_actor_type,created_by_actor_id,created_at,updated_at) VALUES (${q(pid)},${q(oid)},${q(wid)},${q(label)},${q(slug)},'active','human',${q(owner.id)},${q(now)},${q(now)});`);
  }
  sql.push(`INSERT INTO org.organization_memberships (id,organization_id,user_id,role,status,created_at,activated_at) VALUES (${q(member)},${q(org)},${q(actors[1].id)},'member','active',${q(now)},${q(now)});`);
  sql.push(`INSERT INTO org.resource_grants (id,organization_id,subject_kind,membership_id,scope_kind,project_id,role,created_at,created_by_actor_type,created_by_actor_id) VALUES (${q(grant)},${q(org)},'membership',${q(member)},'project',${q(project)},'editor',${q(now)},'human',${q(actors[0].id)});`);
  sql.push(`UPDATE platform.installation_state SET initialized_at=${q(now)},initial_organization_id=${q(org)},initialized_by_user_id=${q(actors[0].id)},updated_at=${q(now)} WHERE singleton_key='installation';`);
  sql.push("SELECT json_build_object('migration_heads',(SELECT json_agg(version_num) FROM alembic_version),'postgis',postgis_full_version());",'COMMIT;');
  const lines = psql(sql.join('\n')).split('\n');
  const dbReceipt = JSON.parse(lines.find(l => l.startsWith('{')));
  const fixture = {web_base_url:web,api_base_url:api,organization_id:org,project_id:project,
    actors:actors.slice(0,2).map(({id,role,session_cookie}) => ({id,role,session_cookie})),
    outsider:{id:actors[2].id,session_cookie:actors[2].session_cookie,organization_id:otherOrg,project_id:otherProject},editor_grant_id:grant};
  fixture.actors[1].grant_id = grant;
  writeFileSync(output,JSON.stringify(fixture,null,2)+'\n',{flag:'wx',mode:0o600});
  const receipt = {...dbReceipt,database:'openvietgis_test',loopback_port:54332,db_image:target.image,actor_count:3,organization_count:2,distinct_project_actors:true,runtime_role_restricted:true,seeded_at:now};
  writeFileSync(receiptPath,JSON.stringify(receipt,null,2)+'\n',{flag:'wx',mode:0o600});
  console.log(JSON.stringify(receipt));
}
async function verify() {
  const fixture = JSON.parse(readFileSync(outputPath(),'utf8'));
  const api = origin(fixture.api_base_url);
  const checks = [];
  for (const actor of [...fixture.actors,fixture.outsider]) {
    const headers = {Cookie:'ovg_session='+actor.session_cookie};
    const meResponse = await fetch(api+'/api/v1/me',{headers,signal:AbortSignal.timeout(10_000)});
    require(meResponse.status === 200, 'Real session authentication failed');
    require((await meResponse.json()).id === actor.id,'Actual server authenticated wrong actor');
    const csrfResponse = await fetch(api+'/api/v1/auth/csrf',{headers,signal:AbortSignal.timeout(10_000)});
    require(csrfResponse.status === 200 && (await csrfResponse.json()).token,'Actual server CSRF context missing');
    checks.push({actor_id:actor.id,me:200,csrf:200});
  }
  console.log(JSON.stringify({api_origin:api,authenticated_distinct_sessions:checks}));
}
try {
  if (process.argv.slice(2).join(' ') === 'verify') await verify();
  else if (process.argv.length === 2) seed();
  else throw new Error('usage: node seed-fixture.mjs [verify]');
} catch (error) {
  console.error(error instanceof Error ? error.message : 'Private fixture setup failed');
  process.exitCode = 1;
}
