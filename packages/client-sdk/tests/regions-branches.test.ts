import { describe, expect, it, vi } from "vitest";
import { ApiClient, ApiError } from "../src/http";
import {
  assignRegion, createRegion, grantRegionAccess, listRegions, unassignRegion, updateRegion
} from "../src/regions";
import {
  closeDataBranch, compareDataBranch, createDataBranch, getDataBranch, listDataBranches,
  mergeDataBranch, saveDataBranchDraft
} from "../src/data-branches";

const projectRoot = "https://example.test/api/v1/organizations/org/projects/project";

function recorder(status = 200, body: unknown = {}) {
  const fetchMock = vi.fn<typeof fetch>(async () =>
    status === 204 ? new Response(null, { status }) : Response.json(body, { status }));
  const client = new ApiClient({ baseUrl: "https://example.test/api/v1", fetchImpl: fetchMock });
  client.setCsrfToken("csrf");
  return { fetchMock, client };
}

describe("region management client (SPEC 085 section 07)", () => {
  it("uses the access/regions routes with the right methods, bodies and CSRF", async () => {
    const { fetchMock, client } = recorder();
    const boundary = { type: "Polygon", coordinates: [[[105, 20], [106, 20], [106, 21], [105, 20]]] } as const;
    await listRegions(client, "org", "project");
    await createRegion(client, "org", "project", { code: "R1", name: "North", boundary });
    await updateRegion(client, "org", "project", "r/1", { expected_boundary_revision: 3, status: "archived" });
    await assignRegion(client, "org", "project", "r1", { user_id: "u1" });
    await grantRegionAccess(client, "org", "project", "r1", { group_id: "g1", layer_id: "l1", actions: ["read"] });
    expect(fetchMock.mock.calls.map(c => c[0])).toEqual([
      `${projectRoot}/access/regions`, `${projectRoot}/access/regions`,
      `${projectRoot}/access/regions/r%2F1`, `${projectRoot}/access/regions/r1/assignments`,
      `${projectRoot}/access/regions/r1/grants`
    ]);
    expect(fetchMock.mock.calls.map(c => c[1]?.method)).toEqual(["GET", "POST", "PATCH", "POST", "POST"]);
    for (const call of fetchMock.mock.calls.slice(1)) {
      expect(new Headers(call[1]?.headers).get("x-openvietgis-csrf")).toBe("csrf");
    }
    expect(JSON.parse(String(fetchMock.mock.calls[2]?.[1]?.body)))
      .toEqual({ expected_boundary_revision: 3, status: "archived" });
  });

  it("deletes an assignment without a body and surfaces server refusals", async () => {
    const ok = recorder(204);
    await unassignRegion(ok.client, "org", "project", "r1", "a/1");
    expect(ok.fetchMock.mock.calls[0]?.[0]).toBe(`${projectRoot}/access/regions/r1/assignments/a%2F1`);
    expect(ok.fetchMock.mock.calls[0]?.[1]?.method).toBe("DELETE");
    const denied = recorder(409, { detail: "stale boundary revision" });
    await expect(updateRegion(denied.client, "org", "project", "r1", { expected_boundary_revision: 1 }))
      .rejects.toBeInstanceOf(ApiError);
  });
});

describe("data branch client (SPEC 085 section 06B)", () => {
  it("uses the editing/branches routes with the right methods, bodies and CSRF", async () => {
    const { fetchMock, client } = recorder();
    await listDataBranches(client, "org", "project", "s 1");
    await createDataBranch(client, "org", "project", { source_id: "s1", name: "review" });
    await getDataBranch(client, "org", "project", "b1");
    await saveDataBranchDraft(client, "org", "project", "b1", { expected_draft_revision: 1, operations: [] });
    await compareDataBranch(client, "org", "project", "b1");
    await mergeDataBranch(client, "org", "project", "b1", { expected_draft_revision: 2, summary: "ok" });
    const root = `${projectRoot}/editing/branches`;
    expect(fetchMock.mock.calls.map(c => c[0])).toEqual([
      `${root}?source_id=s%201`, root, `${root}/b1`, `${root}/b1/draft`, `${root}/b1/compare`, `${root}/b1/merge`
    ]);
    expect(fetchMock.mock.calls.map(c => c[1]?.method)).toEqual(["GET", "POST", "GET", "PUT", "GET", "POST"]);
    expect(new Headers(fetchMock.mock.calls[3]?.[1]?.headers).get("x-openvietgis-csrf")).toBe("csrf");
    expect(JSON.parse(String(fetchMock.mock.calls[5]?.[1]?.body)))
      .toEqual({ expected_draft_revision: 2, summary: "ok" });
  });

  it("closes with POST and no body, and a failed merge keeps the typed error", async () => {
    const ok = recorder(204);
    await closeDataBranch(ok.client, "org", "project", "b1");
    expect(ok.fetchMock.mock.calls[0]?.[0]).toBe(`${projectRoot}/editing/branches/b1/close`);
    expect(ok.fetchMock.mock.calls[0]?.[1]?.method).toBe("POST");
    const stale = recorder(409, { detail: "stale base" });
    await expect(mergeDataBranch(stale.client, "org", "project", "b1", { expected_draft_revision: 1 }))
      .rejects.toMatchObject({ status: 409 });
  });
});
