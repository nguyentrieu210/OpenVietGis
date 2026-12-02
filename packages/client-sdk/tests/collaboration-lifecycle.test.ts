import {describe, expect, it, vi} from "vitest";
import {ApiClient} from "../src/http";
import {
  getFeatureVersions, listBranches, mergeBranch, requestBranchReview, updateRegion,
} from "../src/collaboration-lifecycle";

describe("branch, feature-version and region callers", () => {
  it("use the Rust API paths, methods, CSRF and bodies", async () => {
    const fetchMock = vi.fn<typeof fetch>(async () => Response.json({}));
    const client = new ApiClient({baseUrl: "https://example.test/api/v1", fetchImpl: fetchMock});
    await listBranches(client, "org", "proj", {sourceId: "src", includeArchived: true});
    await requestBranchReview(client, "org", "proj", "br", "csrf", {expected_draft_revision: 2, reviewer_user_id: "u"});
    await mergeBranch(client, "org", "proj", "br", "csrf", {expected_draft_revision: 2, rebase_policy: "independent-features-v1"});
    await getFeatureVersions(client, "org", "proj", "src", "csrf", ["f1"]);
    await updateRegion(client, "org", "proj", "reg", "csrf", {expected_boundary_revision: 1, status: "active"});
    const root = "https://example.test/api/v1/organizations/org/projects/proj";
    expect(fetchMock.mock.calls.map(call => call[0])).toEqual([
      root + "/editing/branches?source_id=src&include_archived=true",
      root + "/editing/branches/br/review",
      root + "/editing/branches/br/merge",
      root + "/sources/src/feature-versions",
      root + "/access/regions/reg",
    ]);
    expect(fetchMock.mock.calls.map(call => call[1]?.method)).toEqual([undefined, "POST", "POST", "POST", "PATCH"]);
    for (const index of [1, 2, 3, 4]) {
      expect(new Headers(fetchMock.mock.calls[index]?.[1]?.headers).get("x-openvietgis-csrf")).toBe("csrf");
    }
    expect(JSON.parse(String(fetchMock.mock.calls[2]?.[1]?.body))).toEqual({
      expected_draft_revision: 2, rebase_policy: "independent-features-v1",
    });
  });
});
