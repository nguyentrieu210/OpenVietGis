import assert from "node:assert/strict";
import test from "node:test";
import {matchesReceipt, validateInspection, canConfirmInspection, exportable, verifyGeoJsonBytes, reviewedFingerprint, validateDelegations} from "./TransferReceipt.ts";
import {createHash} from "node:crypto";

const org = "org", project = "project", sha = "a".repeat(64), fingerprint = "b".repeat(64);
const response = {
  asset: {id:"asset", organization_id:org, project_id:project, sha256:sha, byte_size:12, detected_format:"geojson"},
  inspection: {asset_sha256:sha, inspection_fingerprint:fingerprint, detected_format:"geojson", selected_member:"points",
    members:[{name:"points", eligible:true}], confirmable:true, sample_only:false, findings:[],
    requires_member_selection:false, requires_crs_resolution:false, requires_encoding_resolution:false,
    conversions:[{code:"CONVERT", requires_approval:true}], feature_count:1, fields:[], resolved_source_crs:4326, target_crs:4326}
};
test("inspection is bound to this upload, its scope and byte size", () => {
  assert.equal(validateInspection(response, org, project, sha, 12), response);
  for (const args of [[org,"elsewhere",sha,12],[org,project,fingerprint,12],[org,project,sha,13]]) {
    assert.throws(() => validateInspection(response, ...args));
  }
});
test("export eligibility includes nested source identity, project and actor authorization", () => {
  const capability = {name:"export", technical_supported:true, available:true, actor_authorized:true};
  const source = {id:"s", organization_id:org, project_id:project, lifecycle:"active", validation_state:"ready"};
  const layer = {id:"l",source_id:"s",organization_id:org,project_id:project,lifecycle:"active",source,capabilities:[capability]};
  assert.ok(exportable(layer,org,project));
  for (const change of [{source_id:"another"},{source:{...source,project_id:"elsewhere"}},{source:{...source,lifecycle:"retired"}},
    {capabilities:[{...capability,actor_authorized:false}]}]) assert.equal(exportable({...layer,...change},org,project),false);
});
test("a GeoJSON download requires the right bytes, MIME and SHA-256 on both receipts", async () => {
  const bytes = new TextEncoder().encode("{}").buffer;
  const hash = Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256",bytes)),n=>n.toString(16).padStart(2,"0")).join("");
  const artifact = {byte_size:2, sha256:hash, content_type:"application/geo+json"};
  const wire = {bytes, sha256:hash, contentType:"application/geo+json; charset=utf-8"};
  assert.equal((await verifyGeoJsonBytes(artifact,wire)).size,2);
  for (const change of [{bytes:new TextEncoder().encode("[]").buffer},{contentType:"application/json"},{sha256:sha}]) {
    await assert.rejects(() => verifyGeoJsonBytes(artifact,{...wire,...change}));
  }
});
test("fingerprint binds approved conversion codes, Unicode layer name and exact schedule", async () => {
  const intent={kind:"import",body:{approved_conversions:["Z","A"],inspection_fingerprint:"abc",source_name:"Đ",layer_name:"Đ",scheduled_at:"2026-12-06T07:00:00.000Z"}};
  const wire=String.raw`{"approved_conversions":["A","Z"],"inspection_fingerprint":"abc","layer_name":"\u0110","scheduled_at":"2026-12-06T07:00:00Z","source_name":"\u0110"}`;
  assert.equal(await reviewedFingerprint(intent),createHash("sha256").update(wire).digest("hex"));
});
test("staged delegations bind to the scheduled job and cannot advertise execution", () => {
  const job={id:"j",operation_id:"op",source_asset_id:"s",request_fingerprint:sha,scheduled_at:"2026-12-06T07:00:00Z",
    inspection_report:{inspection_fingerprint:fingerprint,asset_sha256:sha}};
  const grant={grant_id:"g",organization_id:org,project_id:project,job_id:"j",operation_id:"op",source_asset_id:"s",request_fingerprint:sha,
    inspection_fingerprint:fingerprint,source_sha256:sha,not_before:job.scheduled_at};
  const list={execution_supported:false,items:[{execution_supported:false,grant,revoked_at:null}]};
  assert.equal(validateDelegations(list,job,org,project),list.items);
  assert.throws(()=>validateDelegations({...list,execution_supported:true},job,org,project));
  assert.throws(()=>validateDelegations(list,{...job,source_asset_id:"other"},org,project));
});
test("only a full resolved inspection with explicit loss approval can publish", () => {
  assert.equal(canConfirmInspection(response.inspection, []),false);
  assert.equal(canConfirmInspection(response.inspection, ["CONVERT"]),true);
  for (const change of [{sample_only:true},{requires_crs_resolution:true},{members:[]},{findings:[{severity:"error"}]}]) {
    assert.equal(canConfirmInspection({...response.inspection,...change}, ["CONVERT"]),false);
  }
});
test("recovery checks intent, scope and published output before notifying the map", () => {
  const pin = {kind:"import", op:"op", subject:"asset", fingerprint};
  const job = {kind:"import",operation_id:"op",organization_id:org,project_id:project,source_asset_id:"asset",
    inspection_report:{inspection_fingerprint:fingerprint},status:"succeeded",target_source_id:"source",target_layer_id:"layer"};
  assert.ok(matchesReceipt(job, pin, org, project));
  for (const change of [{operation_id:"duplicate"},{source_asset_id:"other"},{organization_id:"other"},{target_layer_id:null},{inspection_report:{}}]) {
    assert.equal(matchesReceipt({...job,...change},pin,org,project),false);
  }
});
