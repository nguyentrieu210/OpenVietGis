import { ApiClient, ApiError, loadCsrfToken } from "@openvietgis/client-sdk";

export const hnClient = new ApiClient({ baseUrl: "/api/v1" });

export async function withCsrf<T>(action: () => Promise<T>): Promise<T> {
  await loadCsrfToken(hnClient);
  return action();
}

export async function uiError(error: unknown): Promise<string> {
  if (error instanceof ApiError) {
    try {
      const payload = (await error.response.json()) as { message?: string; detail?: string; code?: string };
      if (payload.code === "EXPORT_CRS") return "Để xuất Shapefile, các điểm phải có cùng hệ tọa độ đã xác định. Kiểm tra hệ tọa độ của lớp nguồn.";
      if (payload.code === "EXPORT_DBF_FIELDS") return "Hãy chọn các trường có tên phân biệt được trong 10 byte đầu, hoặc xuất CSV để giữ tên trường.";
      return payload.message ?? payload.detail ?? payload.code ?? `HTTP ${error.status}`;
    } catch {
      return `HTTP ${error.status}`;
    }
  }
  return error instanceof Error ? error.message : "Thao tác không thành công.";
}
