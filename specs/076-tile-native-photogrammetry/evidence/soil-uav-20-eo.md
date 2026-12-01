# Đối chiếu tâm camera trên dải 20 ảnh UAV

Ngày 01/12/2026, đối chiếu mô hình thưa từ [lần dựng CPU trên Windows](soil-uav-windows-cpu-smoke.txt) với vị trí camera GNSS/IMU đi kèm chuyến bay. Bốn ảnh giữ lại cho phép kiểm có RMSE mặt bằng **3,332 m**, RMSE cao độ **2,017 m** và độ lệch 3D lớn nhất **6,803 m**.

| Đầu vào | Nguồn |
|---|---|
| 20 ảnh gốc | `04_A_DSC00128.JPG` đến `04_A_DSC00147.JPG` của Zhang, He, Cui và Pang, CC BY 4.0. [Soil UAV Photogrammetry Dataset, v1](https://doi.org/10.17632/n8xzhmn635.1) |
| Tâm camera tái dựng | COLMAP 4.2.1 CPU. Tệp `sparse/0/images.bin` có SHA-256 `871f9049a2cb6ff63083d521c39759a35a02dd9320a9587ee716c7d513128c5d`. |
| Số liệu tham chiếu | `image_pos.txt` có SHA-256 `e4c20293a6e354295653929955bb6245b1d7b864268156421c768ba42acb83c8`. Bộ dữ liệu khai báo hệ cục bộ theo mét. Tác giả ghi EO thu từ GNSS/IMU trên máy bay và chuyến bay không dùng RTK/PPK. |

## Tái lập phép đo

1. Dùng `colmap model_converter --input_path <sparse/0> --output_path <thư-mục-trống> --output_type TXT`. Với từng dòng pose trong `images.txt`, tính tâm camera bằng `-Rᵀt`, với `R` lấy từ quaternion COLMAP theo thứ tự w, x, y, z.
2. Tra tên ảnh gốc theo SHA-256 của từng ảnh trong `input-manifest.json` và [bảng kiểm nguồn](soil-uav-320-manifest-check.csv). Đã băm lại cả 20 tệp đã nhập lẫn 20 ảnh gốc. Ghép từng tâm với XYZ theo tên ảnh trong bảng EO. [Bảng tọa độ và vai trò](soil-uav-20-camera-centres.csv)
3. Theo thứ tự tên ảnh, giữ riêng mỗi ảnh thứ năm (đuôi 132, 137, 142 và 147). Khớp phép đồng dạng 3D có quay, tịnh tiến và tỷ lệ chung trên 16 ảnh còn lại, trọng số bằng nhau. Từ kết quả đó tính độ lệch của bốn ảnh đã giữ lại so với EO. Cả 20 ảnh đều tham gia dựng mô hình thưa từ trước.
4. Chạy `cargo test --locked -p ovg-processing --test soil_uav_camera_alignment` để tính lại bằng hàm Horn của Rust. Phép đối chứng dùng NumPy 2.5.5, trừ trọng tâm hai tập khớp và phân rã SVD của `XᵀY` với ràng buộc phép quay có định thức +1. Tỷ lệ đối chứng là 82,939234 mét trên một đơn vị mô hình. Hai cách tính cho cùng ba chỉ số trong phạm vi sai khác 0,0000001 m.

Phép thử mô tả một dải bay và một nguồn GNSS/IMU. Sai số mặt đất, bình đồ ảnh và DSM cần bộ điểm khảo sát độc lập trên mặt đất, phân bố trong vùng đo. Nguồn này công bố bốn mốc, còn hồ sơ nghiệm thu tham chiếu đề xuất ít nhất mười checkpoint khảo sát độc lập. Chuyển tọa độ cục bộ sang UTM cần thêm tham số liên hệ hệ tọa độ và mốc cao độ. [Hợp đồng nghiệm thu](../contracts/quality-performance.md)
