import assert from "node:assert/strict";
import test from "node:test";
import {fieldBounds, fieldLayer, currentPackage, boundedBytes} from "./field-profile.ts";
import {makeRecord, sha256} from "../../../../web-next/src/workbenches/features/offline/offline-store.ts";

test("AOI uses native coordinate bounds, finite numbers and strictly positive area", () => {
  assert.deepEqual(fieldBounds(["0", "-1", "1", "1"], 4326), {min_x:0,min_y:-1,max_x:1,max_y:1});
  assert.ok(fieldBounds(["1000","2000","1500","2500"],5899));
  for (const coords of [["","0","1","2"],["0","0","Infinity","2"],["1","0","1","2"],["0","-91","1","2"]]) {
    assert.equal(fieldBounds(coords,4326), null);
  }
});
test("expired, revoked or unfamiliar package profiles are locked", () => {
  const p = {profile:"standard_pwa", revoked_at:null, expires_at:new Date(10000).toISOString()};
  assert.ok(currentPackage(p,9999));
  for (const v of [{...p,revoked_at:"now"},{...p,profile:"managed"},{...p,expires_at:"invalid"}]) assert.ok(!currentPackage(v,1));
  assert.ok(!currentPackage(p,10000));
});
test("field issuance needs both writable and offline capabilities for the same project source", () => {
  const capability = name => ({name, available:true, actor_authorized:true, technical_supported:true});
  const layer = {organization_id:"org",project_id:"p",source_id:"s",lifecycle:"active",
    source:{id:"s",organization_id:"org",project_id:"p",kind:"manual",lifecycle:"active",validation_state:"ready",
      stored_crs:{code:4326},schema:{dimensions:"XY",geometry_family:"Point"}},capabilities:[capability("edit"),capability("offline")]};
  assert.ok(fieldLayer(layer,"org","p"));
  assert.equal(fieldLayer({...layer,capabilities:[capability("edit")]},"org","p"),false);
  assert.equal(fieldLayer({...layer,capabilities:[capability("edit"),{...capability("offline"),actor_authorized:false}]},"org","p"),false);
  assert.equal(fieldLayer(layer,"org","other"),false);
});
test("both declared and streamed lengths are bounded before retaining bytes", async () => {
  assert.equal((await boundedBytes(new Response("123"), 3)).byteLength,3);
  await assert.rejects(boundedBytes(new Response("1234"),3));
  await assert.rejects(boundedBytes(new Response("1",{headers:{"content-length":"10000"}}),3));
});
test("field download verifies both hashes and the actor, project and layer revision before export", async () => {
  const snapshot = {version:1,fields:[],features:[],geometry_family:"Point",crs_code:4326,
    package_id:"pkg",actor_id:"actor",organization_id:"org",project_id:"project",layer_id:"layer",
    source_id:"source",content_revision:"r2",schema_revision:"s1",expires_at:new Date(Date.now()+60000).toISOString()};
  const bytes = await boundedBytes(new Response(JSON.stringify(snapshot)),1024);
  const gpkg = await boundedBytes(new Response("SQLite format 3\0"),1024);
  const pin = {layer_id:"layer",source_id:"source",content_revision:"r2",schema_revision:"s1",snapshot_sha256:await sha256(bytes)};
  const pkg = {id:"pkg", name:"Field", profile:"standard_pwa", revoked_at:null, expires_at:snapshot.expires_at,
    feature_count:0,crs_code:4326,layer_pins:[pin],byte_size:gpkg.byteLength,sha256:await sha256(gpkg)};
  assert.equal((await makeRecord(pkg,bytes,gpkg,"actor","org","project")).id,"pkg");
  await assert.rejects(makeRecord(pkg,bytes,gpkg,"different","org","project"));
  await assert.rejects(makeRecord(pkg,bytes,gpkg,"actor","org","different"));
  await assert.rejects(makeRecord({...pkg,layer_pins:[{...pin,content_revision:"r1"}]},bytes,gpkg,"actor","org","project"));
  await assert.rejects(makeRecord({...pkg,sha256:"a".repeat(64)},bytes,gpkg,"actor","org","project"));
});
