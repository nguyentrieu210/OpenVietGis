# OpenVietGIS Licensing & Open Core Model

*(Tiếng Việt ở phần dưới / English below)*

---

## English

OpenVietGIS follows an **Open Core & Dual-Licensing** model:

### 1. OpenVietGIS Core — `AGPL-3.0-or-later`

Everything in this public repository (`apps/`, `crates/`, `packages/`, public SDKs, contracts, tools, and included reference modules) is licensed under the **GNU Affero General Public License v3.0 or later** ([LICENSE](LICENSE)), unless a specific third-party asset or subcomponent states otherwise.

Under AGPL-3.0-or-later:
- You are free to study, use, modify, and self-host OpenVietGIS Core without per-seat license fees.
- If you distribute a modified version or **operate a modified version over a computer network** (such as a hosted WebGIS/SaaS platform), you must make the Complete Corresponding Source Code available to users under AGPL-3.0-or-later.

### 2. Commercial License for Core (Dual-Licensing)

Organizations that want to deploy, white-label, embed, or integrate OpenVietGIS Core into proprietary products or hosted commercial services **without AGPL-3.0-or-later copyleft/source-disclosure obligations** may obtain a **Commercial License** directly from the OpenVietGIS copyright holder (project maintainer).

### 3. Enterprise & Vertical Modules (Open Core)

Proprietary Enterprise extensions and vertical business modules — such as specialized industry workflows, government/cadastral compliance packs, proprietary external connectors, managed enterprise operations, and commercial SLA packages — are developed and distributed **outside this public repository** in separate private/commercial repositories.

- Enterprise modules extend OpenVietGIS Core strictly through public contracts and extension interfaces (`packages/plugin-sdk/`, `crates/ovg-module-sdk/`, `modules/`).
- OpenVietGIS Core remains fully functional without any proprietary Enterprise module.
- Third-party independent plugins built against the public Plugin SDK may use their own licenses when distributed separately from Core.

### 4. Core Contributions & CLA

Because OpenVietGIS Core is offered under both `AGPL-3.0-or-later` and Commercial Licenses, external contributions to this repository are accepted under the [Contributor License Agreement (CLA)](CLA.md). External plugins developed outside this repository are not covered by the CLA.

### 5. Third-Party Components, Basemaps & Data

Third-party libraries, native binaries, map tiles/basemaps, and user/cadastral data are governed by their own respective licenses and terms. Always review `LICENSE`, `deny.toml`, and dependency notices before redistribution.

> *Note: This file summarizes the project's licensing policy. Any commercial license, Enterprise distribution, or custom SLA is governed by its executed written agreement.*

---

## Tiếng Việt

OpenVietGIS áp dụng mô hình **Open Core & Giấy phép kép (Dual-Licensing)**:

### 1. OpenVietGIS Core — `AGPL-3.0-or-later`

Toàn bộ mã nguồn trong kho công khai này (`apps/`, `crates/`, `packages/`, SDK, contracts, tools và các module tham chiếu đi kèm) được phát hành theo giấy phép **GNU Affero General Public License v3.0 trở lên** ([LICENSE](LICENSE)), trừ khi thành phần bên thứ ba có ghi chú giấy phép riêng.

Theo AGPL-3.0-or-later:
- Bạn được tự do sử dụng, nghiên cứu, sửa đổi và tự triển khai (self-host) OpenVietGIS Core miễn phí.
- Nếu bạn phân phối bản sửa đổi hoặc **vận hành bản sửa đổi qua mạng** (dịch vụ WebGIS/SaaS), bạn bắt buộc phải công khai toàn bộ mã nguồn tương ứng theo đúng AGPL-3.0-or-later.

### 2. Giấy phép Thương mại cho Core (Dual-Licensing)

Tổ chức/doanh nghiệp có nhu cầu gắn thương hiệu riêng (**white-label**), tích hợp kín vào phần mềm nội bộ hoặc cung cấp dịch vụ thương mại trên nền OpenVietGIS Core **mà không bị ràng buộc nghĩa vụ công khai mã nguồn của AGPL-3.0** có thể mua **Commercial License** trực tiếp từ chủ sở hữu bản quyền OpenVietGIS.

### 3. Các Module Enterprise & Nghiệp vụ dọc (Open Core)

Các module Enterprise độc quyền và gói giải pháp ngành dọc (quy trình nghiệp vụ chuyên sâu, bộ biểu mẫu/quy chuẩn địa chính chuyên ngành, connector thương mại, vận hành Enterprise và gói hỗ trợ SLA) được phát triển và phân phối **trong các kho mã riêng tư/thương mại tách khỏi repo công khai này**.

- Module Enterprise chỉ giao tiếp với Core qua các hợp đồng công khai (`packages/plugin-sdk/`, `crates/ovg-module-sdk/`, `modules/`).
- OpenVietGIS Core luôn chạy độc lập, đầy đủ chức năng nền tảng mà không phụ thuộc vào module đóng.
- Plugin độc lập của bên thứ ba viết qua Plugin SDK có quyền giữ giấy phép riêng của tác giả khi phân phối tách rời.

### 4. Đóng góp vào Core & Thỏa thuận CLA

Để Core duy trì được quyền cấp song song `AGPL-3.0-or-later` và Commercial License, mọi đóng góp (Pull Request/patch) gửi vào kho mã công khai này tuân theo [Thỏa thuận Đóng góp (CLA.md)](CLA.md). Plugin phát triển ngoài repo này không chịu sự điều chỉnh của CLA.

### 5. Thành phần bên thứ ba & Dữ liệu

Thư viện phụ thuộc, binary bên ngoài, bản đồ nền và dữ liệu địa lý vẫn tuân theo giấy phép riêng của từng nhà cung cấp.

> *Lưu ý: Tài liệu này mô tả định hướng giấy phép của dự án; mọi hợp đồng thương mại hoặc Enterprise sẽ căn cứ theo văn bản thỏa thuận chính thức được ký kết.*
