import {describe, expect, it, vi} from "vitest";
import {ApiClient} from "../src/http";
import {
  CLOUD_DEFAULT_PART_BYTES, CLOUD_MAX_CLIENT_PART_BYTES, CLOUD_MAX_FILE_BYTES, checkedPartRequest, cloudPartSize,
  CloudUploadError, completeAndRecheck, matchesReceipt, parseCloudUploadReceipt, planCloudUpload, uploadCloudParts,
  type CloudUploadPlanPart, type CloudUploadSource,
} from "../src/cloud-upload";

const MiB = 1024 * 1024;
const root = "https://example.test/api/v1/organizations/org/projects/proj/cloud-uploads/u";

function recordingSource(size: number) {
  const reads: [number, number][] = [];
  const source: CloudUploadSource = {
    size,
    slice: ((start = 0, end = size) => {
      reads.push([start, end]);
      return new Blob([new Uint8Array(end - start)]);
    }) as Blob["slice"],
  };
  return {source, reads};
}

async function sha256(bytes: number) {
  const digest = await crypto.subtle.digest("SHA-256", new Uint8Array(bytes));
  return btoa(String.fromCharCode(...new Uint8Array(digest)));
}

describe("cloud upload planning", () => {
  it("keeps 16 MiB parts, grows only past 10,000 parts and refuses what it cannot bound", () => {
    expect(cloudPartSize(1)).toBe(CLOUD_DEFAULT_PART_BYTES);
    expect(cloudPartSize(10_000 * CLOUD_DEFAULT_PART_BYTES)).toBe(CLOUD_DEFAULT_PART_BYTES);
    expect(cloudPartSize(10_000 * CLOUD_DEFAULT_PART_BYTES + 1)).toBe(17 * MiB);
    expect(cloudPartSize(CLOUD_MAX_FILE_BYTES)).toBe(CLOUD_MAX_CLIENT_PART_BYTES);
    const code = (size: number) => { try { cloudPartSize(size); return "ok"; } catch (error) { return (error as {code: string}).code; } };
    expect(code(CLOUD_MAX_FILE_BYTES + 1)).toBe("FILE_TOO_LARGE");
    expect(code(0)).toBe("EMPTY_FILE");
  });

  it("hashes one bounded part at a time into consecutive parts", async () => {
    const {source, reads} = recordingSource(40 * MiB);
    const plan = await planCloudUpload(source);
    expect(reads).toEqual([[0, 16 * MiB], [16 * MiB, 32 * MiB], [32 * MiB, 40 * MiB]]);
    expect(plan.parts.map(part => [part.number, part.size])).toEqual([[1, 16 * MiB], [2, 16 * MiB], [3, 8 * MiB]]);
    expect(plan.parts[2]?.checksum_sha256).toBe(await sha256(8 * MiB));
  });

  it("refuses an oversize file before reading any byte", async () => {
    const {source, reads} = recordingSource(CLOUD_MAX_FILE_BYTES + 1);
    await expect(planCloudUpload(source)).rejects.toMatchObject({code: "FILE_TOO_LARGE"});
    expect(reads).toEqual([]);
  });

  it("stops hashing when cancelled", async () => {
    const {source, reads} = recordingSource(40 * MiB);
    const controller = new AbortController();
    await expect(planCloudUpload(source, {signal: controller.signal, onHashed: () => controller.abort()}))
      .rejects.toMatchObject({name: "AbortError"});
    expect(reads).toHaveLength(1);
  });
});

describe("signed part requests", () => {
  const part: CloudUploadPlanPart = {number: 2, size: 4, checksum_sha256: "c2"};
  const signed = (url: string, headers: Record<string, string> = {"content-length": "4", "x-amz-checksum-sha256": "c2"}) =>
    ({method: "PUT" as const, url, headers, expires_in_seconds: 60});

  it("sends only the signed checksum header and lets the browser set Content-Length", () => {
    expect(checkedPartRequest(signed("https://s3.example/b/k?X-Amz-Signature=s"), part)).toEqual({
      url: "https://s3.example/b/k?X-Amz-Signature=s",
      headers: {"x-amz-checksum-sha256": "c2"},
    });
    expect(checkedPartRequest(signed("http://127.0.0.1:9000/b/k"), part).url).toBe("http://127.0.0.1:9000/b/k");
  });

  it.each([
    ["plain HTTP off loopback", signed("http://s3.example/b/k")],
    ["embedded credentials", signed("https://user:pass@s3.example/b/k")],
    ["another checksum", signed("https://s3.example/b/k", {"x-amz-checksum-sha256": "other"})],
    ["another length", signed("https://s3.example/b/k", {"content-length": "5", "x-amz-checksum-sha256": "c2"})],
    ["an unexpected header", signed("https://s3.example/b/k", {"x-amz-checksum-sha256": "c2", authorization: "x"})],
    ["no checksum", signed("https://s3.example/b/k", {"content-length": "4"})],
    ["no length", signed("https://s3.example/b/k", {"x-amz-checksum-sha256": "c2"})],
    ["duplicate length", signed("https://s3.example/b/k", {"content-length": "4", "Content-Length": "4", "x-amz-checksum-sha256": "c2"})],
    ["oversized expiry", {...signed("https://s3.example/b/k"), expires_in_seconds: 901}],
    ["another method", {...signed("https://s3.example/b/k"), method: "POST"}],
    ["an expired URL", {...signed("https://s3.example/b/k"), expires_in_seconds: 0}],
    ["not a URL", signed("s3 bucket")],
  ])("refuses %s without echoing the URL", (_, request) => {
    try {
      checkedPartRequest(request as never, part);
      expect.unreachable();
    } catch (error) {
      expect(error).toMatchObject({code: "UNSAFE_SIGNED_REQUEST", partNumber: 2});
      expect(String((error as Error).message)).not.toContain("s3.example");
    }
  });
});

function harness(storage: (url: string, init: RequestInit) => Promise<Response>) {
  const api = vi.fn<typeof fetch>(async input => {
    const number = /parts\/(\d+)\/presign$/.exec(String(input))?.[1];
    if (!number) return Response.json({code: "UNEXPECTED"}, {status: 500});
    return Response.json({
      method: "PUT",
      url: `https://s3.example/b/k?partNumber=${number}`,
      headers: {"content-length": number === "3" ? "2" : "4", "x-amz-checksum-sha256": `c${number}`},
      expires_in_seconds: 60,
    });
  });
  const put = vi.fn(storage);
  const client = new ApiClient({baseUrl: "https://example.test/api/v1", fetchImpl: api});
  const parts = [1, 2, 3].map(number => ({number, size: number === 3 ? 2 : 4, checksum_sha256: `c${number}`}));
  const confirmed = new Set<number>();
  const options = (signal = new AbortController().signal) => ({
    client, organizationId: "org", projectId: "proj", uploadId: "u", file: new Blob(["0123456789"]),
    partBytes: 4, parts, confirmed, signal, onConfirmed: (part: CloudUploadPlanPart) => confirmed.add(part.number),
    fetchImpl: put as unknown as typeof fetch,
  });
  return {api, put, confirmed, options};
}

describe("cloud part upload", () => {
  it("stops at a failed part, never completes, and resends that part with the same checksum", async () => {
    let fail = true;
    const {api, put, confirmed, options} = harness(async url =>
      new Response(null, {status: url.endsWith("=2") && fail ? 500 : 200}));
    await expect(uploadCloudParts(options())).rejects.toMatchObject({code: "PART_FAILED", partNumber: 2, status: 500});
    expect([...confirmed]).toEqual([1]);
    expect(api.mock.calls.map(call => String(call[0]))).toEqual([`${root}/parts/1/presign`, `${root}/parts/2/presign`]);

    fail = false;
    await uploadCloudParts(options());
    expect([...confirmed]).toEqual([1, 2, 3]);
    expect(api.mock.calls.slice(2).map(call => String(call[0]))).toEqual([`${root}/parts/2/presign`, `${root}/parts/3/presign`]);
    const resent = put.mock.calls.filter(call => call[0].endsWith("=2"));
    expect(resent.map(call => call[1].headers)).toEqual([{"x-amz-checksum-sha256": "c2"}, {"x-amz-checksum-sha256": "c2"}]);
    // Nothing but presigns reached the API: completion is a separate, explicit step.
    expect(api.mock.calls.every(call => String(call[0]).endsWith("/presign"))).toBe(true);
  });

  it("sends exact bounded slices without cookies or redirects", async () => {
    const {put, options} = harness(async () => new Response(null, {status: 200}));
    await uploadCloudParts(options());
    const sent = await Promise.all(put.mock.calls.map(async ([, init]) => ({
      text: await (init.body as Blob).text(), credentials: init.credentials, redirect: init.redirect, method: init.method,
    })));
    expect(sent).toEqual([
      {text: "0123", credentials: "omit", redirect: "error", method: "PUT"},
      {text: "4567", credentials: "omit", redirect: "error", method: "PUT"},
      {text: "89", credentials: "omit", redirect: "error", method: "PUT"},
    ]);
  });

  it("reports a pause as an abort, not as a failed part", async () => {
    const controller = new AbortController();
    const {confirmed, options} = harness(async (_, init) => {
      controller.abort();
      init.signal?.throwIfAborted();
      return new Response(null, {status: 200});
    });
    await expect(uploadCloudParts(options(controller.signal))).rejects.toMatchObject({name: "AbortError"});
    expect(confirmed.size).toBe(0);
  });

  it("does not send a part when paused while waiting for its signature", async () => {
    const controller = new AbortController();
    const {api, put, options} = harness(async () => new Response(null, {status: 200}));
    api.mockImplementationOnce(async () => {
      controller.abort();
      return Response.json({method: "PUT", url: "https://s3.example/b/k",
        headers: {"content-length": "4", "x-amz-checksum-sha256": "c1"}, expires_in_seconds: 60});
    });
    await expect(uploadCloudParts(options(controller.signal))).rejects.toMatchObject({name: "AbortError"});
    expect(put).not.toHaveBeenCalled();
  });

  it("refuses an unsafe signed URL before sending any byte", async () => {
    const {put, options} = harness(async () => new Response(null, {status: 200}));
    const unsafe = options();
    unsafe.parts = [{number: 1, size: 4, checksum_sha256: "different"}];
    await expect(uploadCloudParts(unsafe)).rejects.toMatchObject({code: "UNSAFE_SIGNED_REQUEST"});
    expect(put).not.toHaveBeenCalled();
  });
});

async function receiptFor(size: number) {
  const {source} = recordingSource(size);
  const plan = await planCloudUpload(source);
  const body = {
    format: "openvietgis.cloud-upload-receipt", version: 1, run_id: "r", epsg: 9210,
    items: [{file: "DSM.tif", kind: "dsm", bytes: size, sha256: "a".repeat(64), part_bytes: plan.partBytes, parts: plan.parts}],
  };
  return {plan, body};
}
type ReceiptBody = Awaited<ReturnType<typeof receiptFor>>["body"];
const item = (b: ReceiptBody) => b.items[0]!;

describe("Flycam Studio product receipts", () => {
  it("accepts a receipt whose plan is exactly the one this helper makes, and matches that file only", async () => {
    const {plan, body} = await receiptFor(20 * MiB);
    const receipt = parseCloudUploadReceipt(JSON.stringify(body));
    expect(receipt.items[0]).toMatchObject({file: "DSM.tif", bytes: 20 * MiB, partBytes: 16 * MiB});
    expect(matchesReceipt(plan, receipt.items[0]!)).toBe(true);
    const other = {...plan, parts: plan.parts.map((part, i) => i === 1 ? {...part, checksum_sha256: plan.parts[0]!.checksum_sha256} : part)};
    expect(matchesReceipt(other, receipt.items[0]!)).toBe(false);
    expect(matchesReceipt({...plan, parts: plan.parts.slice(0, 1)}, receipt.items[0]!)).toBe(false);
  });

  const cases: [string, (b: ReceiptBody) => unknown][] = [
    ["another format", b => ({...b, format: "x"})],
    ["another version", b => ({...b, version: 2})],
    ["a part size this helper would not use", b => ({...b, items: [{...item(b), part_bytes: 8 * MiB}]})],
    ["a missing part", b => ({...b, items: [{...item(b), parts: item(b).parts.slice(0, 1)}]})],
    ["a wrong last part size", b => ({...b, items: [{...item(b), parts: [item(b).parts[0], {...item(b).parts[1], size: 1}]}]})],
    ["a malformed checksum", b => ({...b, items: [{...item(b), parts: [{...item(b).parts[0], checksum_sha256: "x"}, item(b).parts[1]]}]})],
    ["an uppercase whole-file hash", b => ({...b, items: [{...item(b), sha256: "A".repeat(64)}]})],
    ["a duplicate file", b => ({...b, items: [item(b), item(b)]})],
    ["an oversize file", b => ({...b, items: [{...item(b), bytes: CLOUD_MAX_FILE_BYTES + 1}]})],
  ];
  it.each(cases)("refuses %s", async (_, change) => {
    const {body} = await receiptFor(20 * MiB);
    expect(() => parseCloudUploadReceipt(JSON.stringify(change(body)))).toThrow(CloudUploadError);
  });

  it("refuses text that is not JSON", () => {
    expect(() => parseCloudUploadReceipt("{")).toThrow(CloudUploadError);
  });
});

describe("completion recheck", () => {
  const upload = {
    id: "u", filename: "a.tif", state: "uploading" as const, revision: 3, total_bytes: 10, part_count: 3,
    provider_outcome_unknown: false, expires_at: "2026-12-07T00:00:00Z", created_at: "2026-12-07T00:00:00Z",
  };

  it("reads the session back after an unknown completion instead of assuming failure", async () => {
    const api = vi.fn<typeof fetch>(async (_, init) => init?.method === "POST"
      ? Response.json({code: "CLOUD_PROVIDER_OUTCOME_UNKNOWN", message: "x"}, {status: 502})
      : Response.json({...upload, state: "completing", revision: 4, provider_outcome_unknown: true}));
    const client = new ApiClient({baseUrl: "https://example.test/api/v1", fetchImpl: api});
    const result = await completeAndRecheck(client, "org", "proj", upload);
    expect(result.upload).toMatchObject({state: "completing", provider_outcome_unknown: true});
    expect(result.error).toMatchObject({code: "CLOUD_PROVIDER_OUTCOME_UNKNOWN"});
    expect(api.mock.calls.map(call => [String(call[0]), call[1]?.method ?? "GET"])).toEqual([
      [`${root}/complete`, "POST"], [root, "GET"],
    ]);
  });

  it("reports no session when even the read back fails", async () => {
    const api = vi.fn<typeof fetch>(async () => { throw new TypeError("offline"); });
    const client = new ApiClient({baseUrl: "https://example.test/api/v1", fetchImpl: api});
    const result = await completeAndRecheck(client, "org", "proj", upload);
    expect(result.upload).toBeNull();
    expect(result.error).toBeInstanceOf(TypeError);
  });
});
