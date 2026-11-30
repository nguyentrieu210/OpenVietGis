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
      if (payload.code === "APPROVED_NUMBER_REQUIRED") return "Công trình cần có số nhà đã duyệt và quy tắc cấp số. Bạn có thể tạo phiếu kiểm tra trước.";
      if (payload.code === "IMPORT_CRS_UNKNOWN") return "Không tìm thấy mã EPSG trong danh mục. Kiểm tra hệ tọa độ của tệp nguồn.";
      if (payload.code === "IMPORT_GEOJSON") return "Kiểm tra cấu trúc GeoJSON. Tệp cần chứa một FeatureCollection với các đối tượng và bảng thuộc tính hợp lệ.";
      if (payload.code === "IMPORT_ENCODING") return "Kiểm tra bảng mã của tệp. Với Shapefile, tệp CPG phải khai báo đúng bảng mã của DBF. Có thể xuất lại bằng UTF-8.";
      if (payload.code === "IMPORT_ARCHIVE") return "Kiểm tra gói ZIP rồi đóng gói lại. Loại mục trùng tên, liên kết và tệp mã hóa. Nếu gói quá lớn, hãy chia nhỏ dữ liệu.";
      if (payload.code === "IMPORT_DXF") return "Không đọc được bản vẽ DXF. Kiểm tra tệp DXF dạng văn bản và các đối tượng TEXT, MTEXT hoặc INSERT trong không gian mô hình.";
      if (payload.code === "IMPORT_SHP") return "Kiểm tra gói ZIP. Gói cần một lớp có tệp SHP và DBF cùng tên, cùng số đối tượng. Nếu có SHX, chỉ mục phải khớp với SHP.";
      if (payload.code === "IMPORT_CSV") return "Kiểm tra dấu ngoặc kép và độ dài của ô CSV. Mỗi ô chứa tối đa 131.072 ký tự.";
      if (payload.code === "IMPORT_XLSX") return "Không đọc được bảng tính. Hãy mở tệp trong Excel hoặc LibreOffice, lưu lại dưới dạng XLSX rồi thử lại.";
      if (payload.code === "IMPORT_HEADER") return "Kiểm tra dòng tiêu đề. Các cột cần nhập phải có tên và phân biệt được với nhau.";
      if (payload.code === "IMPORT_ROW_LIMIT") return "Mỗi lần nhập hỗ trợ tối đa 50.000 bản ghi. Hãy chia dữ liệu thành các tệp nhỏ hơn.";
      if (payload.code === "EXPORT_CRS") return "Để xuất Shapefile, các điểm phải có cùng hệ tọa độ đã xác định. Kiểm tra hệ tọa độ của lớp nguồn.";
      if (payload.code === "EXPORT_DBF_FIELDS") return "Hãy chọn các trường có tên phân biệt được trong 10 byte đầu, hoặc xuất CSV để giữ tên trường.";
      return payload.message ?? payload.detail ?? payload.code ?? `HTTP ${error.status}`;
    } catch {
      return `HTTP ${error.status}`;
    }
  }
  return error instanceof Error ? error.message : "Thao tác không thành công.";
}
