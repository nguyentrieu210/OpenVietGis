/** Actual Rust HTTP + isolated PostGIS audit for receipt concurrency and scope.
 * Uses only its own newly created layer. No API route or response is mocked.
 */
import assert from 'node:assert/strict';
import { createHash, randomUUID } from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, isAbsolute, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

process.umask(0o077);
const fixturePath = process.env.OVG_OFFLINE_TEST_FIXTURE;
assert.ok(fixturePath && isAbsolute(fixturePath), 'Private fixture path required');
const fixture = JSON.parse(readFileSync(fixturePath,'utf8'));
const api = new URL(fixture.api_base_url);
assert.equal(api.protocol,'http:'); assert.equal(api.hostname,'127.0.0.1');
assert.ok(Number(api.port)>=1024 && !api.username && !api.password && api.pathname==='/' && !api.search && !api.hash);
const repo = resolve(dirname(fileURLToPath(import.meta.url)),'../..');
const output = process.env.OVG_OFFLINE_TEST_SERVER_RECEIPT ?? resolve(dirname(fixturePath),'server-audit.json');
assert.ok(isAbsolute(output) && relative(repo,output).startsWith('../'),'Evidence must be outside repository');
const uuid = value => { assert.match(value,/^[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/); return value; };
const org = uuid(fixture.organization_id), project = uuid(fixture.project_id);
const base = `/api/v1/organizations/${org}/projects/${project}`;
const owner = fixture.actors[0], editor = fixture.actors[1];
const checks = [];
const started = new Date().toISOString();
const jsonCopy = value => JSON.parse(JSON.stringify(value));
async function request(actor, method, path, body) {
  const headers = {Cookie:'ovg_session='+actor.session_cookie};
  if (body !== undefined) headers['Content-Type']='application/json';
  if (method !== 'GET') headers['x-openvietgis-csrf']=actor.csrf;
  const r = await fetch(new URL(path,api),{method,headers,...(body===undefined?{}:{body:JSON.stringify(body)}),signal:AbortSignal.timeout(45_000)});
  const text = await r.text();
  let content;
  try { content=text ? JSON.parse(text):null; } catch { content=null; }
  return {status:r.status,body:content};
}
async function authenticated(actor) {
  const r = await request(actor,'GET','/api/v1/me');
  assert.equal(r.status,200); assert.equal(r.body.id,actor.id);
  const c = await request(actor,'GET','/api/v1/auth/csrf');
  assert.equal(c.status,200); assert.equal(typeof c.body.token,'string');
  actor.csrf=c.body.token;
}
async function good(actor,method,path,body,status=200) {
  const result=await request(actor,method,path,body);
  assert.equal(result.status,status,`${method} ${path}: unexpected status (code=${result.body?.code ?? 'unknown'})`);
  return result.body;
}
const docker = (args,options={}) => {
  const result=spawnSync('docker',args,{encoding:'utf8',timeout:30_000,...options});
  assert.equal(result.status,0,'Isolated DB check failed');
  return result.stdout.trim();
};
const target=JSON.parse(docker(['inspect','ovg083-real-sync-db','--format','{"running":{{.State.Running}},"task":{{json (index .Config.Labels "ovg.task")}},"ports":{{json .HostConfig.PortBindings}}}']));
assert.equal(target.running,true); assert.equal(target.task,'083-real-sync');
assert.deepEqual(target.ports['5432/tcp'],[{HostIp:'127.0.0.1',HostPort:'54332'}]);
let sourceId;
function db() {
  uuid(sourceId);
  const sql=`SELECT json_build_object(
    'revision',(SELECT content_revision FROM spatial.data_sources WHERE id='${sourceId}'),
    'features',(SELECT COALESCE(json_agg(json_build_object('feature_id',feature_id,'attributes',attributes,'srid',ST_SRID(geometry),'x',ST_X(geometry),'y',ST_Y(geometry)) ORDER BY feature_id),'[]') FROM spatial.reference_features WHERE source_id='${sourceId}'),
    'changesets',(SELECT count(*) FROM editing.changesets WHERE source_id='${sourceId}'),
    'batches',(SELECT COALESCE(json_agg(json_build_object('id',b.id,'status',b.status,'changesets',b.applied_changeset_ids) ORDER BY b.created_at,b.id),'[]') FROM field.sync_batches b JOIN field.offline_packages p ON p.id=b.package_id WHERE p.layer_pins->0->>'source_id'='${sourceId}')
  );`;
  return JSON.parse(docker(['exec','-i','ovg083-real-sync-db','psql','-XAt','--set','ON_ERROR_STOP=1','-U','openvietgis','-d','openvietgis_test'],{input:sql}));
}
try {
  for (const actor of [owner,editor,fixture.outsider]) await authenticated(actor);
  assert.notEqual(owner.id,editor.id);
  checks.push('Three real opaque sessions authenticate with server CSRF');
  const manual=await good(owner,'POST',base+'/layers/manual',{operation_id:randomUUID(),name:'Real sync concurrency '+randomUUID(),geometry_family:'Point',fields:[{field_id:'fld_name',name:'Name',type:'text',nullable:false}]},201);
  const layerId=uuid(manual.layer_id); sourceId=uuid(manual.source_id);
  const current=()=>good(owner,'GET',base+'/layers/'+layerId);
  const layer=await current();
  await good(owner,'POST',base+'/sources/'+sourceId+'/changesets',{operation_id:randomUUID(),base_content_revision:layer.source.content_revision,base_schema_revision:layer.source.schema_revision,summary:'Synthetic real sync audit seed',operations:[{op_type:'create',feature_id:'audit_original',geometry:{type:'Point',coordinates:[106.65,10.75]},properties:{fld_name:'Original'}}]},201);
  const createPackage=name=>good(owner,'POST',base+'/field/packages',{name,layer_id:layerId,aoi_bbox:{min_x:106.5,min_y:10.6,max_x:106.8,max_y:10.9},ttl_hours:1,local_storage_confirmed:true},201);
  const pack=await createPackage('Concurrency exact retry');
  const pkgPath=base+'/field/packages/'+uuid(pack.id);
  const download=await fetch(new URL(pkgPath+'/download',api),{headers:{Cookie:'ovg_session='+owner.session_cookie},signal:AbortSignal.timeout(30_000)});
  assert.equal(download.status,200);
  const bytes=Buffer.from(await download.arrayBuffer());
  assert.equal(bytes.subarray(0,16).toString(),'SQLite format 3\0');
  assert.equal(createHash('sha256').update(bytes).digest('hex'),pack.sha256);
  const snapResponse=await fetch(new URL(pkgPath+'/snapshot',api),{headers:{Cookie:'ovg_session='+owner.session_cookie},signal:AbortSignal.timeout(30_000)});
  assert.equal(snapResponse.status,200);
  const snapshotBytes=Buffer.from(await snapResponse.arrayBuffer());
  assert.equal(createHash('sha256').update(snapshotBytes).digest('hex'),pack.layer_pins[0].snapshot_sha256);
  assert.equal(JSON.parse(snapshotBytes).features[0].feature_id,'audit_original');
  checks.push('Real GeoPackage and snapshot downloads match their pinned SHA256');
  const before=db();
  const createIntent={operation_id:randomUUID(),operations:[{op_type:'create',feature_id:'audit_local',client_operation_id:randomUUID(),geometry:{type:'Point',coordinates:[106.7,10.8]},properties:{fld_name:'Concurrent capture'}}]};
  const duplicated=await Promise.all(Array.from({length:8},()=>request(owner,'POST',pkgPath+'/sync',createIntent)));
  duplicated.forEach(r=>{assert.equal(r.status,201);assert.equal(r.body.status,'applied');assert.deepEqual(r.body,duplicated[0].body);});
  const applied=duplicated[0].body;
  assert.equal(applied.applied_changeset_ids.length,1);
  const expectedCore='field-core-'+createHash('sha256').update(`ovg-field-feature-v1:${owner.id}:${org}:${project}:${pack.id}:${sourceId}:${createIntent.operations[0].client_operation_id}`).digest('hex').slice(0,48);
  assert.equal(applied.operation_receipts[0].core_feature_id,expectedCore);
  const after=db();
  assert.equal(after.changesets,before.changesets+1); assert.equal(after.features.length,2); assert.equal(after.batches.length,1);
  const captured=after.features.find(f=>f.feature_id===expectedCore);
  assert.deepEqual(captured,{feature_id:expectedCore,attributes:{fld_name:'Concurrent capture'},srid:4326,x:106.7,y:10.8});
  assert.equal(after.batches[0].id,applied.id); assert.deepEqual(after.batches[0].changesets,applied.applied_changeset_ids);
  checks.push('Eight concurrent identical submissions return one receipt and apply exactly one PostGIS changeset');
  const changed=jsonCopy(createIntent); changed.operations[0].properties.fld_name='Changed identity intent';
  const rejected=await request(owner,'POST',pkgPath+'/sync',changed);
  assert.equal(rejected.status,409); assert.equal(rejected.body.code,'OPERATION_ID_CONFLICT');
  assert.deepEqual(db(),after);
  checks.push('Reused batch identity with changed content returns409 without changing features, revision, changesets or batches');
  for (const actor of [editor,fixture.outsider]) {
    for (const [method,suffix,body] of [['GET','/download',undefined],['GET','/snapshot',undefined],['POST','/sync',createIntent]]) {
      const result=await request(actor,method,pkgPath+suffix,body);
      assert.ok([403,404].includes(result.status),'Package must remain actor- and tenant-bound');
    }
  }
  assert.deepEqual(db(),after);
  checks.push('Same-project second actor and other-tenant actor cannot read or synchronize the owner package');
  const racePack=await createPackage('Concurrent altered payload');
  const racePath=base+'/field/packages/'+racePack.id;
  const raceA={operation_id:randomUUID(),operations:[{op_type:'update',feature_id:'audit_original',client_operation_id:randomUUID(),properties:{fld_name:'Race A'}}]};
  const raceB=jsonCopy(raceA); raceB.operations[0].properties.fld_name='Race B';
  const raced=await Promise.all([request(owner,'POST',racePath+'/sync',raceA),request(owner,'POST',racePath+'/sync',raceB)]);
  assert.deepEqual(raced.map(r=>r.status).sort(),[201,409]);
  const winner=raced.findIndex(r=>r.status===201);
  assert.equal(raced[winner].body.status,'applied');
  assert.equal(raced[1-winner].body.code,'OPERATION_ID_CONFLICT');
  const postRace=db();
  assert.equal(postRace.changesets,after.changesets+1);
  assert.equal(postRace.features.find(f=>f.feature_id==='audit_original').attributes.fld_name,winner===0?'Race A':'Race B');
  checks.push('Concurrent different payloads under one identity produce one winner and one409');
  const stale={operation_id:randomUUID(),operations:[{op_type:'update',feature_id:'audit_original',client_operation_id:randomUUID(),properties:{fld_name:'Stale overwrite'}}]};
  const conflict=await good(owner,'POST',racePath+'/sync',stale,201);
  assert.equal(conflict.status,'conflict'); assert.equal(conflict.applied_changeset_ids.length,0);
  assert.ok(conflict.operation_receipts.every(r=>r.status==='not_applied' && r.core_feature_id===null && r.changeset_id===null));
  const conflicted=db();
  assert.equal(conflicted.changesets,postRace.changesets); assert.equal(conflicted.revision,postRace.revision); assert.deepEqual(conflicted.features,postRace.features);
  assert.deepEqual(await good(owner,'POST',racePath+'/sync',stale,201),conflict);
  assert.deepEqual(db(),conflicted);
  checks.push('Stale package returns a durable conflict receipt; replay never overwrites current data');
  await good(owner,'POST',racePath+'/revoke');
  const revoked=await request(owner,'POST',racePath+'/sync',winner===0?raceA:raceB);
  assert.equal(revoked.status,403); assert.equal(revoked.body.code,'PACKAGE_INVALID');
  assert.deepEqual(db(),conflicted);
  checks.push('Revocation rejects even a known applied batch replay before exposing its receipt');
  const receipt={status:'passed',started_at:started,finished_at:new Date().toISOString(),api_origin:api.origin,source_id:sourceId,layer_id:layerId,concurrent_identical_requests:8,checks,independent_postgis:db(),scope:'Real Rust HTTP and restricted runtime PostGIS; synthetic seeded actors; no external IdP or physical-device qualification'};
  writeFileSync(output,JSON.stringify(receipt,null,2)+'\n',{mode:0o600});
  console.log(JSON.stringify({status:'passed',checks:checks.length,concurrent_identical_requests:8,source_id:sourceId,receipt:output}));
} catch(error) {
  writeFileSync(output,JSON.stringify({status:'failed',started_at:started,finished_at:new Date().toISOString(),checks,source_id:sourceId??null,error:String(error.message)},null,2)+'\n',{mode:0o600});
  console.error(String(error.message));
  process.exitCode=1;
}
