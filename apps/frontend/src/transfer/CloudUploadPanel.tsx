import {useCallback, useEffect, useRef, useState} from "react";
import {Alert, Button, Checkbox, Popconfirm, Progress, Space, Table} from "@openvietgis/ui-react/arco";
import {
  abortCloudUpload, cloudPartSize, completeAndRecheck, getCloudStorageQuota, getCloudUpload, listCloudUploads,
  loadCsrfToken, matchesReceipt, parseCloudUploadReceipt, planCloudUpload, publishCloudUploadRaster, startCloudUpload, uploadCloudParts,
  verifyCloudUploadResume, CloudUploadError, CLOUD_RECEIPT_MAX_BYTES, TransferApiError, type ApiClient,
  type CloudStorageQuota, type CloudUpload, type CloudUploadPlanPart, type CloudUploadReceipt,
  type CloudUploadReceiptItem,
} from "@openvietgis/client-sdk";

/**
 * ADR-010 Cloud Drive upload candidate inside the existing Transfers tool.
 * The server ledger owns durable sessions. The selected local File and confirmed part set
 * live only in component memory; signed URLs are never stored or logged. Unmount stops local
 * work. Reopen and reselect the original file to verify the same server session; expiry alone
 * never releases reserved quota.
 */

export type CloudGate =
  | {kind: "loading"}
  | {kind: "disabled"}
  | {kind: "error"; message: string}
  | {kind: "no-quota"; quota: CloudStorageQuota}
  | {kind: "read-only"; quota: CloudStorageQuota}
  | {kind: "ready"; quota: CloudStorageQuota};

/** Fail closed: a 404 means the candidate is off; provisioned quota alone is not write access. */
export function cloudGate(result: {quota: CloudStorageQuota} | {error: unknown}): CloudGate {
  if ("error" in result) {
    return result.error instanceof TransferApiError && result.error.status === 404
      ? {kind: "disabled"}
      : {kind: "error", message: "Không tải được hạn mức Cloud Drive."};
  }
  const {quota} = result;
  if (!quota.enabled) return {kind: "no-quota", quota};
  return quota.uploads_enabled ? {kind: "ready", quota} : {kind: "read-only", quota};
}

export type Phase =
  | "ready" | "hashing" | "starting" | "start-unknown" | "uploading" | "paused" | "part-failed"
  | "completing" | "complete-unknown" | "committed" | "released" | "refused";

/** Where a session read from the server leaves the local job. Never assumes failure. */
export function phaseOf(upload: CloudUpload | null): Phase {
  if (!upload) return "complete-unknown";
  switch (upload.state) {
    case "committed": return "committed";
    case "released": return "released";
    case "uploading": return "part-failed";
    case "aborting": return "complete-unknown";
    default: return upload.provider_outcome_unknown || upload.state === "completing" ? "complete-unknown" : "start-unknown";
  }
}

interface Job {
  file: File;
  idempotencyKey: string;
  plan: {partBytes: number; parts: CloudUploadPlanPart[]} | null;
  upload: CloudUpload | null;
  confirmed: Set<number>;
  /** A listed session this file must match exactly before any part is sent again. */
  resumeOf: CloudUpload | null;
  /** A Flycam Studio verified product this file must match part by part before anything starts. */
  expected: CloudUploadReceiptItem | null;
}

/** The receipt entry for a chosen file: same name and size; the checksums are checked after hashing. */
export function receiptItemFor(receipt: CloudUploadReceipt, file: {name: string; size: number}): CloudUploadReceiptItem | null {
  return receipt.items.find(item => item.file === file.name && item.bytes === file.size) ?? null;
}

const expired = (upload: CloudUpload, nowMs: number) => {
  const time = Date.parse(upload.expires_at);
  return !Number.isFinite(time) || time <= nowMs;
};

/** Only a live uploading session can take a re-selected file; the server re-verifies it. */
export function resumable(upload: CloudUpload, nowMs: number): boolean {
  return upload.state === "uploading" && !upload.provider_outcome_unknown && !expired(upload, nowMs);
}

/** Unknown provider outcomes and committed objects must never be aborted from the list. */
export function cancellable(upload: CloudUpload): boolean {
  return !upload.provider_outcome_unknown && (
    upload.state === "pending" || upload.state === "uploading" || upload.state === "aborting"
  );
}

/** Status as the ledger records it. Committed is stored, never a published layer. */
export function sessionLabel(upload: CloudUpload, nowMs: number): string {
  switch (upload.state) {
    case "pending": return upload.provider_outcome_unknown ? "Chưa rõ kết quả tạo phiên (đang giữ chỗ)" : "Đang chuẩn bị";
    case "uploading": return expired(upload, nowMs) ? "Hết hạn, vẫn giữ chỗ (hãy hủy)" : "Đang tải lên";
    case "completing": return "Chưa rõ kết quả hoàn tất (đang giữ chỗ)";
    case "committed": return "Đã lưu, chưa phải lớp bản đồ";
    case "aborting": return "Đang hủy, chờ dọn dẹp (đang giữ chỗ)";
    case "released": return "Đã hủy";
  }
}

/** Server publication limit for this candidate (SPEC 103): a committed GeoTIFF of at most 64 GiB.
 * Above 64 MiB the server renders its finest internal overview within the pixel budget. */
export const CLOUD_PUBLISH_MAX_BYTES = 64 * 1024 * 1024 * 1024;

/** A committed GeoTIFF the server can render as a project raster layer. */
export function publishable(upload: CloudUpload): boolean {
  return upload.state === "committed" && /\.tiff?$/i.test(upload.filename)
    && upload.total_bytes <= CLOUD_PUBLISH_MAX_BYTES;
}

/** Layer name from the stored file name, without its extension, at most 160 characters. */
export function layerName(filename: string): string {
  return (filename.replace(/\.tiff?$/i, "").trim() || filename).slice(0, 160);
}

/** Why a publication did not finish. Publishing is idempotent, so an unknown result can be retried. */
export function publishFailure(failed: unknown): string {
  const status = failed instanceof TransferApiError ? failed.status : 0;
  switch (status) {
    case 403: return "Bạn chưa có quyền chỉnh sửa raster của dự án này.";
    case 404: return "Chưa bật đăng lớp từ Cloud, hoặc không tìm thấy tệp đã lưu của bạn.";
    case 409: return "Tệp trên Cloud đã thay đổi hoặc không còn đúng phiên bản đã lưu; không đăng.";
    case 413: return "Tệp vượt giới hạn đăng (GeoTIFF tối đa 64 GiB; tệp lớn cần overview nội bộ dạng COG), hoặc dự án đã hết hạn mức raster.";
    case 422: return "Tệp không phải GeoTIFF hợp lệ có hệ tọa độ EPSG, hoặc không có đủ băng cho cách hiển thị đã chọn.";
    case 429: return "Bộ xử lý raster đang bận; thử lại sau ít phút.";
    case 504: return "Cloud hoặc bộ xử lý raster quá thời gian cho phép; thử lại sau. Tệp chỉ được đăng một lần.";
    default: return "Chưa xác nhận được kết quả đăng. Thử lại an toàn: tệp chỉ được đăng một lần.";
  }
}

const when = new Intl.DateTimeFormat("vi-VN", {dateStyle: "short", timeStyle: "short"});
const PAGE = 20;

/** The caller's own sessions from the server ledger, loaded on demand, one page at a time. */
function ServerSessions({client, org, pid, canAct, busy, refresh, onResume, onAbort}: {
  client: ApiClient; org: string; pid: string; canAct: boolean; busy: boolean; refresh: number;
  onResume: (upload: CloudUpload) => void; onAbort: (upload: CloudUpload) => Promise<void>;
}) {
  const [items, setItems] = useState<CloudUpload[] | null>(null);
  const [cursors, setCursors] = useState<string[]>([]);
  const [next, setNext] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState("");
  const latest = useRef(0);
  const live = useRef(true);
  useEffect(() => { live.current = true; return () => { live.current = false; latest.current += 1; }; }, []);

  // Only the newest request may update the list; earlier answers and unmounted panels are ignored.
  const load = useCallback(async (stack: string[]) => {
    const request = ++latest.current;
    setLoading(true);
    setError("");
    const cursor = stack.at(-1);
    try {
      const page = await listCloudUploads(client, org, pid, cursor === undefined ? {limit: PAGE} : {limit: PAGE, cursor});
      if (!live.current || request !== latest.current) return;
      setItems(page.items);
      setNext(page.next_cursor);
      setCursors(stack);
    } catch (failed) {
      if (!live.current || request !== latest.current) return;
      // Do not retain protected file metadata after the server refuses a refresh.
      setItems(null);
      setNext(null);
      setCursors([]);
      setError(failed instanceof TransferApiError && failed.status === 404
        ? "Danh sách phiên chưa được bật trên máy chủ này." : "Không tải được danh sách phiên.");
    } finally {
      if (live.current && request === latest.current) setLoading(false);
    }
  }, [client, org, pid]);

  useEffect(() => { void load([]); }, [load, refresh]);

  const [publishing, setPublishing] = useState<string | null>(null);
  const [notice, setNotice] = useState("");
  // Explicit, per-row consent; the map's raster catalog reloads on the same host afterwards.
  const publish = async (upload: CloudUpload, render: "rgb" | "band") => {
    if (!canAct || busy || publishing !== null || !publishable(upload)) return;
    setPublishing(`${upload.id}/${render}`);
    setError("");
    setNotice("");
    try {
      await loadCsrfToken(client);
      const {layer, created} = await publishCloudUploadRaster(client, org, pid, {
        upload_id: upload.id, name: layerName(upload.filename), render,
      });
      if (!live.current) return;
      setNotice(created ? `Đã đăng lớp raster «${layer.name}» lên bản đồ dự án.` : `Lớp «${layer.name}» đã có trên bản đồ dự án.`);
      window.dispatchEvent(new CustomEvent("ovg:raster-layers-changed"));
    } catch (failed) {
      if (live.current) setError(publishFailure(failed));
    } finally {
      if (live.current) setPublishing(null);
    }
  };

  const abortListed = async (upload: CloudUpload) => {
    if (!canAct || busy || !cancellable(upload)) return;
    try {
      await onAbort(upload);
    } catch (failed) {
      if (live.current) setError(failed instanceof TransferApiError && failed.status === 409
        ? "Chưa thể hủy phiên này; làm mới danh sách để kiểm tra trạng thái." : "Chưa xác nhận được kết quả hủy. Phiên vẫn cần được kiểm tra.");
    }
  };

  const now = Date.now();
  return <section aria-label="Phiên tải lên của bạn">
    <h4>Phiên tải lên của bạn trong dự án</h4>
    <p><small>Từ sổ ghi của máy chủ, chỉ phiên do bạn tạo. Tệp đã lưu chỉ thành lớp bản đồ khi bạn đăng nó (GeoTIFF tối đa 64 GiB; trên 64 MiB thì hiển thị từ overview nội bộ trong giới hạn điểm ảnh); tệp gốc vẫn giữ nguyên. Chưa hỗ trợ tải xuống hay xóa.</small></p>
    <Space wrap>
      <Button loading={loading} onClick={() => void load([])}>{items ? "Làm mới" : "Tải danh sách"}</Button>
      {cursors.length > 0 && <Button disabled={loading} onClick={() => void load([])}>Trang đầu</Button>}
      {next && <Button disabled={loading} onClick={() => void load([...cursors, next])}>Trang sau</Button>}
    </Space>
    {error && <Alert type="warning" content={error}/>}
    {notice && <Alert type="success" content={notice}/>}
    {items && <Table rowKey="id" pagination={false} data={items} noDataElement={<p>Chưa có phiên nào.</p>} columns={[
      {title: "Tệp", dataIndex: "filename"},
      {title: "Dung lượng", dataIndex: "total_bytes", render: (_: unknown, item: CloudUpload) => formatBytes(item.total_bytes)},
      {title: "Trạng thái", dataIndex: "state", render: (_: unknown, item: CloudUpload) => sessionLabel(item, now)},
      {title: "Tạo lúc", dataIndex: "created_at", render: (_: unknown, item: CloudUpload) => when.format(new Date(item.created_at))},
      {title: "", dataIndex: "id", render: (_: unknown, item: CloudUpload) => canAct
        ? <Space wrap>
          {resumable(item, now) && <Button size="small" disabled={busy || loading} onClick={() => onResume(item)}>Tiếp tục với tệp gốc</Button>}
          {cancellable(item) && <Popconfirm title="Hủy phiên này? Hạn mức chỉ được trả lại khi máy chủ xác nhận dọn dẹp." onOk={() => void abortListed(item)}>
            <Button size="small" status="danger" disabled={busy || loading}>Hủy phiên</Button>
          </Popconfirm>}
          {publishable(item) && <Popconfirm title="Đăng ảnh màu (băng 1–3) thành lớp raster của dự án? Máy chủ đọc lại đúng phiên bản đã lưu; tệp gốc giữ nguyên." onOk={() => void publish(item, "rgb")}>
            <Button size="small" loading={publishing === `${item.id}/rgb`} disabled={busy || loading || publishing !== null}>Đăng ảnh màu</Button>
          </Popconfirm>}
          {publishable(item) && <Popconfirm title="Đăng băng 1 (DSM/DTM) thành lớp raster của dự án? Máy chủ đọc lại đúng phiên bản đã lưu; tệp gốc giữ nguyên." onOk={() => void publish(item, "band")}>
            <Button size="small" loading={publishing === `${item.id}/band`} disabled={busy || loading || publishing !== null}>Đăng mô hình độ cao</Button>
          </Popconfirm>}
        </Space> : null},
    ]}/>}
  </section>;
}

interface History {id: number; filename: string; bytes: number; outcome: string}

const size = new Intl.NumberFormat("vi-VN", {maximumFractionDigits: 1});
export function formatBytes(bytes: number): string {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes, unit = 0;
  while (value >= 1024 && unit < units.length - 1) { value /= 1024; unit += 1; }
  return size.format(value) + " " + units[unit];
}

function failure(error: unknown): string {
  if (error instanceof CloudUploadError) return error.message;
  if (error instanceof TransferApiError) {
    if (error.status === 413) return "Vượt hạn mức Cloud Drive của tổ chức.";
    if (error.status === 403) return "Không có quyền tải lên dự án này.";
    if (error.code === "CLOUD_UPLOAD_EXPIRED") return "Phiên tải lên đã hết hạn; hãy hủy phiên để giải phóng hạn mức.";
    return `Máy chủ từ chối (${error.status} ${error.code}).`;
  }
  return "Mất kết nối hoặc máy chủ không phản hồi.";
}

/** Unknown, not refused: a network failure or provider-unknown answer to a mutation. */
function outcomeUnknown(error: unknown): boolean {
  if (!(error instanceof TransferApiError)) return !(error instanceof CloudUploadError);
  return error.status >= 500 || error.code === "CLOUD_UPLOAD_OUTCOME_UNKNOWN" || error.code === "CLOUD_UPLOAD_IN_PROGRESS";
}

const isAbort = (error: unknown) => error instanceof DOMException && error.name === "AbortError";

export function CloudUploadPanel({client, org, pid}: {client: ApiClient; org: string; pid: string}) {
  const [gate, setGate] = useState<CloudGate>({kind: "loading"});
  const [job, setJob] = useState<Job | null>(null);
  const [phase, setPhase] = useState<Phase>("ready");
  const [note, setNote] = useState("");
  const [blocked, setBlocked] = useState("");
  const [consent, setConsent] = useState(false);
  const [checking, setChecking] = useState(false);
  const [resumeTarget, setResumeTarget] = useState<CloudUpload | null>(null);
  const [receipt, setReceipt] = useState<CloudUploadReceipt | null>(null);
  const [receiptError, setReceiptError] = useState("");
  const [receiptLoading, setReceiptLoading] = useState(false);
  const receiptReading = useRef(false);
  const [listRefresh, setListRefresh] = useState(0);
  const actionLock = useRef(false);
  const historyId = useRef(0);
  const [hashed, setHashed] = useState(0);
  const [confirmedBytes, setConfirmedBytes] = useState(0);
  const [history, setHistory] = useState<History[]>([]);
  const live = useRef(true);
  const controller = useRef<AbortController | null>(null);
  const current = useRef<Job | null>(null);

  // Each update checks that the panel and the job are still the current ones.
  const guard = useCallback((owner: Job, update: () => void) => {
    if (live.current && current.current === owner) update();
  }, []);

  const loadQuota = useCallback(() => {
    getCloudStorageQuota(client, org, pid)
      .then(quota => { if (live.current) setGate(cloudGate({quota})); })
      .catch((error: unknown) => { if (live.current) setGate(cloudGate({error})); });
  }, [client, org, pid]);

  useEffect(() => {
    live.current = true;
    loadQuota();
    return () => {
      live.current = false;
      controller.current?.abort();
    };
  }, [loadQuota]);

  const finish = (owner: Job, outcome: string) => {
    guard(owner, () => {
      historyId.current += 1;
      const id = historyId.current;
      setHistory(list => [{id, filename: owner.file.name, bytes: owner.file.size, outcome}, ...list].slice(0, 20));
      setListRefresh(value => value + 1);
      if (outcome === "Đã lưu") setConfirmedBytes(owner.file.size);
      loadQuota();
    });
  };

  // A job that may own a server session must be finished or cancelled before it is replaced.
  const busyJob = () => receiptReading.current || actionLock.current || !!controller.current
    || (!!current.current && !["committed", "released"].includes(phase) && (!!current.current.upload || phase === "start-unknown"));

  const choose = (file: File | undefined, target: CloudUpload | null = resumeTarget) => {
    if (busyJob()) return;
    const expected = file && receipt && !target ? receiptItemFor(receipt, file) : null;
    const next = file
      ? {file, idempotencyKey: crypto.randomUUID(), plan: null, upload: null, confirmed: new Set<number>(), resumeOf: target, expected}
      : null;
    current.current = next;
    setJob(next);
    setConsent(false);
    setHashed(0);
    setConfirmedBytes(0);
    setPhase("ready");
    setNote("");
    setBlocked("");
    if (!file || gate.kind !== "ready") return;
    try {
      cloudPartSize(file.size);
      // A different size is certainly another file; equal size still has to pass the checksum check.
      if (target && file.size !== target.total_bytes) setBlocked("Tệp đã chọn khác dung lượng phiên cần tiếp tục.");
      else if (receiptError && !target) setBlocked("Biên nhận chưa hợp lệ. Chọn lại biên nhận hoặc bỏ chọn trước khi tải.");
      else if (receipt && !target && !expected) setBlocked("Tệp này không có trong biên nhận sản phẩm (khác tên hoặc dung lượng).");
      else if (!target && file.size > gate.quota.available_bytes) setBlocked("Tệp lớn hơn dung lượng còn trống của tổ chức.");
    } catch (error) {
      setBlocked(failure(error));
    }
  };

  /** A receipt only narrows which files may be uploaded; it never grants anything on the server. */
  const loadReceipt = async (file: File | undefined) => {
    if (busyJob()) return;
    choose(undefined);
    setReceiptError("");
    setReceipt(null);
    if (!file) return;
    if (file.size > CLOUD_RECEIPT_MAX_BYTES) {
      setReceiptError("Biên nhận sản phẩm quá lớn.");
      return;
    }
    receiptReading.current = true;
    setReceiptLoading(true);
    try {
      const parsed = parseCloudUploadReceipt(await file.text());
      if (live.current) setReceipt(parsed);
    } catch {
      if (live.current) setReceiptError("Biên nhận sản phẩm không hợp lệ.");
    } finally {
      receiptReading.current = false;
      if (live.current) setReceiptLoading(false);
    }
  };

  const pickResume = (target: CloudUpload | null) => {
    if (busyJob()) return;
    setResumeTarget(target);
    choose(undefined, target);
  };

  /** Runs, or resumes, the one job of this panel. The same file, plan and key every time. */
  const run = async (owner: Job) => {
    if (receiptReading.current || actionLock.current || controller.current || !live.current || current.current !== owner) return;
    const abort = new AbortController();
    controller.current = abort;
    const set = (next: Phase, message = "") => guard(owner, () => { setPhase(next); setNote(message); });
    try {
      if (!owner.plan) {
        set("hashing");
        owner.plan = await planCloudUpload(owner.file, {signal: abort.signal, onHashed: bytes => guard(owner, () => setHashed(bytes))});
      }
      abort.signal.throwIfAborted();
      if (owner.expected && !owner.upload && !matchesReceipt(owner.plan, owner.expected)) {
        set("refused", "Tệp không khớp từng phần với sản phẩm đã kiểm tra trong biên nhận; không có gì được gửi.");
        return;
      }
      if (owner.resumeOf && !owner.upload) {
        // Resume: the server compares every part checksum with the stored plan. Nothing is
        // reserved or started; a mismatch sends nothing.
        set("starting");
        await loadCsrfToken(client);
        abort.signal.throwIfAborted();
        try {
          owner.upload = await verifyCloudUploadResume(client, org, pid, owner.resumeOf.id, {
            revision: owner.resumeOf.revision, parts: owner.plan.parts,
          });
        } catch (error) {
          set("refused", error instanceof TransferApiError && error.code === "CLOUD_UPLOAD_FILE_MISMATCH"
            ? "Tệp đã chọn không khớp phiên này; không có dữ liệu nào được gửi."
            : error instanceof TransferApiError && error.status === 409
              ? "Phiên đã thay đổi hoặc hết hạn; hãy tải lại danh sách."
              : failure(error));
          return;
        }
      }
      if (!owner.upload || owner.upload.state === "pending") {
        // Never start a second upload for a resume job.
        if (owner.resumeOf) { set("refused", "Phiên không còn ở trạng thái tiếp tục được."); return; }
        set("starting");
        await loadCsrfToken(client);
        abort.signal.throwIfAborted();
        try {
          owner.upload = await startCloudUpload(client, org, pid, {
            idempotency_key: owner.idempotencyKey, filename: owner.file.name, parts: owner.plan.parts,
          });
        } catch (error) {
          if (outcomeUnknown(error) || phase === "start-unknown") {
            set("start-unknown", "Chưa rõ máy chủ đã tạo phiên hay chưa. Kiểm tra lại sẽ gửi đúng yêu cầu cũ, không tạo phiên thứ hai.");
          } else {
            set("refused", failure(error));
          }
          return;
        }
      }
      abort.signal.throwIfAborted();
      if (owner.upload.state !== "uploading") {
        set(phaseOf(owner.upload));
        if (owner.upload.state === "committed") finish(owner, "Đã lưu");
        return;
      }
      set("uploading");
      const bytes = () => owner.plan!.parts.filter(part => owner.confirmed.has(part.number)).reduce((sum, part) => sum + part.size, 0);
      guard(owner, () => setConfirmedBytes(bytes()));
      await uploadCloudParts({
        client, organizationId: org, projectId: pid, uploadId: owner.upload.id, file: owner.file,
        partBytes: owner.plan.partBytes, parts: owner.plan.parts, confirmed: owner.confirmed, signal: abort.signal,
        onConfirmed: part => { owner.confirmed.add(part.number); guard(owner, () => setConfirmedBytes(bytes())); },
      });
      abort.signal.throwIfAborted();
      set("completing");
      await loadCsrfToken(client);
      abort.signal.throwIfAborted();
      const result = await completeAndRecheck(client, org, pid, owner.upload);
      if (result.upload) owner.upload = result.upload;
      const next = phaseOf(result.upload);
      if (next === "part-failed") {
        // The provider did not hold the declared parts: resend all of them with the same checksums.
        owner.confirmed.clear();
        guard(owner, () => setConfirmedBytes(0));
        set(next, "Kho lưu trữ chưa nhận đủ các phần đã khai báo. Tiếp tục sẽ gửi lại các phần với cùng mã kiểm tra.");
      } else if (next === "complete-unknown") {
        set(next, "Chưa rõ kết quả hoàn tất; phiên vẫn được giữ chỗ và sẽ không tự thử lại. Bấm Kiểm tra trạng thái sau.");
      } else {
        set(next);
        if (next === "committed") finish(owner, "Đã lưu");
      }
    } catch (error) {
      if (isAbort(error)) set(phase === "start-unknown" && !owner.upload ? "start-unknown" : "paused", "Đã tạm dừng. Phần đang gửi dở sẽ được gửi lại khi tiếp tục.");
      else if (owner.upload) set("part-failed", failure(error));
      else set(phase === "start-unknown" ? "start-unknown" : "refused", failure(error));
    } finally {
      if (controller.current === abort) controller.current = null;
    }
  };

  /** Read-only check of the recorded session; never re-sends a mutation. */
  const recheck = async (owner: Job) => {
    if (!owner.upload) return run(owner); // unknown start: replay with the same idempotency key
    if (controller.current || actionLock.current || !live.current) return;
    actionLock.current = true;
    setChecking(true);
    try {
      owner.upload = await getCloudUpload(client, org, pid, owner.upload.id);
      const next = phaseOf(owner.upload);
      guard(owner, () => { setPhase(next === "part-failed" ? "paused" : next); setNote(""); });
      if (next === "committed") finish(owner, "Đã lưu");
      if (next === "released") finish(owner, "Đã hủy");
    } catch (error) {
      guard(owner, () => setNote(failure(error)));
    } finally {
      actionLock.current = false;
      guard(owner, () => setChecking(false));
    }
  };

  const cancel = async (owner: Job) => {
    if (controller.current || actionLock.current || !live.current) return;
    if (!owner.upload) {
      if (phase !== "start-unknown") choose(undefined);
      return;
    }
    actionLock.current = true;
    setChecking(true);
    try {
      await loadCsrfToken(client);
      if (!live.current || current.current !== owner) return;
      owner.upload = await abortCloudUpload(client, org, pid, owner.upload.id, owner.upload.revision);
      guard(owner, () => { setPhase(phaseOf(owner.upload)); setNote("Đã hủy phiên và giải phóng hạn mức."); });
      finish(owner, "Đã hủy");
      loadQuota();
    } catch (error) {
      guard(owner, () => setNote(
        error instanceof TransferApiError && error.status === 409
          ? "Không thể hủy lúc này: kết quả tạo/hoàn tất chưa xác định hoặc phiên đã đổi. Bấm Kiểm tra trạng thái."
          : failure(error),
      ));
    } finally {
      actionLock.current = false;
      guard(owner, () => setChecking(false));
    }
  };

  const cancelListed = async (upload: CloudUpload) => {
    if (busyJob() || gate.kind !== "ready" || !cancellable(upload)) return;
    actionLock.current = true;
    setChecking(true);
    try {
      await loadCsrfToken(client);
      if (!live.current) return;
      const result = await abortCloudUpload(client, org, pid, upload.id, upload.revision);
      if (result.state !== "released") throw Error("CLEANUP_NOT_CONFIRMED");
      if (live.current) {
        if (resumeTarget?.id === result.id) {
          current.current = null;
          setResumeTarget(null);
          setJob(null);
          setConsent(false);
          setPhase("ready");
          setBlocked("");
          setNote("");
        }
        loadQuota();
        setListRefresh(value => value + 1);
      }
    } finally {
      actionLock.current = false;
      if (live.current) setChecking(false);
    }
  };

  if (gate.kind === "loading") return <p role="status">Đang tải hạn mức Cloud Drive…</p>;
  if (gate.kind === "disabled") return <Alert type="info" content="Cloud Drive chưa được bật trên máy chủ này."/>;
  if (gate.kind === "error") {
    return <Space direction="vertical"><Alert type="error" content={gate.message}/>
      <Button onClick={() => { setGate({kind: "loading"}); loadQuota(); }}>Thử tải lại</Button></Space>;
  }
  const quota = gate.quota;
  const usage = quota.limit_bytes === null ? null
    : `Đã dùng ${formatBytes(quota.committed_bytes)}, đang giữ chỗ ${formatBytes(quota.reserved_bytes)}, còn trống ${formatBytes(quota.available_bytes)} / ${formatBytes(quota.limit_bytes)}.`;
  // Listing needs only project read; uploads and resume need the separate write enablement.
  const sessionActionsBusy = receiptLoading || checking || phase === "hashing" || phase === "starting" || phase === "uploading"
    || phase === "completing" || (!!job && !["committed", "released"].includes(phase) && (!!job.upload || phase === "start-unknown"));
  const sessions = <ServerSessions client={client} org={org} pid={pid} canAct={gate.kind === "ready"}
    busy={sessionActionsBusy} refresh={listRefresh} onResume={pickResume} onAbort={cancelListed}/>;
  if (gate.kind === "no-quota") {
    return <Space direction="vertical" style={{width: "100%"}}>
      <Alert type="info" content="Tổ chức chưa được cấp hạn mức Cloud Drive; không thể tải tệp mới."/>{sessions}
    </Space>;
  }
  if (gate.kind === "read-only") {
    return <Space direction="vertical" style={{width: "100%"}}>
      <Alert type="warning" title="Đã cấp hạn mức, chưa bật tải lên"
        content={`${usage ?? ""} Máy chủ chưa cho phép tải lên Cloud Drive (bản thử nghiệm).`}/>{sessions}
    </Space>;
  }

  const active = phase === "hashing" || phase === "starting" || phase === "uploading" || phase === "completing";
  const total = job?.file.size ?? 0;
  const terminal = phase === "committed" || phase === "released";
  // A reserved session already holds its quota, so only a new file is checked against it.
  const canStart = !!job && consent && !blocked && !receiptLoading && (!receiptError || !!job.resumeOf) && !active && !checking && !terminal && phase !== "complete-unknown";
  // A session that may exist on the server must be finished or cancelled before another file is chosen.
  const locked = receiptLoading || active || checking || (!!job && !terminal && (!!job.upload || phase === "start-unknown"));
  const resumeLabel = phase === "start-unknown" ? "Kiểm tra lại"
    : job?.resumeOf && !job.upload ? "Kiểm tra tệp và tiếp tục"
    : job?.upload || job?.plan ? "Tiếp tục" : "Bắt đầu tải lên";

  return <div data-testid="cloud-upload-panel"><Space direction="vertical" style={{width: "100%"}}>
    <Alert type="info" content="Bản thử nghiệm: tải tệp lên kho Cloud của tổ chức. Chưa có tải xuống, xóa hay công bố lớp bản đồ."/>
    {usage && <p>{usage}</p>}
    {resumeTarget && <Alert type="info" title={`Tiếp tục phiên: ${resumeTarget.filename} · ${formatBytes(resumeTarget.total_bytes)}`}
      content={<Space direction="vertical">
        <span>Chọn lại đúng tệp gốc. Tệp sẽ được tính SHA-256 từng phần và máy chủ so khớp toàn bộ trước khi gửi lại; tên hay dung lượng giống nhau là chưa đủ.</span>
        <Button size="small" disabled={locked} onClick={() => pickResume(null)}>Bỏ chọn phiên, tải tệp mới</Button>
      </Space>}/>}
    {!resumeTarget && <label className="form-row">
      <span>Biên nhận Flycam Studio (không bắt buộc)</span>
      <input type="file" accept=".json,application/json" disabled={locked} onChange={event => void loadReceipt(event.target.files?.[0])}/>
    </label>}
    {receiptLoading && <p role="status">Đang kiểm tra biên nhận sản phẩm…</p>}
    {receiptError && !resumeTarget && <Alert type="warning" content={receiptError}/>}
    {(receipt || receiptError) && !resumeTarget && <Button size="small" disabled={locked} onClick={() => void loadReceipt(undefined)}>Bỏ biên nhận</Button>}
    {receipt && !resumeTarget && <Alert type="info" content={`Biên nhận lần chạy ${receipt.runId.slice(0, 8)} · EPSG:${receipt.epsg} · ${receipt.items.length} sản phẩm đã kiểm tra. Chỉ tệp khớp từng phần với biên nhận mới được tải lên; tệp tải lên vẫn chưa phải lớp bản đồ.`}/>}
    <label className="form-row">
      <span>{resumeTarget ? "Tệp gốc" : receipt ? "Tệp sản phẩm trong thư mục đã xuất" : "Tệp"}</span>
      <input type="file" disabled={locked} onChange={event => choose(event.target.files?.[0])}/>
    </label>
    {job && <>
      <p>{job.file.name} · {formatBytes(total)}{job.plan ? ` · ${job.plan.parts.length} phần` : ""}</p>
      {job.expected && <p>Đối chiếu biên nhận: {job.expected.kind} · SHA-256 {job.expected.sha256.slice(0, 12)}…</p>}
      <Checkbox checked={consent} disabled={active || !!job.upload} onChange={(checked: boolean) => setConsent(checked)}>
        {job.resumeOf ? "Tôi đồng ý gửi lại tệp này vào phiên đã chọn trên kho Cloud của tổ chức."
          : "Tôi đồng ý tải tệp này lên kho Cloud của tổ chức cho dự án hiện tại."}
      </Checkbox>
      {phase === "hashing" && <p role="status">Đang tính SHA-256: {formatBytes(hashed)} / {formatBytes(total)}</p>}
      {(job.upload || phase === "uploading") && <>
        <Progress percent={total ? Math.floor((confirmedBytes / total) * 100) : 0} status={phase === "committed" ? "success" : "normal"}/>
        <p role="status">Đã được kho lưu trữ xác nhận: {formatBytes(confirmedBytes)} / {formatBytes(total)}</p>
      </>}
      {blocked && <Alert type="warning" content={blocked}/>}
      {note && <Alert type={phase === "committed" ? "success" : phase === "paused" ? "info" : "warning"} content={note}/>}
      {phase === "committed" && <Alert type="success" content="Đã lưu và kiểm tra trên kho Cloud. Tệp chưa phải là lớp bản đồ."/>}
      <Space wrap>
        <Button type="primary" disabled={!canStart} loading={active} onClick={() => void run(job)}>{resumeLabel}</Button>
        {(phase === "hashing" || phase === "uploading") && <Button onClick={() => controller.current?.abort()}>Tạm dừng</Button>}
        {(phase === "complete-unknown" || phase === "paused" || phase === "part-failed") && job.upload
          && <Button disabled={checking || active} onClick={() => void recheck(job)}>Kiểm tra trạng thái</Button>}
        {!terminal && phase !== "completing" && (job.upload || phase !== "start-unknown") && <Popconfirm title="Hủy phiên tải lên và giải phóng hạn mức?" onOk={() => void cancel(job)}>
          <Button status="danger" disabled={active || checking}>Hủy phiên</Button>
        </Popconfirm>}
        {terminal && <Button disabled={checking} onClick={() => choose(undefined)}>Tải tệp khác</Button>}
      </Space>
    </>}
    <section aria-label="Phiên trong lần mở này">
      <h4>Phiên trong lần mở này</h4>
      <p><small>Tiến độ của tệp đang chọn chỉ lưu trong bộ nhớ. Khi mở lại công cụ, chọn phiên trong danh sách máy chủ và chọn lại tệp gốc để tiếp tục nếu phiên còn hiệu lực.</small></p>
      {history.length ? <ul>{history.map(item => <li key={item.id}>{item.filename} · {formatBytes(item.bytes)} · {item.outcome}</li>)}</ul>
        : <p>Chưa có phiên nào.</p>}
    </section>
    {sessions}
  </Space></div>;
}