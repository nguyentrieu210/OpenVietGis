import {describe, expect, it, vi} from "vitest";
import {ApiClient, ApiError} from "../src/http";
import {
  abortProjectPublication, cloneProject, commitProjectPublication, featureIdsDigest, getProjectLineage,
  getProjectPublication, isRetryableLifecycleError, listProjectPublications, stageProjectPublication,
} from "../src/project-lifecycle";

const org = "https://example.test/api/v1/organizations/org";

function recorder(status = 200, body: unknown = {}) {
  const fetchMock = vi.fn<typeof fetch>(async () => Response.json(body, {status}));
  const client = new ApiClient({baseUrl: "https://example.test/api/v1", fetchImpl: fetchMock});
  return {fetchMock, client};
}

describe("project publish, clone and lineage callers (SPEC 085 section 04A)", () => {
  it("use the publication routes with the right methods, CSRF and bodies", async () => {
    const {fetchMock, client} = recorder();
    const request = {
      operation_id: "op", name: "Hanoi", slug: "hanoi", origin_ref: "local-1",
      manifest: {layers: [{local_layer_id: "roads", name: "Roads", feature_count: 0, stored_crs: 4326, ids_sha256: "0".repeat(64)}]},
    };
    await stageProjectPublication(client, "org", "csrf", request);
    await listProjectPublications(client, "org", "staged");
    await getProjectPublication(client, "org", "p/1");
    await commitProjectPublication(client, "org", "p1", "csrf", [{local_layer_id: "roads", layer_id: "l1"}]);
    await abortProjectPublication(client, "org", "p1", "csrf");
    expect(fetchMock.mock.calls.map(call => call[0])).toEqual([
      `${org}/project-publications`, `${org}/project-publications?status=staged`,
      `${org}/project-publications/p%2F1`, `${org}/project-publications/p1/commit`,
      `${org}/project-publications/p1/abort`,
    ]);
    expect(fetchMock.mock.calls.map(call => call[1]?.method)).toEqual(["POST", undefined, undefined, "POST", "POST"]);
    for (const index of [0, 3, 4]) {
      expect(new Headers(fetchMock.mock.calls[index]?.[1]?.headers).get("x-openvietgis-csrf")).toBe("csrf");
    }
    expect(JSON.parse(String(fetchMock.mock.calls[0]?.[1]?.body))).toEqual(request);
    expect(JSON.parse(String(fetchMock.mock.calls[3]?.[1]?.body)))
      .toEqual({layers: [{local_layer_id: "roads", layer_id: "l1"}]});
  });

  it("clone and lineage address the project routes", async () => {
    const {fetchMock, client} = recorder(200, null);
    await cloneProject(client, "org", "pr/1", "csrf", {operation_id: "op", name: "Copy", slug: "copy"});
    expect(await getProjectLineage(client, "org", "pr/1")).toBeNull();
    expect(fetchMock.mock.calls.map(call => call[0])).toEqual([
      `${org}/projects/pr%2F1/clone`, `${org}/projects/pr%2F1/lineage`,
    ]);
    expect(fetchMock.mock.calls[0]?.[1]?.method).toBe("POST");
  });

  it("surfaces a coded refusal so the caller can recover instead of retrying blindly", async () => {
    const {client} = recorder(409, {code: "PUBLICATION_INVENTORY_MISMATCH", message: "differs"});
    const failure = await commitProjectPublication(client, "org", "p1", "csrf", []).catch((error: unknown) => error);
    expect(failure).toBeInstanceOf(ApiError);
    expect(await (failure as ApiError).readPayload()).toMatchObject({code: "PUBLICATION_INVENTORY_MISMATCH"});
  });

  it("429 and 503 are retryable and expose Retry-After; the client never retries on its own", async () => {
    const fetchMock = vi.fn<typeof fetch>(async () => Response.json(
      {code: "RATE_LIMITED", message: "slow down"}, {status: 429, headers: {"retry-after": "60"}}));
    const client = new ApiClient({baseUrl: "https://example.test/api/v1", fetchImpl: fetchMock});
    const rate = await cloneProject(client, "org", "pr", "csrf", {operation_id: "op", name: "C", slug: "c"})
      .catch((error: unknown) => error);
    expect(rate).toBeInstanceOf(ApiError);
    expect((rate as ApiError).retryable).toBe(true);
    expect((rate as ApiError).retryAfterSeconds).toBe(60);
    expect(await isRetryableLifecycleError(rate)).toBe(true);
    expect(fetchMock).toHaveBeenCalledTimes(1);

    for (const code of ["LIFECYCLE_BUSY", "LIFECYCLE_TIMEOUT"]) {
      const busy = recorder(503, {code, message: "retry"});
      const failure = await commitProjectPublication(busy.client, "org", "p1", "csrf", [])
        .catch((error: unknown) => error);
      expect((failure as ApiError).retryable).toBe(true);
      expect(await isRetryableLifecycleError(failure)).toBe(true);
      expect(busy.fetchMock).toHaveBeenCalledTimes(1);
    }
  });

  it("conflicts and plain errors are not retryable", async () => {
    const slug = recorder(409, {code: "PROJECT_SLUG_EXISTS", message: "taken"});
    const failure = await stageProjectPublication(slug.client, "org", "csrf", {
      operation_id: "op", name: "n", slug: "s", origin_ref: "r", manifest: {layers: []},
    }).catch((error: unknown) => error);
    expect((failure as ApiError).retryable).toBe(false);
    expect((failure as ApiError).retryAfterSeconds).toBeUndefined();
    expect(await isRetryableLifecycleError(failure)).toBe(false);
    expect(await isRetryableLifecycleError(new Error("network"))).toBe(false);
  });

  it("a CRS mismatch is a plain 409 the caller must fix, not a retry", async () => {
    const {client} = recorder(409, {code: "PUBLICATION_CRS_MISMATCH", message: "differs"});
    const failure = await commitProjectPublication(client, "org", "p1", "csrf", []).catch((error: unknown) => error);
    expect(await (failure as ApiError).readPayload()).toMatchObject({code: "PUBLICATION_CRS_MISMATCH"});
    expect(await isRetryableLifecycleError(failure)).toBe(false);
  });

  it("featureIdsDigest is order independent and matches the server's definition", async () => {
    expect(await featureIdsDigest([])).toBe("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    expect(await featureIdsDigest(["b", "a"])).toBe("7e18f737311b2dc3b2f269dd78396b0351f14fb66efa879f768cb23181883c78");
    expect(await featureIdsDigest(["f1", "F-1", "f_2"]))
      .toBe("b90656ffb5fd5cb173bf01ad7201c3fe3fd1536d7b9d79a47819c0389f6603f2");
  });
});
