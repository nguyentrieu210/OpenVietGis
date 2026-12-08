import type { ApiClient } from "./http";
import {
  completeCloudUpload,
  getCloudUpload,
  presignCloudUploadPart,
  type CloudPartUpload,
  type CloudUpload,
  type StartCloudUpload
} from "./transfers";

/**
 * ADR-010 browser multipart upload helper (QA candidate).
 *
 * Memory stays bounded: one part is read at a time, for hashing and again for sending.
 * Parts go straight to the provider through short signed URLs that this module validates
 * and never logs or stores. Nothing here retries a provider mutation on its own.
 */

const MiB = 1024 * 1024;
export const CLOUD_MAX_PARTS = 10_000;
export const CLOUD_DEFAULT_PART_BYTES = 16 * MiB;
/** The largest part this client reads at once; larger files are refused, never loaded whole. */
export const CLOUD_MAX_CLIENT_PART_BYTES = 64 * MiB;
export const CLOUD_MAX_FILE_BYTES = CLOUD_MAX_CLIENT_PART_BYTES * CLOUD_MAX_PARTS;

export type CloudUploadPlanPart = StartCloudUpload["parts"][number];
/** A file or any blob-like source; `slice` is the only way bytes are read. */
export type CloudUploadSource = Pick<Blob, "size" | "slice">;

export type CloudUploadErrorCode =
  | "EMPTY_FILE"
  | "FILE_TOO_LARGE"
  | "UNSAFE_SIGNED_REQUEST"
  | "PART_FAILED"
  | "INVALID_RECEIPT";

export class CloudUploadError extends Error {
  constructor(
    public readonly code: CloudUploadErrorCode,
    message: string,
    public readonly partNumber?: number,
    public readonly status?: number
  ) {
    super(message);
    this.name = "CloudUploadError";
  }
}

/** 16 MiB parts, grown in whole MiB only when the file needs more than 10,000 parts. */
export function cloudPartSize(totalBytes: number): number {
  if (!Number.isSafeInteger(totalBytes) || totalBytes < 1) {
    throw new CloudUploadError("EMPTY_FILE", "The file is empty.");
  }
  const needed = Math.ceil(totalBytes / CLOUD_MAX_PARTS);
  const size = Math.max(CLOUD_DEFAULT_PART_BYTES, Math.ceil(needed / MiB) * MiB);
  if (size > CLOUD_MAX_CLIENT_PART_BYTES) {
    throw new CloudUploadError("FILE_TOO_LARGE", "The file is larger than this client can upload.");
  }
  return size;
}

function partRange(part: CloudUploadPlanPart, partBytes: number): [number, number] {
  const start = (part.number - 1) * partBytes;
  return [start, start + part.size];
}

function base64(bytes: ArrayBuffer): string {
  return btoa(String.fromCharCode(...new Uint8Array(bytes)));
}

/** Consecutive parts with the SHA-256 the provider will verify. One part in memory at a time. */
export async function planCloudUpload(
  file: CloudUploadSource,
  options: { signal?: AbortSignal; onHashed?: (bytes: number) => void } = {}
): Promise<{ partBytes: number; parts: CloudUploadPlanPart[] }> {
  const partBytes = cloudPartSize(file.size);
  const parts: CloudUploadPlanPart[] = [];
  for (let start = 0, number = 1; start < file.size; start += partBytes, number += 1) {
    options.signal?.throwIfAborted();
    const end = Math.min(start + partBytes, file.size);
    const digest = await crypto.subtle.digest("SHA-256", await file.slice(start, end).arrayBuffer());
    parts.push({ number, size: end - start, checksum_sha256: base64(digest) });
    options.onHashed?.(end);
  }
  options.signal?.throwIfAborted();
  return { partBytes, parts };
}

const LOOPBACK = new Set(["localhost", "127.0.0.1", "[::1]"]);

/**
 * Accept only a PUT to HTTPS (plain HTTP on loopback only), without embedded credentials,
 * signing exactly this part's size and checksum. Returns the one header the browser sends;
 * Content-Length is set by the browser from the body, which is exactly `part.size` bytes.
 */
export function checkedPartRequest(
  signed: CloudPartUpload,
  part: CloudUploadPlanPart
): { url: string; headers: Record<string, string> } {
  const refuse = () =>
    new CloudUploadError("UNSAFE_SIGNED_REQUEST", "The storage server returned an unusable upload address.", part.number);
  let url: URL;
  try {
    url = new URL(signed.url);
  } catch {
    throw refuse();
  }
  const secure = url.protocol === "https:" || (url.protocol === "http:" && LOOPBACK.has(url.hostname));
  if (signed.method !== "PUT" || !secure || url.username || url.password || url.hash) throw refuse();
  if (!Number.isInteger(signed.expires_in_seconds) || signed.expires_in_seconds < 1 || signed.expires_in_seconds > 900) throw refuse();
  if (!signed.headers || typeof signed.headers !== "object") throw refuse();
  let checksum: string | undefined;
  let lengthConfirmed = false;
  for (const [name, value] of Object.entries(signed.headers)) {
    const key = name.toLowerCase();
    if (key === "content-length" && value === String(part.size) && !lengthConfirmed) {
      lengthConfirmed = true;
      continue;
    }
    if (key === "x-amz-checksum-sha256" && value === part.checksum_sha256 && checksum === undefined) {
      checksum = value;
      continue;
    }
    throw refuse();
  }
  if (!checksum || !lengthConfirmed) throw refuse();
  return { url: signed.url, headers: { "x-amz-checksum-sha256": checksum } };
}

export interface CloudPartUploadOptions {
  client: ApiClient;
  organizationId: string;
  projectId: string;
  uploadId: string;
  file: CloudUploadSource;
  partBytes: number;
  parts: CloudUploadPlanPart[];
  /** Parts already accepted by the provider; they are skipped. */
  confirmed: ReadonlySet<number>;
  signal: AbortSignal;
  onConfirmed: (part: CloudUploadPlanPart) => void;
  fetchImpl?: typeof fetch;
}

/**
 * Send the remaining parts one after another. Stops at the first failure without retrying;
 * calling again with the same plan resends that part with the same checksum.
 */
export async function uploadCloudParts(options: CloudPartUploadOptions): Promise<void> {
  const send = options.fetchImpl ?? globalThis.fetch.bind(globalThis);
  for (const part of options.parts) {
    if (options.confirmed.has(part.number)) continue;
    options.signal.throwIfAborted();
    const signed = await presignCloudUploadPart(
      options.client,
      options.organizationId,
      options.projectId,
      options.uploadId,
      part.number
    );
    options.signal.throwIfAborted();
    const request = checkedPartRequest(signed, part);
    const [start, end] = partRange(part, options.partBytes);
    const body = options.file.slice(start, end);
    if (start < 0 || end > options.file.size || body.size !== part.size) {
      throw new CloudUploadError("PART_FAILED", "The local part no longer matches its declared size.", part.number);
    }
    let response: Response;
    try {
      response = await send(request.url, {
        method: "PUT",
        body,
        headers: request.headers,
        credentials: "omit",
        redirect: "error",
        cache: "no-store",
        referrerPolicy: "no-referrer",
        signal: options.signal
      });
    } catch {
      options.signal.throwIfAborted();
      throw new CloudUploadError("PART_FAILED", `Part ${part.number} could not be sent.`, part.number);
    }
    // The body may echo provider details; drop it unread.
    await response.body?.cancel().catch(() => undefined);
    if (!response.ok) {
      throw new CloudUploadError(
        "PART_FAILED",
        `Part ${part.number} was refused (${response.status}).`,
        part.number,
        response.status
      );
    }
    options.onConfirmed(part);
  }
}

/** A verified product written by Flycam Studio's export (`openvietgis-cloud-receipt.json`). */
export interface CloudUploadReceiptItem {
  file: string;
  kind: string;
  bytes: number;
  sha256: string;
  partBytes: number;
  parts: CloudUploadPlanPart[];
}

export interface CloudUploadReceipt {
  runId: string;
  epsg: number;
  items: CloudUploadReceiptItem[];
}

/** Receipts list at most a run's files; each part line is short, so this bounds the read. */
export const CLOUD_RECEIPT_MAX_BYTES = 8 * MiB;
const MAX_RECEIPT_ITEMS = 64;

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value);
const isCount = (value: unknown, min = 1): value is number =>
  typeof value === "number" && Number.isSafeInteger(value) && value >= min;

/**
 * Strictly parse a receipt: every item's parts must be the exact plan this helper would
 * make for its size, so a matching file is proven part by part. Anything else is refused.
 */
export function parseCloudUploadReceipt(text: string): CloudUploadReceipt {
  const refuse = () => new CloudUploadError("INVALID_RECEIPT", "The product receipt is not valid.");
  // The UI checks File.size before reading; enforce the same budget for direct SDK callers.
  if (text.length > CLOUD_RECEIPT_MAX_BYTES || new TextEncoder().encode(text).byteLength > CLOUD_RECEIPT_MAX_BYTES) throw refuse();
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch {
    throw refuse();
  }
  if (!isRecord(value) || value.format !== "openvietgis.cloud-upload-receipt" || value.version !== 1) throw refuse();
  const { run_id: runId, epsg, items: rawItems } = value;
  if (typeof runId !== "string" || !isCount(epsg) || !Array.isArray(rawItems)) throw refuse();
  if (rawItems.length > MAX_RECEIPT_ITEMS) throw refuse();
  const files = new Set<string>();
  const items = rawItems.map((raw: unknown): CloudUploadReceiptItem => {
    if (!isRecord(raw)) throw refuse();
    const { file, kind, bytes, sha256, part_bytes: partBytes, parts: rawParts } = raw;
    if (typeof file !== "string" || !file || typeof kind !== "string" || !isCount(bytes)) throw refuse();
    if (typeof sha256 !== "string" || !/^[0-9a-f]{64}$/.test(sha256)) throw refuse();
    if (!isCount(partBytes) || !Array.isArray(rawParts) || files.has(file)) throw refuse();
    let expected: number;
    try {
      expected = cloudPartSize(bytes);
    } catch {
      throw refuse();
    }
    if (partBytes !== expected || rawParts.length !== Math.ceil(bytes / expected)) throw refuse();
    const count = rawParts.length;
    const parts = rawParts.map((part: unknown, index: number): CloudUploadPlanPart => {
      const size = index === count - 1 ? bytes - expected * index : expected;
      if (!isRecord(part) || part.number !== index + 1 || part.size !== size) throw refuse();
      const checksum = part.checksum_sha256;
      if (typeof checksum !== "string" || !/^[A-Za-z0-9+/]{43}=$/.test(checksum)) throw refuse();
      return { number: index + 1, size, checksum_sha256: checksum };
    });
    files.add(file);
    return { file, kind, bytes, sha256, partBytes: expected, parts };
  });
  return { runId, epsg, items };
}

/** True only if a freshly hashed plan is exactly the receipt's: every size and checksum. */
export function matchesReceipt(
  plan: { partBytes: number; parts: CloudUploadPlanPart[] },
  item: CloudUploadReceiptItem
): boolean {
  return (
    plan.partBytes === item.partBytes &&
    plan.parts.length === item.parts.length &&
    plan.parts.every((part, index) => {
      const expected = item.parts[index];
      return (
        expected !== undefined &&
        part.number === expected.number &&
        part.size === expected.size &&
        part.checksum_sha256 === expected.checksum_sha256
      );
    })
  );
}

/**
 * One completion request. Whatever it answers, the session is then read back: committed,
 * still completing (outcome unknown, stays reserved) or back to uploading (safe to retry).
 * `error` carries the completion failure, if any; `upload` is null only if the read failed too.
 */
export async function completeAndRecheck(
  client: ApiClient,
  organizationId: string,
  projectId: string,
  upload: CloudUpload
): Promise<{ upload: CloudUpload | null; error?: unknown }> {
  try {
    return { upload: await completeCloudUpload(client, organizationId, projectId, upload.id, upload.revision) };
  } catch (error) {
    try {
      return { upload: await getCloudUpload(client, organizationId, projectId, upload.id), error };
    } catch {
      return { upload: null, error };
    }
  }
}
