import type {ProcessingCapability, ProcessingRef, ProcessingRequest, ProcessingOp} from "../platform/desktop";
import {analysisParameters, analysisTool, paramHint, type AnalysisAlgorithm} from "../workbenches/features/platform/processing-request";
import {EXCHANGE_CRS} from "../crs-display";

const requiresRight = new Set<ProcessingOp>(["clip", "intersect", "intersection", "difference", "union", "spatial_join"]);
const forbidsRight = new Set<ProcessingOp>(["buffer", "dissolve", "reproject"]);
/** Per-side bound when the host does not advertise one (advanced store profile). */
export const DEFAULT_MAX_FEATURES = 16;

/** SPEC 101: `<source> (EPSG:<code>)`, the NFC source cut at a code point so the name fits 256 UTF-8 bytes. */
export function reprojectLayerName(source: string, target: number): string {
  const suffix = ` (EPSG:${target})`, encoder = new TextEncoder();
  let head = "";
  for (const ch of source.normalize("NFC")) {
    if (encoder.encode(head + ch + suffix).byteLength > 256) break;
    head += ch;
  }
  return head + suffix;
}

export function validProcessingDistance(value: string): number | null {
  if (!value.trim()) return null;
  const parsed = Number(value);
  return Number.isFinite(parsed) && parsed > 0 && parsed <= 100000 ? parsed : null;
}

export function processingRequest(
  operation: ProcessingOp,
  left: ProcessingRef[],
  right: ProcessingRef[],
  name: string,
  distance: string,
  field = "",
  values: Record<string, string> = {},
  wholeLayer?: string,
): ProcessingRequest {
  if (operation === "reproject") {
    // SPEC 101: target_srid only; a whole layer replaces set A.
    const target = values.target_srid?.trim();
    return {operation, left: wholeLayer ? [] : left, right, distance: null, name: name.trim(),
      ...(target ? {parameters: {target_srid: Number(target)}} : {}), ...(wholeLayer ? {layer: wholeLayer} : {})};
  }
  const tool = analysisTool(operation);
  // Same conversion as the Web workbench: text values are exact, numbers and field ids trimmed.
  const parameters = tool && Object.fromEntries(tool.params.flatMap(p => {
    const raw = values[p.key] ?? "", v = p.kind === "text" ? raw : raw.trim();
    return v ? [[p.key, p.kind === undefined ? Number(v) : v] as const] : [];
  }));
  return {
    operation,
    left,
    right,
    distance: operation === "buffer" ? validProcessingDistance(distance) : null,
    name: name.trim(),
    ...(operation === "dissolve" && field.trim() ? {field: field.trim()} : {}),
    ...(parameters ? {parameters} : {}),
  };
}

export function maxProcessingFeatures(capability?: ProcessingCapability): number {
  const n = capability?.max_features;
  return typeof n === "number" && Number.isSafeInteger(n) && n > 0 ? n : DEFAULT_MAX_FEATURES;
}

/** Only hosts that advertise the registry `group_by_field` parameter accept a dissolve field. */
export function supportsGroupField(capability?: ProcessingCapability): boolean {
  return capability?.id === "dissolve" && !!capability.parameters_schema && "group_by_field" in capability.parameters_schema;
}

function hasRepeatedFeatures(rows: ProcessingRef[]): boolean {
  return new Set(rows.map(row => JSON.stringify([row.layer, row.feature]))).size !== rows.length;
}

export function validateProcessingRequest(request: ProcessingRequest, capability?: ProcessingCapability): string | null {
  if (!capability?.enabled || capability.id !== request.operation) {
    return "Thuật toán chưa khả dụng trên Native Host.";
  }
  if (!request.name || new TextEncoder().encode(request.name).byteLength > 256) {
    return "Tên lớp kết quả phải có từ 1 đến 256 ký tự.";
  }
  const max = maxProcessingFeatures(capability);
  if (request.layer !== undefined && (request.operation !== "reproject" || request.left.length || !request.layer)) {
    return "Chỉ Reproject nhận cả lớp làm tập A.";
  }
  if ((!request.left.length && !request.layer) || request.left.length > max || request.right.length > max) {
    return `Chọn từ 1 đến ${max} đối tượng A và tối đa ${max} đối tượng B.`;
  }
  if (hasRepeatedFeatures(request.left) || hasRepeatedFeatures(request.right)) {
    return "Danh sách đầu vào có đối tượng bị lặp.";
  }
  const tool = analysisTool(request.operation);
  if ((requiresRight.has(request.operation) || !!tool?.overlay) && !request.right.length) {
    return "Thuật toán này cần ít nhất một đối tượng B.";
  }
  if ((forbidsRight.has(request.operation) || !!tool && !tool.overlay) && request.right.length) {
    return "Thuật toán này không nhận đối tượng B.";
  }
  if (request.operation === "buffer" && (request.distance === null ||
      !Number.isFinite(request.distance) || request.distance <= 0 || request.distance > 100000)) {
    return "Khoảng đệm phải lớn hơn 0 và không quá 100.000 đơn vị EPSG:3857.";
  }
  if (request.operation !== "buffer" && request.distance !== null) {
    return "Thuật toán này không nhận khoảng đệm.";
  }
  if (request.field !== undefined && !supportsGroupField(capability)) {
    return "Thuật toán này không nhận trường nhóm.";
  }
  if (request.operation === "reproject") {
    if (new Set(request.left.map(row => row.layer)).size > 1) return "Reproject nhận đối tượng của một lớp.";
    const target = request.parameters?.target_srid;
    return Object.keys(request.parameters ?? {}).length === 1 && EXCHANGE_CRS.some(c => c.code === target) ? null : "Chọn CRS đích.";
  }
  if (!tool) {
    return request.parameters === undefined ? null : "Thuật toán này không nhận tham số phân tích.";
  }
  return analysisParameters(request.operation as AnalysisAlgorithm, request.parameters ?? {}) ? null : tool.params.map(paramHint).join("; ") + ".";
}

/** Adds rows to a processing set without duplicates and within the host bound. */
export function addProcessingRefs(current: ProcessingRef[], rows: ProcessingRef[], max: number): ProcessingRef[] {
  const out = [...current];
  for (const row of rows) {
    if (out.length >= max) break;
    if (!out.some(item => item.layer === row.layer && item.feature === row.feature)) out.push(row);
  }
  return out;
}

export function processingSignature(handle: string, revision: string, request: ProcessingRequest): string {
  return JSON.stringify([handle, revision, request]);
}
