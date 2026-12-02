import {describe, expect, it, vi} from "vitest";
import {ApiClient, ApiError} from "../src/http";
import {
  acquireFeatureLease, listFeatureLeases, releaseFeatureLease,
  archiveBranch, assignRegion, closeBranch, compareBranch, createBranch, createRegion, decideBranchReview,
  getBranch, getFeatureVersions, grantRegion, listBranches, listRegions, mergeBranch, rebaseBranch,
  rejectBranch, reopenBranch, requestBranchReview, saveBranchDraft, transferBranch, unassignRegion,
  updateRegion,
} from "../src/collaboration-lifecycle";

const root = "https://example.test/api/v1/organizations/org/projects/proj";

function recorder(status = 200, body: unknown = {}) {
  const fetchMock = vi.fn<typeof fetch>(async () =>
    status === 204 ? new Response(null, {status}) : Response.json(body, {status}));
  const client = new ApiClient({baseUrl: "https://example.test/api/v1", fetchImpl: fetchMock});
  return {fetchMock, client};
}

const csrfOf = (call: Parameters<typeof fetch> | undefined) =>
  new Headers(call?.[1]?.headers).get("x-openvietgis-csrf");

describe("single feature lease callers", () => {
  it("use the edit-locks paths with CSRF on writes", async () => {
    const {fetchMock, client} = recorder();
    const body = {source_id: "src", feature_id: "f1", token: "tok"};
    await listFeatureLeases(client, "org", "proj");
    await acquireFeatureLease(client, "org", "proj", "csrf", body);
    await releaseFeatureLease(client, "org", "proj", "csrf", body);
    expect(fetchMock.mock.calls.map(call => call[0])).toEqual([
      root + "/collaboration/edit-locks",
      root + "/collaboration/edit-locks",
      root + "/collaboration/edit-locks/release",
    ]);
    expect(fetchMock.mock.calls.map(call => call[1]?.method)).toEqual([undefined, "POST", "POST"]);
    expect(csrfOf(fetchMock.mock.calls[1])).toBe("csrf");
    expect(JSON.parse(String(fetchMock.mock.calls[2]?.[1]?.body))).toEqual(body);
  });
});

describe("branch, feature-version and region callers", () => {
  it("use the Rust API paths, methods, CSRF and bodies", async () => {
    const {fetchMock, client} = recorder();
    await listBranches(client, "org", "proj", {sourceId: "src", includeArchived: true});
    await requestBranchReview(client, "org", "proj", "br", "csrf", {expected_draft_revision: 2, reviewer_user_id: "u"});
    await mergeBranch(client, "org", "proj", "br", "csrf", {expected_draft_revision: 2, rebase_policy: "independent-features-v1"});
    await getFeatureVersions(client, "org", "proj", "src", "csrf", ["f1"]);
    await updateRegion(client, "org", "proj", "reg", "csrf", {expected_boundary_revision: 1, status: "active"});
    expect(fetchMock.mock.calls.map(call => call[0])).toEqual([
      root + "/editing/branches?source_id=src&include_archived=true",
      root + "/editing/branches/br/review",
      root + "/editing/branches/br/merge",
      root + "/sources/src/feature-versions",
      root + "/access/regions/reg",
    ]);
    expect(fetchMock.mock.calls.map(call => call[1]?.method)).toEqual([undefined, "POST", "POST", "POST", "PATCH"]);
    for (const index of [1, 2, 3, 4]) {
      expect(csrfOf(fetchMock.mock.calls[index])).toBe("csrf");
    }
    expect(JSON.parse(String(fetchMock.mock.calls[2]?.[1]?.body))).toEqual({
      expected_draft_revision: 2, rebase_policy: "independent-features-v1",
    });
  });

  it("covers the whole branch lifecycle on /editing/branches", async () => {
    const {fetchMock, client} = recorder();
    await createBranch(client, "org", "proj", "csrf", {source_id: "s1", name: "review"});
    await getBranch(client, "org", "proj", "b/1");
    await saveBranchDraft(client, "org", "proj", "b1", "csrf", {expected_draft_revision: 1, operations: []});
    await compareBranch(client, "org", "proj", "b1");
    await rebaseBranch(client, "org", "proj", "b1", "csrf", {expected_draft_revision: 1, expected_current_content_revision: "r"});
    await decideBranchReview(client, "org", "proj", "b1", "csrf", {decision: "approved"});
    await reopenBranch(client, "org", "proj", "b1", "csrf");
    await transferBranch(client, "org", "proj", "b1", "csrf", "u2");
    const base = `${root}/editing/branches`;
    expect(fetchMock.mock.calls.map(call => call[0])).toEqual([
      base, `${base}/b%2F1`, `${base}/b1/draft`, `${base}/b1/compare`, `${base}/b1/rebase`,
      `${base}/b1/review/decide`, `${base}/b1/reopen`, `${base}/b1/transfer`,
    ]);
    expect(fetchMock.mock.calls.map(call => call[1]?.method)).toEqual([
      "POST", undefined, "PUT", undefined, "POST", "POST", "POST", "POST",
    ]);
    expect(csrfOf(fetchMock.mock.calls[2])).toBe("csrf");
  });

  it("the draft CRS declaration is sent by the client on save, re-pin and merge", async () => {
    const {fetchMock, client} = recorder();
    await saveBranchDraft(client, "org", "proj", "b1", "csrf", {expected_draft_revision: 1, operations: [], acknowledge_native_crs: 9210});
    await rebaseBranch(client, "org", "proj", "b1", "csrf", {expected_draft_revision: 1, expected_current_content_revision: "r", acknowledge_native_crs: 9210});
    await mergeBranch(client, "org", "proj", "b1", "csrf", {expected_draft_revision: 1, acknowledge_native_crs: 9210});
    for (const call of fetchMock.mock.calls) {
      expect(JSON.parse(String(call[1]?.body))).toMatchObject({acknowledge_native_crs: 9210});
    }
  });

  it("close, reject and archive are body-less POSTs with CSRF", async () => {
    const ok = recorder(204);
    await closeBranch(ok.client, "org", "proj", "b1", "csrf");
    await rejectBranch(ok.client, "org", "proj", "b1", "csrf", "no");
    await archiveBranch(ok.client, "org", "proj", "b1", "csrf");
    expect(ok.fetchMock.mock.calls.map(call => call[0])).toEqual([
      `${root}/editing/branches/b1/close`, `${root}/editing/branches/b1/reject`,
      `${root}/editing/branches/b1/archive`,
    ]);
    expect(ok.fetchMock.mock.calls.map(call => call[1]?.method)).toEqual(["POST", "POST", "POST"]);
    expect(ok.fetchMock.mock.calls.every(call => csrfOf(call) === "csrf")).toBe(true);
  });

  it("a failed merge keeps the typed error so the caller keeps its draft", async () => {
    const stale = recorder(409, {code: "STALE_REVISION", message: "stale base"});
    await expect(mergeBranch(stale.client, "org", "proj", "b1", "csrf", {expected_draft_revision: 1}))
      .rejects.toMatchObject({status: 409});
  });

  it("region calls use access/regions; assignment never grants, grant is explicit", async () => {
    const {fetchMock, client} = recorder();
    const boundary = {type: "Polygon", coordinates: [[[105, 20], [106, 20], [106, 21], [105, 20]]]};
    await listRegions(client, "org", "proj");
    await createRegion(client, "org", "proj", "csrf", {code: "R1", name: "North", boundary});
    await assignRegion(client, "org", "proj", "r1", "csrf", {user_id: "u1"});
    await grantRegion(client, "org", "proj", "r1", "csrf", {group_id: "g1", layer_id: "l1", actions: ["read"]});
    expect(fetchMock.mock.calls.map(call => call[0])).toEqual([
      `${root}/access/regions`, `${root}/access/regions`,
      `${root}/access/regions/r1/assignments`, `${root}/access/regions/r1/grants`,
    ]);
    expect(fetchMock.mock.calls.map(call => call[1]?.method)).toEqual([undefined, "POST", "POST", "POST"]);
    expect(csrfOf(fetchMock.mock.calls[3])).toBe("csrf");
  });

  it("unassigns with DELETE and surfaces a stale boundary refusal", async () => {
    const ok = recorder(204);
    await unassignRegion(ok.client, "org", "proj", "r1", "a/1", "csrf");
    expect(ok.fetchMock.mock.calls[0]?.[0]).toBe(`${root}/access/regions/r1/assignments/a%2F1`);
    expect(ok.fetchMock.mock.calls[0]?.[1]?.method).toBe("DELETE");
    const denied = recorder(409, {detail: "stale boundary revision"});
    await expect(updateRegion(denied.client, "org", "proj", "r1", "csrf", {expected_boundary_revision: 1}))
      .rejects.toBeInstanceOf(ApiError);
  });
});
