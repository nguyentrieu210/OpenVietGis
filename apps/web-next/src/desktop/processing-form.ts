import type {ProcessingCapability, ProcessingRef, ProcessingRequest, ProcessingOp} from "../../../frontend/src/platform/desktop";

const requiresRight = new Set<ProcessingOp>(["clip", "intersect", "union", "spatial_join"]);
const forbidsRight = new Set<ProcessingOp>(["buffer", "dissolve"]);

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
): ProcessingRequest {
  return {
    operation,
    left,
    right,
    distance: operation === "buffer" ? validProcessingDistance(distance) : null,
    name: name.trim(),
  };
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
  if (!request.left.length || request.left.length > 16 || request.right.length > 16) {
    return "Chọn từ 1 đến 16 đối tượng A và tối đa 16 đối tượng B.";
  }
  if (hasRepeatedFeatures(request.left) || hasRepeatedFeatures(request.right)) {
    return "Danh sách đầu vào có đối tượng bị lặp.";
  }
  if (requiresRight.has(request.operation) && !request.right.length) {
    return "Thuật toán này cần ít nhất một đối tượng B.";
  }
  if (forbidsRight.has(request.operation) && request.right.length) {
    return "Thuật toán này không nhận đối tượng B.";
  }
  if (request.operation === "buffer" && (request.distance === null ||
      !Number.isFinite(request.distance) || request.distance <= 0 || request.distance > 100000)) {
    return "Khoảng đệm phải lớn hơn 0 và không quá 100.000 đơn vị EPSG:3857.";
  }
  if (request.operation !== "buffer" && request.distance !== null) {
    return "Thuật toán này không nhận khoảng đệm.";
  }
  return null;
}

export function processingSignature(handle: string, revision: string, request: ProcessingRequest): string {
  return JSON.stringify([handle, revision, request]);
}
