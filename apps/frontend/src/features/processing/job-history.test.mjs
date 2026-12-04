import {test} from "node:test";
import assert from "node:assert/strict";
import {belongsToProject, matchesSubmission, sameAttempt, retryableAttempt, sameJob} from "./job-history.ts";

const failed = {id: "job", operation_id: "op", algorithm_id: "clip", status: "failed",
  attempt_count: 1, output_name: "clip", input_refs: {input_source_id: "a", overlay_source_id: "b"}};

test("historical rows and receipts require both Rust wire scope IDs", () => {
  const receipt = {...failed, organization_id: "tenant", project_id: "site"};
  assert.equal(belongsToProject(receipt, "tenant", "site"), true);
  assert.equal(belongsToProject(receipt, "tenant", "other"), false);
  assert.equal(belongsToProject(receipt, "other", "site"), false);
  assert.equal(belongsToProject(failed, "tenant", "site"), false);
});

test("retry requires the reviewed failed attempt and excludes recovery quarantine", () => {
  assert.equal(retryableAttempt(failed), true);
  for (const status of ["succeeded", "running", "queued", "cancelled"]) {
    assert.equal(retryableAttempt({...failed, status}), false);
  }
  assert.equal(retryableAttempt({...failed, error_code: "RECOVERY_QUARANTINED"}), false);
  assert.equal(sameAttempt(failed, {...failed, attempt_count: 2}), false);
  assert.equal(sameAttempt(failed, {...failed, status: "running"}), false);
});

test("receipts must preserve operation identity and every source pin", () => {
  assert.equal(sameJob(failed, {...failed, input_refs: {overlay_source_id: "b", input_source_id: "a"}}), true);
  for (const change of [{id: "other"}, {operation_id: "other"}, {algorithm_id: "union"},
    {output_name: "other"}, {input_refs: {input_source_id: "b"}}]) {
    assert.equal(sameJob(failed, {...failed, ...change}), false);
  }
});

test("recovery checks both input layers and the submitted parameter values", () => {
  const request = {input_layer_id: "a", overlay_layer_id: null, parameters: {distance_meters: 30, quad_segs: 8}};
  const job = {input_refs: {input_layer_id: "a"}, parameters: {quad_segs: 8, distance_meters: 30}};
  assert.equal(matchesSubmission(job, request), true);
  assert.equal(matchesSubmission(job, {...request, overlay_layer_id: "b"}), false);
  assert.equal(matchesSubmission(job, {...request, parameters: {distance_meters: 20, quad_segs: 8}}), false);
  assert.equal(matchesSubmission({...job, status: "succeeded"}, request), false);
  assert.equal(matchesSubmission({...job, status: "succeeded", output_layer_id: "out", output_source_id: "src"}, request), true);
});
