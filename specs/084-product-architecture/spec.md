# SPEC 084 — OpenVietGIS Unified Frontend: One Product, Two Hosts

**Trạng thái:** Đã thay thế. PR #248 (gộp 12/12/2026, 19284f15) gỡ khỏi OpenVietGis `apps/frontend`, `apps/desktop`, `apps/mobile-flutter`, `packages/ui-react`, `packages/design-tokens` và `packages/spatial-workspace`. Giao diện GIS nay nằm ở OpenViet-Framework `packages/workbench/src/gis`, theo SPEC 006 (Universal workbench), 028 (GIS workbench) và 029 (Desktop GIS và QGIS parity) của Framework; khi khác nhau thì theo Framework. Phần 09 (data plane) theo SPEC 085 Part C. Không lập task theo spec này.

Ngày chốt yêu cầu: 01/12/2026. Nhánh thử nghiệm: experiment/084-product-architecture. Baseline: e58dc615 (bao gồm SPEC 083, PR 153/155/156/158).
Parent roadmap: R004, R006, R008–R015, mục tiêu v1.0 thống nhất. Kế thừa SPEC 072–077, 080–083, Constitution, ADR-003 và ADR-008; không hạ thấp yêu cầu bảo mật, dữ liệu, engine hay nghiệm thu đã có. Đây là đặc tả yêu cầu, không phải tuyên bố đã triển khai hoặc nghiệm thu.

## 01 — Product Architecture

**ONE PRODUCT — ONE REACT FRONTEND — ONE CORE — TWO HOSTS.**

Web và Desktop Studio là hai cách chạy cùng một sản phẩm. Một bản React/TypeScript dùng chung toàn bộ giao diện của các chức năng tương đương: App Shell, routing, theme, menu, Ribbon, Docking, bản đồ, Layer Tree, bảng thuộc tính, CAD, 3D, biểu mẫu, xử lý và plugin. Cùng dự án, quyền, chế độ, tùy chọn và kích thước cửa sổ phải hiển thị cùng giao diện, cùng hành vi và thứ tự công cụ. Chỉ khác khả năng thực hiện được báo bởi host adapter. Desktop đóng gói chính bundle React, không chỉ bọc URL website và không có bộ React UI riêng.

Mobile vẫn là host Flutter native cho thao tác hiện trường; dùng chung Rust Core, data/command/capability contracts, token ngữ nghĩa và quy tắc nghiệp vụ, không ép React chạy trong Flutter. Các module GIS dùng Rust Core hiện có, không viết lại thuật toán trong frontend.

Môi trường phát triển mới: apps/frontend-lab, localhost:8080 (loopback, strict port). Giao diện cũ apps/web-next giữ tương thích cho đến khi frontend mới đạt parity và được phê duyệt thay thế. Không phát triển hai Workbench chính thức song song dài hạn; frontend-lab là ứng viên thay thế, không phải sản phẩm thứ hai. Rust backend, PostGIS, SQLite/SQLCipher, API/IPC/FFI và dữ liệu cũ giữ nguyên hợp đồng; mọi thay đổi contract cần đối chiếu spec có liên quan.

Phân hệ sản phẩm: Home/Projects, GIS, CAD, 3D, Photogrammetry, Survey, Processing, Layout/Cartography, Collaboration, AI Copilot, Marketplace/Plugins, Settings/Admin. Các phân hệ đóng góp vào cùng Workbench và command catalog. Trang marketing/công khai và luồng xác thực dùng cùng hệ thống thiết kế nhưng không nhồi vào vùng làm việc chuyên môn.

Cấu trúc logic của frontend mới: app (shell/router/providers), workbench (ribbon/dock/panels/command bindings), features (projects/gis/cad/scene3d/photogrammetry/survey/processing/cartography/collaboration/ai/plugins/settings), platform (contracts/web/desktop), state (client/workspace state), services (typed clients). Không tạo bản sao package đang có: packages/ui-react sở hữu component; packages/design-tokens sở hữu token; packages/spatial-workspace sở hữu hợp đồng không gian và command catalog; packages/client-sdk/plugin-sdk sở hữu giao tiếp. Chỉ tách thư mục khi có ranh giới trách nhiệm thực tế.

## 02 — Design Foundations: Arco Design chính thức

Sử dụng nguyên component, stylesheet và bộ icon mặc định Arco Design React, package @arco-design/web-react phiên bản 2.66.18 (MIT, khóa trong pnpm-lock.yaml). Nguồn tham chiếu https://arco.design/ và https://github.com/arco-design/arco-design. Giá trị dưới đây lấy từ package đã cài, es/style/theme/default.less, global.less, dist/css/arco.css; không suy đoán từ ảnh website. Không sao chép thương hiệu/logo Arco, không fork lại toàn bộ thư viện; dùng dependency chính thức.

### Màu sắc

Light Primary (Arco Blue 1–10): #E8F3FF, #BEDAFF, #94BFFF, #6AA1FF, #4080FF, #165DFF, #0E42D2, #072CA6, #031A79, #000D4D.
Light Gray 1–10: #F7F8FA, #F2F3F5, #E5E6EB, #C9CDD4, #A9AEB8, #86909C, #6B7785, #4E5969, #272E3B, #1D2129.
Dark Arco Blue 1–10: #000D4D, #041B79, #0E32A6, #1D4DD2, #306FFF, #3C7EFF, #689FFF, #93BEFF, #BEDAFF, #EAF4FF.
Dark Gray 1–10: #17171A, #2E2E30, #484849, #5F5F60, #78787A, #929293, #ABABAC, #C5C5C5, #DFDFDF, #F6F6F6.

| Semantic | Light mặc định | Dark mặc định |
|---|---|---|
| Primary | #165DFF | #3C7EFF |
| Success base | #00B42A | #27C346 |
| Warning base | #FF7D00 | #FF9626 |
| Danger base | #F53F3F | #F76965 |
| Text chính | #1D2129 | rgba(255,255,255,0.90) |
| Text phụ | #4E5969 | rgba(255,255,255,0.70) |
| Text cấp 3 | #86909C | rgba(255,255,255,0.50) |
| Disabled text | #C9CDD4 | rgba(255,255,255,0.30) |
| Border | #E5E6EB | #333335 |
| Background 1–5 | #FFFFFF | #17171A, #232324, #2A2A2B, #313132, #373739 |
| Fill 1–4 | #F7F8FA, #F2F3F5, #E5E6EB, #C9CDD4 | white alpha 4%, 8%, 12%, 16% |

Hover/active/disabled, popup, validation, loading và selection dùng semantic CSS variables mặc định từ Arco; không hardcode một màu cho tất cả trạng thái. Primary light hover #4080FF, active #0E42D2. Dark sử dụng đúng ramp và opacity của upstream. Với nội dung quan trọng, duy trì contrast 4.5:1 cho chữ thường, 3:1 cho chữ lớn/đường biên tương tác và focus; không dùng base success/warning/danger nhạt làm text nhỏ nếu chưa đạt contrast. Có thể dùng shade đậm hơn hoặc foreground ngữ nghĩa phù hợp, kèm icon/nhãn. Không dùng màu để phân biệt trạng thái duy nhất. Giữ màu bản đồ, ký hiệu dữ liệu, CAD và in ấn tách khỏi theme chrome. Hỗ trợ light/dark/system; mặc định light. Không gradient tùy ý cho công cụ.

### Typography, kích thước, spacing, icon

| Token | Giá trị upstream |
|---|---|
| Font family | Inter,-apple-system,BlinkMacSystemFont,PingFang SC,Hiragino Sans GB,noto sans,Microsoft YaHei,Helvetica Neue,Helvetica,Arial,sans-serif |
| Code | Consolas, Menlo; bổ sung monospace fallback khi ánh xạ |
| Body | 14px, line-height 1.5715 |
| Caption / Body 1 / Body 2 / Body 3 | 12 / 12 / 13 / 14px |
| Title 1–3 | 16 / 20 / 24px |
| Display 1–3 | 36 / 48 / 56px |
| Font weights | 100–900 theo bước 100; normal 400, medium 500, semibold 600 cho phân cấp |
| Spacing 0–22 | 0, 2, 4, 6, 8, 10, 12, 16, 20, 24, 32, 36, 40, 48, 56, 60, 64, 72, 80, 84, 96, 100, 120px |
| Size 1–50 | 4px × n; size-none = 0 |
| Control mini / small / default / large | 24 / 28 / 32 / 36px |
| Radius | 0 / 2 / 4 / 8px / 50% |
| Border width | 0 / 1 / 2 / 3 / 4 / 5px |
| Motion | 100 / 200 / 300 / 400 / 500ms; loading 1000ms |
| Shadow down 1 / 2 / 3 | 0 2px 5px / 0 4px 10px / 0 8px 20px, rgba(0,0,0,0.1) |
| Icon | Arco SVG gốc, width/height 1em, currentColor, vertical-align -2px |

Quy tắc áp dụng OVG: compact 32px là mặc định cho toolbar Desktop/Web; thông tin đặc biệt dày có thể dùng small 28px. Comfortable/touch duy trì vùng tương tác 40/48 logical px theo SPEC 077/083; Mobile ít nhất 48 logical px cho thao tác chính, không thu nhỏ theo Desktop. Icon thường 16px, công cụ nhỏ 14px, Ribbon 20–24px, icon đứng riêng phải có accessible name và tooltip. Dùng icon upstream nguyên hình dạng; chỉ bổ sung SVG nghiệp vụ GIS/CAD thiếu trong Arco vào registry chung. Không tạo bộ icon phổ thông thứ hai. Bảo đảm Unicode tiếng Việt; Inter chỉ được coi là font thực tế khi được cung cấp hợp lệ, không tải phụ thuộc font mạng cho Desktop offline.

## 03 — Design Tokens

Nguồn quản lý duy nhất là packages/design-tokens. Giá trị Arco được dẫn xuất từ package đã khóa qua arco-foundations.mjs, xuất generated/arco-foundations.json (palette đầy đủ light/dark, numeric foundations, semantic variables) và arco-foundations.css (ánh xạ semantic OVG từ upstream); không sửa tay file generated. Không sao chép bảng màu rời vào các feature. Tách primitive values, semantic aliases, component tokens và density/accessibility overrides; dùng biến CSS của Arco cho component và alias --ovg-ui-* cho các component nghiệp vụ/Dockview. Arco theme được nạp một lần ở application entry; không áp CSS reset toàn cục của nhiều thư viện.

Trong thời gian chuyển đổi, tokens.json và generated legacy v1 vẫn phục vụ frontend cũ/Flutter. Arco profile chỉ kích hoạt trong frontend mới; không cho hai nguồn cùng ghi đè một semantic token trong cùng application scope. Sau khi kiểm chứng parity, hợp nhất profile/token migration vào nguồn chuẩn và xuất CSS/Tailwind/Dart từ cùng dữ liệu ngữ nghĩa đã chấp thuận. Không tự thay theme Mobile hoặc lưu đè preferences cũ. Không đổi màu đối tượng bản đồ.

Upstream update có version/integrity, generator check, đối chiếu thay đổi token và component, license notices và visual/accessibility regression. Tôn trọng chuẩn WCAG và reduced motion. Chỉ claim màu/typography đã nghiệm thu khi kiểm tra computed style thực tế ở cả hai host.

## 04 — Component Library

packages/ui-react là package duy nhất sở hữu React UI. SPEC 084 sử dụng official Arco React thông qua @openvietgis/ui-react/arco, /arco-icons và /arco-theme (React 19 adapter + stylesheet gốc, locale vi-VN). Ưu tiên dùng component Arco trực tiếp; wrapper chỉ để ổn định contract, accessibility hoặc nối nghiệp vụ. Không tự viết lại Button/Input/Tree/Table/Menu/Dialog nếu Arco đã có; không thêm Ant Design, MUI hay component library tương đương. Base UI/legacy primitives giữ để không làm hỏng frontend cũ, chỉ chuyển đổi sau khi hành vi tương đương.

Phạm vi component:
- Button (bao gồm Button với icon và accessible name), Input, Input.TextArea, InputNumber, Select, AutoComplete, Checkbox, Radio, Switch, Slider, DatePicker, TimePicker, Cascader, TreeSelect, Form, ColorPicker và validation.
- Menu, Dropdown, Breadcrumb, Tabs, Steps, Space, Grid, Layout, Divider, Typography, Card, Collapse, Avatar, Tag, Badge.
- Tree, Table, Pagination, List, Descriptions, Transfer, Upload, Progress, Spin, Skeleton, Empty, Result.
- Modal, Drawer, Popover, Tooltip, Popconfirm, Message, Notification, Alert; component hỗ trợ keyboard/focus, ESC, disabled/error/loading, async cancellation, locale, portal/z-index.
- Bảng lớn và tree lớn dùng virtualization/pagination phù hợp; nếu cần TanStack Table/Virtual hiện có thì giữ data/model/virtualization, dùng Arco presentation thay vì duy trì bảng nghiệp vụ thứ hai. Không render hàng triệu dòng vào DOM.

Component catalog cho phép xem trạng thái, kích thước, theme, keyboard, responsive; code sử dụng cùng package trong ứng dụng chứ không tạo demo component giả. Không mặc định coi một component có sẵn là đã tích hợp nghiệp vụ. Giấy phép MIT và notices của mọi dependency được giữ.

## 05 — Application Workbench

Một Application Shell và Workbench cho Web/Desktop, dựa trên Arco Layout/Menu/Tabs/Button/Input/Modal/Tree/Table và Workbench Dockview hiện có ở packages/ui-react/src/workbench.tsx (Dockview 8.10.0). Arco không cung cấp docking GIS chuyên nghiệp, Ribbon GIS/CAD hay toàn bộ Command Palette; ghép với implementation và registry hiện có, không tạo docking engine khác.

- Shell: project/home, menu ứng dụng, Ribbon ngữ cảnh, vùng tài liệu trung tâm, panel dock trái/phải/dưới, command bar/palette, status bar. Trang làm việc ưu tiên không gian bản đồ. Ribbon groups Project, View, GIS/Edit, Analysis, CAD, 3D, Survey, Flycam, Layout, Plugins; chỉ hiện nhóm theo context nhưng giữ discoverability và shortcut. Không khóa cấu trúc menu chuyên ngành khi chưa đối chiếu catalog thực tế.
- Docking: kéo thả, resize, tab groups, left/right/bottom dock, floating, auto-hide/pin, maximize/restore, layout lock, reset và lưu/khôi phục. Dùng đúng engine/layout persistence của Workbench hiện tại; popout OS/browsers phụ thuộc capability. Không dùng absolute positioning riêng cho từng panel để giả docking. Map renderer và editor không bị remount khi resize hoặc đổi panel; giữ camera, selection và draft.
- Workspace: nhiều tài liệu/dự án theo quyền và tài nguyên host; tạo, mở, lưu, lưu bản sao, đóng, khôi phục; scope layout theo account/organization/project/workspace/device; cảnh báo và xử lý draft chưa lưu; tách project storage (local/cloud) khỏi trạng thái kết nối (online/offline). Không ghi đè layout người khác hoặc chuyển dữ liệu trái quyền.
- Command Palette: một catalog ID từ packages/spatial-workspace/commands.json, một CommandRegistry ở packages/ui-react/src/commands; tìm tên, alias, mô tả, nhóm, phím tắt, khả năng và quyền. Ctrl/Cmd+K mở palette, Escape đóng/hoàn tác thao tác theo context. Menu/Ribbon/palette/phím tắt gọi cùng command; không chạy lệnh khi input đang nhập hoặc context đã thay đổi. Arco Modal/Input/List dùng để hiển thị palette chuẩn, không tạo thêm registry.

Workbench shell hoạt động với mọi module. Lỗi trong một panel không làm hỏng toàn bộ bản đồ hoặc mất chỉnh sửa. Resize nhiều màn hình/DPI, keyboard/focus, dock layout, theme và trạng thái lưu phải có cùng hành vi trên Web/Desktop.

## 06 — GIS / CAD Components

Các component nghiệp vụ dùng chung Web/Desktop, nằm trong packages/ui-react/gis và các feature/module dùng chung; giữ domain logic trong Rust Core và shared spatial-workspace/SDK. MapLibre 2D, Cesium 3D, CAD renderer và engine hiện tại không bị viết lại chỉ để đổi theme.

| Component | Hành vi bắt buộc |
|---|---|
| Layer Tree | Arco Tree/controls, phân nhóm, drag/reorder, visibility, lock, active layer, search/filter, context menu, legend/symbol preview, trạng thái quyền/nguồn dữ liệu, virtualized với cây lớn. Một layer identity và selection state; không nhân bản danh sách giữa module. |
| Map Canvas | MapLibre/Cesium theo capability và mode; giữ map instance, camera/extent/CRS, zoom/pan, selection/identify, snapping, drawing/vertex handles, overlay/label rendering, resize ổn định, 2D/3D; không thay đổi renderer bằng DOM giả. |
| Attribute Table | Bảng Arco hoặc presentation Arco kết hợp data/virtualization engine đã có; filter/sort/query, freeze/resize cột, selection đồng bộ bản đồ hai chiều, edit validation, undo/redo, null/type, pagination/export có quyền, trạng thái loading/empty/error. Không fetch tất cả record khi dữ liệu lớn. |
| Symbol Editor | Một model ký hiệu và preview cho point/line/polygon/raster/labels; màu, opacity, stroke, dash, marker, category/graduated/rule/data-defined theo capability; preview/apply/cancel, lưu style portable, không mất symbol/CRS khi đổi host. |
| CAD Components | Drawing canvas, entity tree, command input, properties, layers, blocks, snap, coordinates, units/CRS, DXF/DWG import/export, selection/edit/undo/redo qua native/server engine có sẵn; phân biệt hỗ trợ đọc, sửa, lưu và chưa hỗ trợ. |
| GIS common tools | CRS selector, geometry editor, measurement, snapping settings, basemap, legend, georeference, import/export, progress/cancellation, job/receipt, error/recovery. Một typed contract và một UI cho cùng công cụ. |

Không giả lập dữ liệu production hoặc báo hoàn thành khi chỉ có mock. Đối chiếu dữ liệu thực với phần mềm tham chiếu theo SPEC 083; tenant/project scope, revision, audit và undo/redo được bảo toàn. Chỉ sử dụng các khả năng engine thực sự khai báo.

## 07 — Feature Modules

Feature modules lắp vào cùng shell thông qua typed registration: stable ID, menu/Ribbon contribution, panel contribution, commands, route/entry, capability requirements, permissions, lifecycle/disposal, localization. Feature không tự tạo ứng dụng riêng, global store, router hoặc toolbar song song. Core không import module nghiệp vụ dọc; official/third-party plugins theo SDK, signed manifests, grant và policy gates của SPEC 075/083. Chỉ tải module khi cần; không tắt module làm mất dữ liệu người dùng.

Nhóm chức năng yêu cầu:
- Project/Home/Identity: tổ chức, workspace, dự án, tài khoản, quyền, catalog, local/cloud storage, open/save/restore.
- GIS Edit: điểm/đường/vùng, chọn/sửa/vertex, snapping/topology, undo/redo, validate, transactions/changesets, query, attributes, symbology/labels.
- GIS Analysis/Processing: buffer, clip, intersect, union, dissolve, difference, spatial join, reproject, network analysis, modeler, job queue/progress/cancel, output layer, receipts. Form chung; engine local/remote theo capability.
- Raster/3D: GeoTIFF/COG, imagery, DEM/DTM/DSM, raster processing, 3D Tiles, glTF/GLB, point clouds LAS/LAZ/COPC, terrain, visibility/LOD; native/remote provider theo giới hạn thực.
- CAD: DXF/DWG, layer/block/entity, commands, biên tập và đồng bộ CAD–GIS, unit/CRS và export fidelity.
- Survey/Photogrammetry: GNSS/RTK/PPK/NTRIP khi được hỗ trợ; GCP, photo alignment, sparse/dense, surface, orthomosaic, quality review và export. Native GPU và remote jobs chỉ hiển thị hoạt động khi đã kiểm chứng provider; không thay thế engine bằng giao diện demo.
- Cartography/Layout: map layout, title/legend/scale/north arrow/grid, print/export, CRS/datum, bản in tái mở.
- Navigation/Collaboration/AI: geocoding/routing, bookmark, chat/task/shared projects, AI tools; mọi thay đổi dữ liệu theo quyền, consent và audit.
- Marketplace/Plugin/Admin: discovery, install/update/disable/uninstall, permissions, developer SDK, signing, compatibility, organization settings và integration.

Mỗi feature có typed request/response, state machine, error/retry/cancel, access checks ở host/server, offline semantics và migration/recovery. Giữ toàn bộ phạm vi và acceptance của các SPEC cũ; bảng trên là nhóm chức năng, không rút gọn các yêu cầu chi tiết của SPEC 064–083.

## 08 — Platform Adapters

Một contract chung cho frontend, gồm platform/capabilities, auth/session, project catalog/open/save, spatial read/write/changesets, job/receipt/cancel, native/remote assets, file import/export, offline/sync, window, preferences, device input và events. Adapter trả về typed result/error, revision, capability/permission và cancellation; không trả thành công giả. UI chỉ gọi contract/SDK, không rải fetch hoặc invoke theo host trong component. Không dùng user agent làm kiểm tra quyền.

| Host | Adapter | Phạm vi |
|---|---|---|
| Web Browser | HTTP API qua packages/client-sdk, browser APIs | Server-auth, PostGIS/cloud, upload/download, job server, browser storage/offline theo quyền, web worker/cache, collaboration. |
| Desktop Tauri | Cùng React bundle, typed Rust IPC + HTTP API | Local projects/SQLite/SQLCipher/files, native file picker, window, local GIS/CAD/3D/UAV/GPU provider, cloud auth/sync, offline. Không dùng JS bridge rộng quyền, không bỏ tenant policy; chỉ cho phép IPC đã khai báo và host kiểm tra quyền. |
| Mobile Flutter | Dart SDK + Rust FFI/native host | Native touch, GPS/GNSS/camera, offline packages, survey, đồng bộ; chung contract, command semantics, tokens và Core. Không tích hợp component React nguyên dạng. |

Local/cloud và online/offline là hai chiều độc lập. Cùng công cụ ưu tiên provider theo project, capability, quyền và lựa chọn người dùng; giải thích khi không hỗ trợ. Không quảng cáo Web/Desktop/Mobile parity nếu capability chưa có. Giữ draft khi mất mạng, xếp hàng an toàn, xác nhận receipt server, giải quyết conflict, thu hồi phiên/quyền, mã hóa và audit theo SPEC 073/074/083. Không nhúng secret/production credential trong bundle hoặc Frontend Lab.

## Hành vi nghiệm thu tổng thể và bảo toàn kiến trúc

Khi hoàn thiện, một luồng mở dự án → chọn lớp → biên tập → bảng thuộc tính → phân tích → lưu → đóng/mở lại phải sử dụng cùng component/command trên Web và Desktop; so trực quan ở cùng viewport và so dữ liệu/receipt. Kiểm thử light/dark/system, focus/keyboard, tiếng Việt, DPI, resize/docking, lỗi mạng và quyền. Đối chiếu từng nhóm tính năng SPEC 083 và các SPEC phụ thuộc; không xóa đường cũ trước khi thay thế được kiểm chứng. Thử offline/online và conflict, real packaged Desktop, không dùng browser mock thay bằng chứng native. Mobile được kiểm chứng theo contract/luồng native, không coi là đã hoàn thành chỉ vì React build xanh.

Trước mỗi báo cáo hoàn thành, đọc lại nguyên văn yêu cầu và SPEC ban đầu, đối chiếu toàn bộ phạm vi với mã nguồn và bằng chứng, sửa ngay sai lệch có thể xử lý an toàn trong phạm vi được giao, chạy lại kiểm tra liên quan. Nếu còn blocker hoặc phần chưa kiểm chứng phải ghi rõ, không đổi tiêu chí để hợp thức hóa kết quả và không claim hoàn tất. Quy tắc chi tiết tại AGENTS.md và skill ovg-architecture-review.

SPEC này chốt kiến trúc và nền tảng thiết kế; không tự phát sinh plan/tasks/checklist, không thay đổi CI hoặc cổng release, không tự merge/deploy.

## 09 — High-performance rendering and data plane (2026-12-02)

Theo SPEC 085 Part C, frontend chỉ dùng capability đã qualification của canonical SDK/host adapter. Ưu tiên Arrow IPC/GeoArrow cho dữ liệu lớn qua bounded batches, MVT/MLT/COG/COPC/LOD khi provider hỗ trợ; không nhân đôi dữ liệu thành GeoJSON hoặc DOM toàn nguồn, không làm mất IDs/CRS/revisions/selection/drafts. Legacy JSON/MVT và consumer cũ tiếp tục hoạt động; nếu format/provider không được hỗ trợ phải báo rõ hoặc dùng fallback đã kiểm chứng, không nhận nhầm JSON thành binary. Không mở rộng scope quyền hay caching protected data vì thay format.

Giữ cùng React Workbench, Arco và Dockview; MapLibre/Cesium/CAD renderer tiếp tục dùng cho chức năng hiện hành. wgpu/WebGPU, Vello, deck.gl và native renderer là các ứng viên bên dưới renderer contracts, chỉ kích hoạt theo host/hardware/feature parity, không tạo frontend thứ hai. Bảo toàn camera, viewport, picking, layer/style/label, precision, undo/redo và draft khi chuyển provider, resize, đổi dock hoặc reconnect. Dùng GPU buffers, worker, virtualization và cancellation có giới hạn; đo frame pacing, interaction p95, CPU/RAM/VRAM và data transfer trên dataset/hardware đã pin theo SPEC 085, không dùng demo FPS thay nghiệm thu thực.

**Runtime retirement — theo SPEC 085 C5:** Chuyển các caller trong canonical Workbench sang provider mới, không chỉ tạo thêm preview. Capability được chọn từ host adapter và giữ camera/selection/edit history/draft khi đổi engine. Desktop ứng viên có thể chọn MLT trực tiếp từ Project Store và DataFusion mặc định; MVT/JSON vẫn phục vụ interoperability và host chưa chuyển đổi. Không xóa MapLibre GL JS, CAD renderer hoặc provider cũ khi còn caller chưa có hành vi tương đương. Source migration trên Draft không phải production cutover; nghiệm thu renderer thực tế và quyền vẫn bắt buộc trước khi phát hành.
