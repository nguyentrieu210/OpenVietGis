import {describe, expect, it, vi} from "vitest";
import {ApiClient} from "../src/http";
import {
  abortCloudUpload, completeCloudUpload, getCloudStorageQuota, getCloudUpload, listCloudUploads,
  presignCloudUploadPart, publishCloudUploadRaster, startCloudUpload, TransferApiError,
  verifyCloudUploadResume,
} from "../src/transfers";

const root = "https://example.test/api/v1/organizations/org/projects/proj";

function recorder(status: number, body: unknown) {
  const fetchMock = vi.fn<typeof fetch>(async () => Response.json(body, {status}));
  const client = new ApiClient({baseUrl: "https://example.test/api/v1", fetchImpl: fetchMock});
  return {fetchMock, client};
}

describe("ADR-010 cloud upload candidate reads", () => {
  it("read the quota and an encoded upload ID with GET only", async () => {
    const quota = {enabled: true, uploads_enabled: false, limit_bytes: 100, reserved_bytes: 30, committed_bytes: 20, available_bytes: 50};
    const {fetchMock, client} = recorder(200, quota);
    await expect(getCloudStorageQuota(client, "org", "proj")).resolves.toEqual(quota);
    await getCloudUpload(client, "org", "proj", "a/b");
    expect(fetchMock.mock.calls.map(call => call[0])).toEqual([
      `${root}/cloud-storage/quota`,
      `${root}/cloud-uploads/a%2Fb`,
    ]);
    expect(fetchMock.mock.calls.every(call => (call[1]?.method ?? "GET") === "GET")).toBe(true);
  });

  it("surface another actor's or a disabled candidate's 404 as a transfer error", async () => {
    const {client} = recorder(404, {code: "CLOUD_UPLOAD_NOT_FOUND", message: "Upload session not found."});
    await expect(getCloudUpload(client, "org", "proj", "id")).rejects.toBeInstanceOf(TransferApiError);
  });
});

describe("ADR-010 cloud upload QA write candidate", () => {
  it("posts each lifecycle step to its own path with the revision fence", async () => {
    const {fetchMock, client} = recorder(200, {});
    const parts = [{number: 1, size: 3, checksum_sha256: "c3VtCg=="}];
    await startCloudUpload(client, "org", "proj", {idempotency_key: "k-1", filename: "a.tif", parts});
    await presignCloudUploadPart(client, "org", "proj", "u/1", 2);
    await completeCloudUpload(client, "org", "proj", "u/1", 3);
    await abortCloudUpload(client, "org", "proj", "u/1", 4);
    expect(fetchMock.mock.calls.map(call => [call[0], call[1]?.method, call[1]?.body])).toEqual([
      [`${root}/cloud-uploads`, "POST", JSON.stringify({idempotency_key: "k-1", filename: "a.tif", parts})],
      [`${root}/cloud-uploads/u%2F1/parts/2/presign`, "POST", undefined],
      [`${root}/cloud-uploads/u%2F1/complete`, "POST", JSON.stringify({revision: 3})],
      [`${root}/cloud-uploads/u%2F1/abort`, "POST", JSON.stringify({revision: 4})],
    ]);
  });

  it("lists own sessions with GET and pages with the opaque cursor", async () => {
    const page = {items: [], next_cursor: null};
    const {fetchMock, client} = recorder(200, page);
    await expect(listCloudUploads(client, "org", "proj")).resolves.toEqual(page);
    await listCloudUploads(client, "org", "proj", {limit: 10, cursor: "1796515199123456.ab"});
    expect(fetchMock.mock.calls.map(call => [call[0], call[1]?.method ?? "GET"])).toEqual([
      [`${root}/cloud-uploads`, "GET"],
      [`${root}/cloud-uploads?limit=10&cursor=1796515199123456.ab`, "GET"],
    ]);
  });

  it("asks the server to verify a re-selected file without starting anything", async () => {
    const {fetchMock, client} = recorder(200, {});
    const parts = [{number: 1, size: 3, checksum_sha256: "c3VtCg=="}];
    await verifyCloudUploadResume(client, "org", "proj", "u", {revision: 3, parts});
    expect(fetchMock.mock.calls.map(call => [call[0], call[1]?.method, call[1]?.body])).toEqual([
      [`${root}/cloud-uploads/u/resume`, "POST", JSON.stringify({revision: 3, parts})],
    ]);
  });

  it("surfaces an unknown provider outcome as a typed transfer error", async () => {
    const {client} = recorder(502, {code: "CLOUD_PROVIDER_OUTCOME_UNKNOWN", message: "x"});
    await expect(completeCloudUpload(client, "org", "proj", "u", 3)).rejects.toMatchObject({
      code: "CLOUD_PROVIDER_OUTCOME_UNKNOWN",
      status: 502,
    });
  });
});

describe("ADR-010 publication of a committed upload", () => {
  const input = {upload_id: "6f1c2e8a-0000-4000-8000-000000000001", name: "Ortho", render: "rgb" as const};

  it("posts to the raster owner and tells a new layer from an existing one", async () => {
    const layer = {id: "l", name: "Ortho", source: {kind: "cloud_object"}};
    const created = recorder(201, layer);
    await expect(publishCloudUploadRaster(created.client, "org", "proj", input)).resolves.toEqual({layer, created: true});
    expect(created.fetchMock.mock.calls.map(call => [call[0], call[1]?.method, call[1]?.body])).toEqual([
      [`${root}/raster/layers/from-cloud-upload`, "POST", JSON.stringify(input)],
    ]);
    const again = recorder(200, layer);
    await expect(publishCloudUploadRaster(again.client, "org", "proj", input)).resolves.toEqual({layer, created: false});
  });

  it("surfaces a changed stored object as a typed transfer error", async () => {
    const {client} = recorder(409, {code: "CLOUD_OBJECT_CHANGED", message: "changed"});
    await expect(publishCloudUploadRaster(client, "org", "proj", input)).rejects.toMatchObject({
      code: "CLOUD_OBJECT_CHANGED",
      status: 409,
    });
  });
});
