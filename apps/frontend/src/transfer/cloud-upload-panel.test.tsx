import {renderToString} from "react-dom/server";
import {describe, expect, it, vi} from "vitest";
import {ApiClient, TransferApiError} from "@openvietgis/client-sdk";
import {
  CLOUD_PUBLISH_MAX_BYTES, CloudUploadPanel, cancellable, cloudGate, formatBytes, layerName, phaseOf, publishFailure,
  publishable, receiptItemFor, resumable, sessionLabel,
} from "./CloudUploadPanel";
import {TransferTool} from "./TransferTool";

const quota = {enabled: true, uploads_enabled: true, limit_bytes: 100, reserved_bytes: 0, committed_bytes: 0, available_bytes: 100};
const session = {
  id: "u", filename: "a.tif", state: "uploading" as const, revision: 2, total_bytes: 10, part_count: 1,
  provider_outcome_unknown: false, expires_at: "2026-12-07T00:00:00Z", created_at: "2026-12-07T00:00:00Z",
};

describe("Cloud Drive candidate gate", () => {
  it("fails closed when the candidate is off or the quota cannot be read", () => {
    const missing = new TransferApiError(404, new Response(null, {status: 404}), "NOT_FOUND", "x");
    expect(cloudGate({error: missing}).kind).toBe("disabled");
    expect(cloudGate({error: new TypeError("offline")}).kind).toBe("error");
  });

  it("tells provisioned quota apart from write enablement", () => {
    expect(cloudGate({quota: {...quota, enabled: false, uploads_enabled: false}}).kind).toBe("no-quota");
    expect(cloudGate({quota: {...quota, uploads_enabled: false}}).kind).toBe("read-only");
    expect(cloudGate({quota}).kind).toBe("ready");
  });
});

describe("Cloud Drive publication to a map layer", () => {
  const committed = {...session, state: "committed" as const, filename: "Orthomosaic.tif"};

  it("offers publication only for committed GeoTIFFs within the server limit", () => {
    expect(publishable(committed)).toBe(true);
    expect(publishable({...committed, filename: "DSM.TIFF"})).toBe(true);
    expect(publishable({...committed, total_bytes: CLOUD_PUBLISH_MAX_BYTES + 1})).toBe(false);
    expect(publishable({...committed, filename: "DenseCloud.las"})).toBe(false);
    for (const state of ["pending", "uploading", "completing", "aborting", "released"] as const) {
      expect(publishable({...committed, state})).toBe(false);
    }
  });

  it("names the layer after the stored file", () => {
    expect(layerName("Orthomosaic.tif")).toBe("Orthomosaic");
    expect(layerName(".tif")).toBe(".tif");
    expect(layerName("x".repeat(200) + ".tif")).toHaveLength(160);
  });

  it("explains refusals and treats an unknown result as safe to retry", () => {
    const failed = (status: number) => new TransferApiError(status, new Response(null, {status}), "X", "x");
    expect(publishFailure(failed(409))).toMatch(/thay đổi/);
    expect(publishFailure(failed(413))).toMatch(/64 GiB/);
    expect(publishFailure(failed(504))).toMatch(/một lần/);
    expect(publishFailure(new TypeError("offline"))).toMatch(/Thử lại an toàn/);
  });
});

describe("Cloud Drive session reconciliation", () => {
  it("never reads an unknown or unreadable outcome as a failure", () => {
    expect(phaseOf(null)).toBe("complete-unknown");
    expect(phaseOf({...session, state: "completing", provider_outcome_unknown: true})).toBe("complete-unknown");
    expect(phaseOf({...session, state: "pending", provider_outcome_unknown: true})).toBe("complete-unknown");
    expect(phaseOf({...session, state: "pending"})).toBe("start-unknown");
    expect(phaseOf({...session, state: "committed"})).toBe("committed");
    expect(phaseOf({...session, state: "released"})).toBe("released");
    expect(phaseOf(session)).toBe("part-failed");
  });

  it("formats sizes for Vietnamese readers", () => {
    expect(formatBytes(16 * 1024 * 1024)).toBe("16 MB");
    expect(formatBytes(1536)).toBe("1,5 KB");
  });
});

describe("Cloud Drive server session list", () => {
  const before = Date.parse("2026-12-06T00:00:00Z");
  const after = Date.parse("2026-12-08T00:00:00Z");

  it("offers resume only for a live uploading session", () => {
    expect(resumable(session, before)).toBe(true);
    expect(resumable(session, after)).toBe(false);
    for (const state of ["pending", "completing", "committed", "aborting", "released"] as const) {
      expect(resumable({...session, state}, before)).toBe(false);
    }
  });

  it("fails closed on invalid expiry and only permits abort for known open sessions", () => {
    expect(resumable({...session, expires_at: "invalid"}, before)).toBe(false);
    expect(resumable({...session, provider_outcome_unknown: true}, before)).toBe(false);
    for (const state of ["pending", "uploading", "aborting"] as const) {
      expect(cancellable({...session, state})).toBe(true);
      expect(cancellable({...session, state, provider_outcome_unknown: true})).toBe(false);
    }
    for (const state of ["completing", "committed", "released"] as const) {
      expect(cancellable({...session, state})).toBe(false);
    }
  });

  it("keeps unknown outcomes visible and never calls a stored file a layer", () => {
    expect(sessionLabel({...session, state: "completing", provider_outcome_unknown: true}, before)).toContain("Chưa rõ");
    expect(sessionLabel({...session, state: "pending", provider_outcome_unknown: true}, before)).toContain("Chưa rõ");
    expect(sessionLabel({...session, state: "committed"}, before)).toBe("Đã lưu, chưa phải lớp bản đồ");
    expect(sessionLabel(session, after)).toContain("Hết hạn");
    expect(sessionLabel({...session, state: "aborting"}, before)).toContain("giữ chỗ");
  });
});

describe("Flycam Studio receipt handoff", () => {
  const dsm = {file: "DSM.tif", kind: "dsm", bytes: 3, sha256: "a".repeat(64), partBytes: 16 * 1024 * 1024,
    parts: [{number: 1, size: 3, checksum_sha256: "x"}]};
  const receipt = {runId: "r", epsg: 9210, items: [dsm]};

  it("picks the receipt entry by exact name and size, and nothing else", () => {
    expect(receiptItemFor(receipt, {name: "DSM.tif", size: 3})).toBe(dsm);
    expect(receiptItemFor(receipt, {name: "DSM.tif", size: 4})).toBeNull();
    expect(receiptItemFor(receipt, {name: "dsm.tif", size: 3})).toBeNull();
  });
});

describe("Cloud Drive panel rendering", () => {
  it("makes no request while rendering and starts in a loading state", () => {
    const fetchImpl = vi.fn<typeof fetch>();
    const client = new ApiClient({baseUrl: "/api/v1", fetchImpl});
    expect(renderToString(<CloudUploadPanel client={client} org="o" pid="p"/>)).toContain("Đang tải hạn mức Cloud Drive");
    expect(fetchImpl).not.toHaveBeenCalled();
  });

  it("offers the tab in Transfers without mounting the panel until it is opened", () => {
    const html = renderToString(<TransferTool org="o" pid="p"/>);
    expect(html).toContain("Cloud Drive (thử nghiệm)");
    expect(html).not.toContain("cloud-upload-panel");
  });
});
