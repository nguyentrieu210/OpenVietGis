import assert from "node:assert/strict";
import test from "node:test";
import {currentProjectGrants, canMerge, assignmentState, appendBranchAttribute} from "./policy.ts";

test("project access excludes unrelated and inherited grants before allowing revoke", () => {
  const current = {id: "g", organization_id: "o", scope_kind: "project", project_id: "p"};
  assert.deepEqual(currentProjectGrants([
    current, {...current, organization_id: "other"}, {...current, project_id: "other"},
    {...current, scope_kind: "organization"}, {...current, revoked_at: "2026-01-01"}
  ], "o", "p"), [current]);
});

test("merge requires the exact approved draft, known base and current owner", () => {
  const b = {status:"open", owner_id:"u", operations:[{}], draft_revision:3, review_required:true,
    review_status:"approved", reviewed_draft_revision:3, reviewed_content_revision:"v5", base_content_revision:"v5"};
  assert.equal(canMerge(b, "u", "v5"), true);
  assert.equal(canMerge(b, "v", "v5"), false);
  assert.equal(canMerge({...b, draft_revision:4}, "u", "v5"), false);
  assert.equal(canMerge(b, "u", "v6"), false);
  assert.equal(canMerge({...b, review_status:"pending"}, "u", "v5"), false);
});

test("invalid or elapsed assignment bounds never appear current", () => {
  const now = Date.parse("2026-12-04T00:00Z");
  assert.equal(assignmentState({valid_from:null, valid_until:null}, now), "active");
  assert.equal(assignmentState({valid_from:null, valid_until:"2026-12-04T00:00Z"}, now), "expired");
  assert.equal(assignmentState({valid_from:"2026-12-05T00:00Z", valid_until:null}, now), "scheduled");
  assert.equal(assignmentState({valid_from:null, valid_until:"bad"}, now), "unknown");
});

test("attribute draft preserves all previous operations and other fields and enforces the observed revision", () => {
  const other = {op_type:"update", feature_id:"a", properties:{name:"previous"}};
  const branch = {operations:[other], status:"open", draft_revision:7, owner_id:"me"};
  const input = {branch, actor:"me", revision:7, feature:"b", field:"name", edit:"new",
    attributes:{name:"old", count:0}, limit:3};
  assert.deepEqual(appendBranchAttribute(input), [other, {op_type:"update", feature_id:"b", properties:{name:"new", count:0}}]);
  assert.deepEqual(branch.operations, [other]);
  for (const changed of [{revision:6}, {actor:"other"}, {feature:"a"}, {field:"missing"}, {limit:1}, {edit:"old"}]) {
    assert.throws(() => appendBranchAttribute({...input, ...changed}));
  }
});
