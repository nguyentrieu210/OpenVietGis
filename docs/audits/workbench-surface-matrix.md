# Wave 14 surface architecture matrix (SPEC 084)

BEFORE = `5315308b` (pre-taxonomy). AFTER = `93abda1c` (HEAD; source identical to `24e3a012`, the last commit is smoke-only).
Scope: `apps/frontend/src`, `packages/ui-react/src` (`packages/spatial-workspace/src` renders no React UI: only `ModeSwitch.tsx`, counted with the shell).
Read-only inventory built from `git grep`/`git show` at both commits. No browser run; anything not traced in code is marked "unverified".

Path shorthands: `fe/` = `apps/frontend/src/`, `ui/` = `packages/ui-react/src/`.

## 1. Summary counts

| Metric | BEFORE | AFTER |
|---|---|---|
| Surfaces (one row per distinct surface; dynamic-id families expanded) | 159 | 159 |
| Same, collapsed like the earlier 143 count (see note) | 144 | 144 |
| Mismatches, all tiers | 61 (incl. 5 Photo*) | 29 + 5 CONTESTED |
| of which K: kind/behaviour/lifecycle | 42 | 10 |
| of which S: stacking-only (raw z-index instead of a `--ovg-z-*` band) | 9 | 9 |
| of which P: `<details>` popovers without Escape/outside-click dismissal | 10 | 10 |
| MIGRATED (BEFORE mismatch, AFTER matches contract) | n/a | 27 |
| OK / EXCEPTION | 93 / 5 | 93 / 5 (plus 27 MIGRATED) |

AFTER by kind (159): modal 47 · modeless 21 · popover 33 · dock 15 · toolbar 14 · workspace-tab 11 · panel 4 · sidebar 3 · context-menu 3 · drawer 2 · inspector 1 · activity-bar 1 · status-bar 1 · transient overlay (not a taxonomy kind) 3.

Reconciliation: 61 before = 27 migrated + 29 remaining + 5 contested.

Why 159 and not 143: the earlier list is not in the repo or job folder, so its rows cannot be compared one by one. This matrix expands dynamic ids into one row each: `app.{dialog}` 7, `gis.edit-history-{kind}` 3, `gis.data-{drawer}` 2, `gis.edit-{mode}` 2, `gis.tool:{title}` 2 and `gis.{calc|join}` 2, which is 10 more than one row per family. It also keeps the 5 `fe/compat/*` duplicates of landing/auth surfaces. Collapsing both gives 144, within 1 of 143. Before and after have the same surface set: Wave 15 turned the floating `CoreWorkbench` into the `tools` Dockview panel, so that stays one row.

Why the mismatch count is not 34: the K tier (42) is the closest to the earlier definition. It is higher mainly because the 20 modal-to-modeless tool windows each get their own row. S and P are contract checks against `surfaces.ts` that the earlier count probably did not include (unverified). The earlier progress note said "13 fixed, 4 partly, 5 contested, 12 open". Since then Wave 15 (tools dock), the Escape/focus fixes and `24e3a012` (4 native confirms) have landed.

Legend: **WW-M** = `WorkbenchWindow surface="modal"` (HostedDialog trap + `.live-shade` backdrop + registry). **WW-ML** = `WorkbenchWindow surface="modeless"` (`useModelessSurface`, registry rank in the floating band, drag, cascade). **HD** = HostedDialog/useHostedDialog. **ND** = native `<dialog>.showModal()`. **AM** = Arco Modal. **AP** = Arco popup. **DV** = Dockview PanelSpec. **LP** = local React popup (document listeners). **DT** = absolutely positioned `<details>`. **FX** = custom fixed/absolute element. **NB** = native browser dialog.
Focus: T = trap, R = return, AF = autofocus. Esc: close / focused (= close-when-focused) / none / native (dialog cancel). Stack: F = `--ovg-z-floating`+rank, M = `--ovg-z-modal`, C = confirm, P = `--ovg-z-popover`, B = base/in-flow, or a raw number.
Phone (`window.css` Wave 11, `workbench.tsx` narrow mode): sheet = bottom sheet ≤92dvh (xs/sm modal); full = full-screen (md+ modal); sheet70 = modeless bottom sheet ≤70dvh; drawer = Dockview edge drawer at narrow width; as-is.
Modules: GIS, CAD, 3D, Raster, Processing, Survey, Georef, Flycam, Desktop Studio (DS), shell. Host: W = Web, D = Desktop, W+D = both.

## 2. Surface table

### 2a. Workbench windows (`WorkbenchWindow`, imported as `Modal` from `fe/studio-ui.tsx:6`)
BEFORE, every window was WW in modal mode, except where noted. Modal = blocking + backdrop, T+R, Esc close, stack M (4800 raw before), persist none.

| # | id | title | host·module | file:line | BEFORE | AFTER | blk/bd | focus | Esc | stack | persist | phone | status |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 1 | gis.layer-properties | Thuộc tính lớp · {lớp} | W·GIS | fe/LayerProperties.tsx:110 | modal WW | modeless WW-ML | N/N | AF/R | focused | F | size (resizeScope) | sheet70 | MIGRATED |
| 2 | gis.workspace-settings | Tùy chỉnh workspace | W·GIS | fe/LayerProperties.tsx:163 | modal WW | modeless WW-ML | N/N | AF/R | focused | F | none (no resizeScope) | sheet70 | MIGRATED |
| 3 | gis.edit-history-history | Lịch sử biên tập lớp | W·GIS | fe/CoreMapTools.tsx:200 | modal WW | modeless WW-ML | N/N | AF/R | focused | F | none | sheet70 | MIGRATED |
| 4 | gis.edit-history-undo | Hoàn tác dữ liệu đã lưu | W·GIS | fe/CoreMapTools.tsx:200 | modal WW | modal WW-M | Y/Y | T/R | close | M | none | full (md) | OK |
| 5 | gis.edit-history-redo | Làm lại dữ liệu đã lưu | W·GIS | fe/CoreMapTools.tsx:200 | modal WW | modal WW-M | Y/Y | T/R | close | M | none | full (md) | OK |
| 6 | gis.map-history | Lịch sử cấu hình bản đồ | W·GIS | fe/CoreMapTools.tsx:200 | modal WW | modeless WW-ML | N/N | AF/R | focused | F | none | sheet70 | MIGRATED |
| 7 | gis.create-feature | Tạo đối tượng GIS | W·GIS | fe/CoreMapTools.tsx:202 | modal WW | modal WW-M | Y/Y | T/R | close | M | none | full | OK |
| 8 | gis.delete-feature | Xóa đối tượng GIS | W·GIS | fe/CoreMapTools.tsx:202 | modal WW | modal WW-M | Y/Y | T/R | close | M | none | full (md; sm would give a sheet) | OK |
| 9 | app.delete-project | Xóa dự án | W·shell | fe/LiveApp.tsx:197 | modal WW | modal WW-M | Y/Y | T/R | close | M | none | full | OK |
| 10 | app.delete-org | Xóa tổ chức | W·shell | fe/LiveApp.tsx:197 | same | same | Y/Y | T/R | close | M | none | full | OK |
| 11 | app.org | Tạo tổ chức | W·shell | fe/LiveApp.tsx:197 | same | same | Y/Y | T/R | close | M | none | full | OK |
| 12 | app.project | Tạo dự án | W·shell | fe/LiveApp.tsx:197 | same | same | Y/Y | T/R | close | M | none | full | OK |
| 13 | app.team | Phân quyền tổ chức & dự án | W·shell | fe/LiveApp.tsx:197 | same (workbench size) | same | Y/Y | T/R | close | M | none | full | OK |
| 14 | app.integrations | Kết nối phần mềm | W·shell | fe/LiveApp.tsx:197 | same (workbench) | same | Y/Y | T/R | close | M | none | full | OK |
| 15 | app.developer | Tích hợp API · Developer Portal | W·shell | fe/LiveApp.tsx:197 | same (xl) | same | Y/Y | T/R | close | M | none | full | OK |
| 16 | plugins.marketplace | Chợ ứng dụng | W·shell | fe/LiveApp.tsx:217 | modal WW, or private `.live-shade.partner-docked` (CSS-only, no trap) when docked | WW-M, or WW-ML when `partnerDocked` | M: Y/Y · ML: N/N | T/R · AF/R | close · focused | M · F | size | full · sheet70 | MIGRATED |
| 17 | gis.navigation-import | Tạo lớp từ kết quả định vị hoặc phân tích | W·GIS | fe/LiveApp.tsx:1092 | modal WW | modal WW-M | Y/Y | T/R | close | M | size | full | OK |
| 18 | gis.data-layer | Quản lý nguồn dữ liệu | W·GIS | fe/LiveApp.tsx:1098 | modal WW | modeless WW-ML | N/N | AF/R | focused | F | size | sheet70 | MIGRATED |
| 19 | gis.data-search | Kết quả tra cứu | W·GIS | fe/LiveApp.tsx:1098 | modal WW | modeless WW-ML | N/N | AF/R | focused | F | size | sheet70 | MIGRATED |
| 20 | gis.performance | Hiệu năng GIS · phiên hiện tại | W·GIS | fe/LiveApp.tsx:1109 | modal WW | modeless WW-ML | N/N | AF/R | focused | F | size | sheet70 | MIGRATED |
| 21 | app.shortcuts | Phím tắt | W·shell | fe/LiveApp.tsx:1109 | modal WW | modeless WW-ML | N/N | AF/R | focused | F | none | sheet70 | MIGRATED |
| 22 | gis.tool:GIS · {phép} | GIS · {phép hình học/phân tích} (ProDock) | W·GIS | fe/ProfessionalTools.tsx:25 | FX `aside.pro-dock role=dialog` (absolute z14 in map, no Esc/focus) | modeless WW-ML xs | N/N | AF/R | focused | F | none | sheet70 | MIGRATED |
| 23 | gis.tool:Topology · kiểm tra chất lượng | Topology · kiểm tra chất lượng | W·GIS | fe/ProfessionalTools.tsx:25 | same FX | modeless WW-ML | N/N | AF/R | focused | F | none | sheet70 | MIGRATED |
| 24 | gis.field-structure | Cấu trúc trường dữ liệu | W·GIS | fe/ProfessionalTools.tsx:149 | modal WW | modal WW-M | Y/Y | T/R | close | M | none | full | OK |
| 25 | gis.calc | Field Calculator | W·GIS | fe/ProfessionalTools.tsx:149 | modal WW | modal WW-M | Y/Y | T/R | close | M | none | full | OK |
| 26 | gis.join | Join bảng Excel / CSV | W·GIS | fe/ProfessionalTools.tsx:149 | modal WW | modal WW-M | Y/Y | T/R | close | M | none | full | OK |
| 27 | gis.attribute-statistics | Thống kê thuộc tính | W·GIS | fe/ProfessionalTools.tsx:149 | modal WW | modeless WW-ML | N/N | AF/R | focused | F | none | sheet70 | MIGRATED |
| 28 | gis.remove-layer | Gỡ lớp khỏi dự án | W·GIS | fe/QgisWorkspace.tsx:185 | modal WW | modal WW-M | Y/Y | T/R | close | M | none | full (md) | OK |
| 29 | gis.display-crs | Hệ tọa độ hiển thị | W·GIS | fe/QgisWorkspace.tsx:257 | modal WW | modal WW-M | Y/Y | T/R | close | M | size | full | OK |
| 30 | gis.survey | Trắc địa · tính toán tọa độ phẳng | W·Survey | fe/SurveyWorkbench.tsx:16 | modal WW lg | modeless WW-ML | N/N | AF/R | focused | F | none | sheet70 | MIGRATED |
| 31 | gis.feature-form | Sửa biểu mẫu đối tượng | W·GIS | fe/attributes/AttributeEditor.tsx:29 | modal WW + private `.ovg-feature-dialog .live-shade` backdrop (z4800) | modeless WW-ML (portal), closeOnBackdrop=false | N/N | AF/R | focused | F | none | sheet70 | MIGRATED |
| 32 | cartography.print-layout | Print Layout · trình thiết kế bản in | W·GIS | fe/cartography/PrintDesigner.tsx:22 | modal WW xl | modal WW-M | Y/Y | T/R | close | M | none | full | OK |
| 33 | desktop.create-feature | Tạo đối tượng GIS | D·DS | fe/desktop/LocalWorkbench.tsx:639 | modal WW sm | modal WW-M sm | Y/Y | T/R | close | M | none | sheet | OK |
| 34 | gis.create-layer | Tạo lớp rỗng | W·GIS | fe/editing/AdvancedEditor.tsx:182 | modal WW | modal WW-M | Y/Y | T/R | close | M | none | full | OK |
| 35 | gis.edit-attribute | Sửa thuộc tính đối tượng | W·GIS | fe/editing/AdvancedEditor.tsx:182 | modal WW | modeless WW-ML | N/N | AF/R | focused | F | none | sheet70 | MIGRATED |
| 36 | gis.edit-bulk | Sửa thuộc tính hàng loạt | W·GIS | fe/editing/AdvancedEditor.tsx:182 | modal WW | modal WW-M | Y/Y | T/R | close | M | none | full | OK |
| 37 | raster.delete | Xóa raster dự án | W·Raster | fe/raster/ProjectRaster.tsx:42 | modal WW | modal WW-M | Y/Y | T/R | close | M | none | full (md) | OK |
| 38 | raster.sentinel | Sentinel-2 phân tích ảnh | W·Raster | fe/SentinelWorkbench.tsx:21 | FX `aside.pro-dock role=dialog` | modeless WW-ML, closeDisabled while busy | N/N | AF/R | focused | F | none | sheet70 | MIGRATED |
| 39 | terrain.engineering | Địa hình kỹ thuật | W·3D/Survey | fe/TerrainEngineering.tsx:137 | FX `aside.pro-dock role=dialog` | modeless WW-ML | N/N | AF/R | focused | F | none | sheet70 | MIGRATED |
| 40 | raster.georeferencer | Georeferencer | W·Georef | fe/georeference/GeoreferenceWorkbench.tsx:58 | FX `aside.pro-dock role=dialog` | modeless WW-ML | N/N | AF/R | focused | F | none | sheet70 | MIGRATED |
| 41 | raster.analysis | Phân tích Raster | W·Raster | fe/raster/RasterWorkbench.tsx:119 | FX `aside.pro-dock role=dialog` | modeless WW-ML | N/N | AF/R | focused | F | none | sheet70 | MIGRATED |
| 42 | raster.report | {tiêu đề báo cáo raster} | W·Raster | fe/raster/RasterReportWorkbench.tsx:41 | FX `aside.pro-dock role=dialog` | modeless WW-ML | N/N | AF/R | focused | F | none | sheet70 | MIGRATED |

### 2b. Other modal surfaces

| # | id | title | host·module | file:line | BEFORE | AFTER | blk/bd | focus | Esc | stack | persist | phone | status |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 43 | app.confirm | Xác nhận / Nhập / Thông báo (uiConfirm/uiPrompt/uiAlert, 43 call sites) | W+D·shell | fe/ui-dialog.tsx:12 | HD + own shade, z5000 raw, unregistered | same, registered `app.confirm` | Y/Y | T/R | close | raw 5000 (= C value, not the token) | none | as-is (own CSS, unverified) | OK |
| 44 | gis.export | Xuất dữ liệu | W·GIS | fe/transfer/ExportDialog.tsx:84 | FX `role=dialog aria-modal` with no trap; local Escape | HD (useHostedDialog) + registry | Y/Y | T/R | close (not while busy) | raw 4500 (`.ovg-ws-shade`) | none | as-is | MIGRATED |
| 45 | cartography.layout-designer | Layout Designer | W·GIS | fe/cartography/LayoutDesigner.tsx:155 | FX full-screen `aria-modal` with no trap | HD + registry; Escape goes through the unsaved-changes guard | Y/full-screen | T/R | close | raw 4200 | none | full | MIGRATED |
| 46 | (unregistered) ProjectOpenDialog | Mở dự án | W+D·shell (fe/WorkspacePicker.tsx:47, fe/desktop/DesktopEntry.tsx:251, fe/desktop/UnifiedWorkbench.tsx:480) | fe/ProjectOpenDialog.tsx:32 | HD + `.ovg-ws-shade` | unchanged | Y/Y | T/R | close | raw 4500 | none | as-is | MISMATCH (K: not registered, raw z) |
| 47 | (unregistered) ui-react `Dialog` primitive | {title} | none (no app caller; demo only) | ui/overlays.tsx:10 | HD + portal, `.ovg-v2-backdrop` 1000 / dialog 1001 | unchanged | Y/Y | T/R | close | raw 1000/1001 (below F) | none | as-is | MISMATCH (K, latent) |
| 48 | (Arco) command palette | Tìm công cụ và lệnh | W+D·shell | ui/commands/palette-view.tsx:35 | AM at Arco 1001, under the header (4100) and windows | AM mapped to M (`window.css` `.arco-modal-*`) | Y/Y | Arco focus (unverified)/R | close | M | none | Arco default | MIGRATED |
| 49 | (Arco) account dialog | {đăng nhập/tài khoản} | W·shell | fe/AccountDialog.tsx:44 | AM 1001 | AM → M | Y/Y | Arco | close | M | none | Arco | OK |
| 50 | (Arco) Google link | {title} | W·shell | fe/GoogleLink.tsx:76 | AM | AM → M | Y/Y | Arco | close | M | none | Arco | OK |
| 51 | (Arco) Google return | {title} | W·shell | fe/GoogleReturn.tsx:75 | AM | AM → M | Y/Y | Arco | close | M | none | Arco | OK |
| 52 | (Arco) landing search | Tìm kiếm OpenVietGIS | W·public | fe/LandingHeader.tsx:175 | AM focusLock | AM → M | Y/Y | T | close | M | none | Arco | OK |
| 53 | (Arco) landing search (compat) | Tìm kiếm OpenVietGIS | W·public | fe/compat/LandingHeader.tsx:179 | same | same | Y/Y | T | close | M | none | Arco | OK |
| 54 | (Arco) donate | Ủng hộ OpenVietGIS | W·public | fe/LandingPage.tsx:231 | AM | AM → M | Y/Y | Arco | close | M | none | Arco | OK |
| 55 | (Arco) capture | {ảnh chụp} | W·public | fe/LandingPage.tsx:243 | AM | AM → M | Y/Y | Arco | close | M | none | Arco | OK |
| 56 | (Arco) donate (compat) | Ủng hộ OpenVietGIS | W·public | fe/compat/LandingPage.tsx:245 | AM | AM → M | Y/Y | Arco | close | M | none | Arco | OK |
| 57 | (Arco) capture (compat) | {ảnh chụp} | W·public | fe/compat/LandingPage.tsx:257 | AM | AM → M | Y/Y | Arco | close | M | none | Arco | OK |
| 58 | (Arco) auth flow | {title} · OpenVietGIS | W·shell | fe/compat/AuthFlow.tsx:92 | AM focusLock | AM → M | Y/Y | T | close | M | none | Arco | OK |
| 59 | (Arco) create dialog | {Tạo …} | W·shell | fe/compat/CreateDialog.tsx:27 | AM (Esc off while busy) | AM → M | Y/Y | Arco | close | M | none | Arco | OK |
| 60 | (unregistered) CAD engine editor | Biên tập bản vẽ CAD | D·CAD | fe/desktop/CadEnginePanel.tsx:116 | ND showModal (whole CAD editing workspace) | unchanged | Y/Y (top layer) | native inert/R | native, guarded by onCancel | top layer, outside the bands | none | as-is | MISMATCH (K: a tool workspace in a blocking native modal; unregistered) |
| 61 | (unregistered) unsaved changes | Thay đổi chưa lưu | D·DS | fe/desktop/DesktopEntry.tsx:258 | ND showModal | unchanged | Y/Y | native/R | native (guarded) | top layer | none | as-is | EXCEPTION (a real decision; the native top-layer modal meets the blocking contract; only registry membership is missing) |
| 62 | Photo accuracy report | Báo cáo kiểm tra độ chính xác | D·Flycam | fe/desktop/PhotoAccuracyReport.tsx:36 | ND | unchanged | Y/Y | native | native | top layer | none | as-is | CONTESTED |
| 63 | Photo GCP viewer | Trình xem ảnh khảo sát | D·Flycam | fe/desktop/PhotoGcpEditor.tsx:136 | ND | unchanged | Y/Y | native | native | top layer | none | as-is | CONTESTED |
| 64 | Photo 3D model viewer | Xem mô hình 3D | D·Flycam | fe/desktop/PhotoModelPanel.tsx:88 | ND | unchanged | Y/Y | native | native | top layer | none | as-is | CONTESTED |
| 65 | Photo product viewer | Xem sản phẩm Flycam | D·Flycam | fe/desktop/PhotoPipeline.tsx:111 | ND | unchanged | Y/Y | native | native | top layer | none | as-is | CONTESTED |
| 66 | Photo processing report | {báo cáo xử lý} | D·Flycam | fe/desktop/PhotoProcessingReport.tsx:126 | ND | unchanged | Y/Y | native | native | top layer | none | as-is | CONTESTED |
| 67 | A34 native browser dialogs | window.confirm / prompt (no theme, blocks the renderer) | W+D·many | §6 (78 sites) | NB, 82 sites | NB, 78 sites (4 Web sites moved to uiConfirm in `24e3a012`) | Y (OS) | browser | browser | browser | none | browser | MISMATCH (K, partly migrated) |

### 2c. Dockview panels (stack B, persist layout, no Escape, phone = edge drawer for side docks unless the layout is locked)

| # | id | title | host·module | file:line | BEFORE | AFTER (kind) | status |
|---|---|---|---|---|---|---|---|
| 68 | studio:map | Bản đồ | W·GIS | ui/workbench/project-panels.ts:6 via fe/StudioDockview.tsx:23 | DV persistent | workspace-tab (document) | OK |
| 69 | studio:layers | Lớp | W·GIS | ui/workbench/project-panels.ts:7 | DV left | sidebar | OK |
| 70 | studio:attributes | Bảng thuộc tính | W·GIS | ui/workbench/project-panels.ts:8 | DV below | panel | OK |
| 71 | studio:inspector | Thông tin | W·GIS | fe/StudioDockview.tsx:24 | DV right | inspector | OK |
| 72 | studio:comparison | Bản đồ so sánh | W·GIS | fe/StudioDockview.tsx:25 | DV document | workspace-tab | OK |
| 73 | studio:comparison2 | Bản đồ so sánh 2 | W·GIS | fe/StudioDockview.tsx:26 | DV document | workspace-tab | OK |
| 74 | studio:comparison3 | Bản đồ so sánh 3 | W·GIS | fe/StudioDockview.tsx:27 | DV document | workspace-tab | OK |
| 75 | studio:temporal | Bản đồ thời gian | W·GIS | fe/StudioDockview.tsx:28 | DV document | workspace-tab | OK |
| 76 | studio:processing | Hộp công cụ xử lý | W·Processing | fe/StudioDockview.tsx:29 | DV | dock | OK |
| 77 | studio:tools | Công cụ GIS (CoreWorkbench: catalog/CRS, import/export, editing, analysis…) | W·GIS | fe/StudioDockview.tsx:31; fe/CoreWorkbench.tsx:31; slot fe/LiveApp.tsx:1061 | floating FX `aside.core-workbench role=dialog aria-modal=false` over the map, no Esc/registry | DV dock, `role=region` | MIGRATED (Wave 15) |
| 78 | studio:modeler | Processing Modeler | W·Processing | fe/StudioDockview.tsx:32; fe/processing/ProcessingModeler.tsx:106 | DV, but content `role=dialog aria-modal=false` | DV panel, `role=region` | MIGRATED |
| 79 | studio:ai | AI Copilot | W·shell | fe/StudioDockview.tsx:33 | DV | dock | OK |
| 80 | studio:scene | Các lớp 3D | W·3D | fe/StudioDockview.tsx:34 | DV | dock | OK |
| 81 | studio:overview | Tổng quan không gian | W·GIS | fe/StudioDockview.tsx:35 | DV readOnlyPopout | dock | OK |
| 82 | cad:map | Bản vẽ CAD | W·CAD | fe/cad/CadDockview.tsx:9 | DV persistent | workspace-tab | OK |
| 83 | cad:cad-links | Liên kết GIS | W·CAD | fe/cad/CadDockview.tsx:10 | DV right | dock | OK |
| 84 | desktop:map | Bản đồ | D·DS | fe/desktop/DesktopProject.tsx:26 | DV | workspace-tab | OK |
| 85 | desktop:layers | Lớp | D·DS | fe/desktop/DesktopProject.tsx:26 | DV persistent | sidebar | OK |
| 86 | desktop:attributes | Bảng thuộc tính | D·DS | fe/desktop/DesktopProject.tsx:26 | DV | panel | OK |
| 87 | desktop:inspector | Xử lý ảnh Flycam | D·Flycam | fe/desktop/DesktopProject.tsx:27 | DV | dock (content is PhotoDock, contested) | OK |
| 88 | desktop:processing | Xử lý không gian | D·Processing | fe/desktop/DesktopProject.tsx:28 | DV | dock (content is ProcessingPanel, contested) | OK |
| 89 | unified:map | Bản đồ ACID | D·DS | fe/desktop/UnifiedDockview.tsx:9 | DV | workspace-tab | OK |
| 90 | unified:controls | Dự án và lớp | D·DS | fe/desktop/UnifiedDockview.tsx:10 | DV | sidebar | OK |
| 91 | unified:attributes | Thuộc tính | D·DS | fe/desktop/UnifiedDockview.tsx:11 | DV | panel | OK |
| 92 | unified:tools | Công cụ và in ấn | D·DS | fe/desktop/UnifiedDockview.tsx:12 | DV | dock | OK |
| 93 | unified:data | Dữ liệu và tài nguyên | D·DS | fe/desktop/UnifiedDockview.tsx:13 | DV | dock | OK |
| 94 | unified:processing | Processing và plugin | D·Processing | fe/desktop/UnifiedDockview.tsx:14 | DV | dock | OK |
| 95 | unified:cad | CAD native | D·CAD | fe/desktop/UnifiedDockview.tsx:15 | DV | dock | OK |
| 96 | unified:scene | Địa cầu 3D offline | D·3D | fe/desktop/UnifiedDockview.tsx:16 | DV | dock | OK |
| 97 | plugin:* | {plugin panel contributions} | W·shell | ui/workbench/panel-slots.tsx:17 | DV | dock | OK |

### 2d. Floating panels, toasts, transient overlays

| # | id | title | host·module | file:line | BEFORE | AFTER | blk/bd | focus | Esc | stack | persist | phone | status |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 98 | (unregistered) styling dock | Bảng kiểu lớp | W·GIS | fe/LayerProperties.tsx:110 (`ovg-styling-dock`); css fe/layer-properties.css:6 | FX fixed `aside role=complementary`, z850 | unchanged | N/N | none | none (unverified) | raw 850 | size (Splitter width) | as-is (unverified) | MISMATCH (K: a dock outside Dockview, not a registered surface) |
| 99 | (unregistered) team collaboration | Cộng tác dự án | W·shell | fe/collaboration/TeamCollaboration.tsx:98 | FX portal aside, z1000 | unchanged | N/N | none | none | raw 1000 (below F) | none | own @media (unverified) | MISMATCH (K: drawer/modeless contract missing: no Escape, no registry, below windows) |
| 100 | (unregistered) map chat rail + pane | Chat | W·shell | fe/collaboration/MapChat.tsx:75 (portal :103) | FX `.ovg-chat-root` z3800 | unchanged | N/N | none | none for the pane | raw 3800 | localStorage (pane size) | unverified | MISMATCH (K: drawer contract missing) |
| 101 | cursor chat | (ô chat tại con trỏ) | W·shell | fe/collaboration/MapChat.tsx:104 | LP form | unchanged | N/N | AF | focused (onKeyDown) | raw 4000 | none | as-is | MISMATCH (S) |
| 102 | chat danmaku / burst | (hiệu ứng, aria-hidden) | W·shell | fe/collaboration/MapChat.tsx:105-106 | FX decor | unchanged | N/N | none | none | raw 3900/6000 | none | as-is | EXCEPTION (non-interactive decoration) |
| 103 | (unregistered) AI Copilot floating panel | AI Copilot | W·shell | fe/AiCopilotPanel.tsx:47 (header use fe/LiveApp.tsx:1088); css fe/ai-copilot/first-party.css:6 | FX fixed, z 2147483000 (above every modal) | FX fixed at `var(--ovg-z-floating)` | N/N | unverified | none found | F token, but no rank | none | portal to body | MISMATCH (K, partly migrated: stacking fixed, still unregistered with no Escape) |
| 104 | sketch HUD | (vẽ/đo: tọa độ, khóa khoảng cách) | W·GIS | fe/CoreMapTools.tsx:195 (`panel core-sketch`) | FX absolute z12 in map | unchanged | N/N | none | sketch cancel | B (in map) | none | as-is | EXCEPTION (in-canvas HUD of the active sketch) |
| 105 | reminder toast | Nhắc việc | W·shell | fe/collaboration/TaskReminder.tsx:22 | FX fixed role=status | unchanged | N/N | none | none | raw 4200 (below M; toasts belong above) | none | as-is | MISMATCH (S) |
| 106 | Arco Message/Notification | (toasts) | W+D·shell | ui/workbench/window.css (mapping) | AP at 1000, under windows | AP → P | N/N | none | none | P | none | as-is | MIGRATED |
| 107 | splitter ghost | (kéo đổi cỡ) | W+D·shell | ui/workbench/splitter.tsx:25 | FX z3000 | unchanged | transient | – | blocks Escape while dragging | raw 3000 | – | – | EXCEPTION (transient drag feedback) |
| 108 | toolbar drag preview / virtual dock row | (kéo thanh công cụ) | W+D·shell | ui/toolbar/dockable.tsx:144-145 | FX z20000 / z19 | unchanged | transient | – | – | raw 20000 / 19 | – | – | EXCEPTION (transient drag feedback) |

### 2e. Popovers and context menus

Before and after are unchanged unless noted. Arco popups moved to the P band in AFTER.

| # | id | title | host·module | file:line | mechanism | Esc / outside | stack | phone | status |
|---|---|---|---|---|---|---|---|---|---|
| 109 | layer context menu | {tên lớp} | W·GIS | fe/QgisWorkspace.tsx:182 | LP role=menu, roving focus, returns focus | Esc + outside | raw 30 (`.qgis-context`) | as-is | MISMATCH (S) |
| 110 | layer-group context menu | Nhóm {đường dẫn} | W·GIS | fe/QgisWorkspace.tsx:183 | LP role=menu | Esc + outside | raw 30 | as-is | MISMATCH (S) |
| 111 | map context menu | {đối tượng} | W·GIS | fe/LiveApp.tsx:1112 | LP role=menu | Esc + outside (:437) | raw 1200 (`.ovg-map-menu`; below F) | as-is | MISMATCH (S) |
| 112 | quick label/symbol | Nhãn nhanh / Ký hiệu nhanh | W·GIS | fe/QgisWorkspace.tsx:181 | LP fixed, role=dialog (non-modal) | Esc + outside (:108) | raw 1200 | as-is | MISMATCH (S) |
| 113 | display themes | Chủ đề hiển thị cá nhân | W·GIS | fe/QgisWorkspace.tsx:169 | LP absolute role=menu (in dock) | toggle only; no Esc, no outside click | raw 60 (local) | as-is | MISMATCH (K: popover dismissal) |
| 114 | layer state filter | Trạng thái lớp | W·GIS | fe/QgisWorkspace.tsx:169 | LP absolute in the layers dock | Esc + outside | local 70 | as-is | OK |
| 115 | batch actions | Thao tác bổ sung | W·GIS | fe/QgisWorkspace.tsx:170 | LP absolute in dock | Esc + outside | local 70 | as-is | OK |
| 116 | layer opacity | Độ trong suốt · {lớp} | W·GIS | fe/QgisWorkspace.tsx:184 | LP fixed (opened from the layer menu) | mouseleave / "Xong" only; no Esc | raw 4600 | as-is | MISMATCH (K: no Escape; raw z) |
| 117 | emoji picker | Chọn biểu tượng | W·shell | fe/EmojiPicker.tsx:17 | LP role=dialog inside chat | Esc | inherits chat root | as-is | OK |
| 118 | ribbon dropdown | {nhóm lệnh} / Tìm lệnh | W+D·shell | ui/menubar/host-menu.tsx:60 | LP portal | Esc + outside | raw 10000 (above C) | as-is | MISMATCH (S) |
| 119 | plugin submenu | {plugin} | W+D·shell | ui/menubar/host-menu.tsx:60 | LP role=menu | Esc | raw 10001 | as-is | MISMATCH (S) |
| 120 | command suggestions | Lệnh khả dụng | W+D·shell | ui/commands/host-command-bar.tsx:139 | combobox listbox | Esc | in command bar | as-is | OK |
| 121 | command history | Lịch sử lệnh | W+D·shell | ui/commands/host-command-bar.tsx:134 | LP | Esc / close button | in command bar | as-is | OK |
| 122 | account popover | Tài khoản | W+D·shell | ui/workbench/account.tsx:4 via fe/AccountMenu.tsx:38 | LP region | Esc + outside (fe/AccountMenu.tsx:26) | raw 150 / 4300 in rail | as-is | MISMATCH (S) |
| 123 | header tools (phone) | {tools label} | W+D·shell | ui/workbench/frame.tsx:21-24 | disclosure row | Esc + focus return + outside | header 4100 | phone-only | OK |
| 124 | hotkey menu | Phím tắt (bật/tắt, bảng) | W·GIS | fe/LiveApp.tsx:1088 | DT | outside only (fe/LiveApp.tsx:417); no Esc | header | as-is | MISMATCH (P) |
| 125 | toolbar presets | Thanh công cụ | W·GIS | fe/StudioDockview.tsx:153 | DT absolute | none | local | as-is | MISMATCH (P) |
| 126 | workspace presets | Không gian làm việc | W·GIS | fe/StudioDockview.tsx:153 | DT absolute | none | local | as-is | MISMATCH (P) |
| 127 | Dockview window menu | Cửa sổ | W+D·shell | ui/workbench.tsx:504 | DT | none | raw 100 | as-is | MISMATCH (P) |
| 128 | Dockview compact layout menu | Bố cục bảng | W+D·shell | ui/workbench.tsx:505 | DT | none | raw 70 | as-is | MISMATCH (P) |
| 129 | Dockview layout popover | Cấu hình bố cục | W+D·shell | ui/workbench.tsx:506 | AP Popover escToClose | Esc + outside | P (was 1000) | as-is | OK |
| 130 | 3D options | Thiết lập 3D | W·3D | fe/SpatialWorkspace.tsx:342 | DT | closes on one action only; no Esc | local | as-is | MISMATCH (P) |
| 131 | project storage mode | Chế độ dự án: … | W+D·shell | fe/ProjectWorkbenchFrame.tsx:22 | DT | none | raw 2 | as-is | MISMATCH (P) |
| 132 | desktop appearance | Giao diện | D·DS | fe/desktop/DesktopEntry.tsx:250 | DT | none | raw 80 | as-is | MISMATCH (P) |
| 133 | desktop display | Màn hình | D·DS | fe/desktop/DesktopDisplayControl.tsx:15 | DT | none | local | as-is | MISMATCH (P) |
| 134 | CAD about | ⋯ / Giới thiệu CAD | W·CAD | fe/cad/CadEditorPanel.tsx:89 | DT | none | raw 30 | as-is | MISMATCH (P) |
| 135 | Arco Select/Tooltip/Trigger (aggregate: 25 sites in 13 files) | {select lists, tooltips} | W+D | e.g. fe/StudioDockview.tsx:153, fe/AdaptiveRail.tsx:14 | AP | Arco | P (was 1000, hidden under modal windows at 4800) | as-is | MIGRATED |
| 136 | landing mega-menu | {nhóm} | W·public | fe/LandingHeader.tsx:124 | AP Trigger | Arco | raw 1000 (public page) | as-is | OK |
| 137 | landing mega-menu (compat) | {nhóm} | W·public | fe/compat/LandingHeader.tsx:126 | AP | Arco | raw 1000 | as-is | OK |
| 138 | landing theme menu | {giao diện} | W·public | fe/LandingHeader.tsx:159 | AP Dropdown | Arco | P | as-is | OK |
| 139 | landing theme menu (compat) | {giao diện} | W·public | fe/compat/LandingHeader.tsx:162 | AP Dropdown | Arco | P | as-is | OK |
| 140 | ui-react `Menu` primitive | {label} | lib | ui/overlays.tsx:20 | AP Dropdown | Arco | P | as-is | OK |
| 141 | ui-react `Popover` primitive | {title} | lib | ui/overlays.tsx:24 | AP Popover escToClose | Esc | P | as-is | OK |

### 2f. Chrome: activity bar, toolbars, tabs, status bar (stack B, no Escape, not blocking)

| # | id | title | host·module | file:line | kind | persist | phone | status |
|---|---|---|---|---|---|---|---|---|
| 142 | project header | {thương hiệu · dự án · công cụ} | W+D·shell | ui/workbench/frame.tsx:25 | toolbar | none | compact header, tools in a disclosure | OK (raw 4100 above F by design, §5) |
| 143 | activity rail | (rail khu vực) | W+D·shell | fe/AdaptiveRail.tsx:10 (fe/SpatialWorkspace.tsx:344, fe/desktop/DesktopEntry.tsx:242, fe/ProjectWorkbenchFrame.tsx:35) | activity-bar | none | adaptive | OK |
| 144 | mode switch | Không gian làm việc (GIS/3D/CAD…) | W·shell | fe/SpatialWorkspace.tsx:341 | workspace-tab | none | portal to the top bar | OK |
| 145 | ribbon | (CoreRibbon / WorkbenchCommandMenu) | W+D·shell | ui/menubar/host-menu.tsx:20 | toolbar | none | as-is | OK |
| 146 | map toolbar (dockable) | (QGIS toolbar rows) | W+D·GIS/DS | ui/toolbar/dockable.tsx:25 (fe/QgisWorkspace.tsx:61, fe/desktop/LocalWorkbench.tsx:634) | toolbar | layout (localStorage) | as-is | OK |
| 147 | floating tool palettes | Thanh công cụ nổi | W+D·GIS | ui/toolbar/dockable.tsx:140 | toolbar (floating in map) | layout | as-is | OK |
| 148 | command bar | Dòng lệnh GIS | W+D·shell | ui/commands/host-command-bar.tsx:22 | toolbar | none | as-is | OK |
| 149 | status bar | (WorkbenchStatusBar/Region) | W+D·shell | ui/statusbar/index.tsx:6 | status-bar | none | as-is | OK |
| 150 | layout toolbar | Bố cục không gian | W+D·shell | ui/workbench.tsx:504 | toolbar | layout | compact Popover | OK |
| 151 | Dockview tabs / groups | (tab nhóm) | W+D·shell | ui/workbench.tsx:209 | workspace-tab (+ phone edge drawers) | layout | drawer | OK |
| 152 | context toolbar | Công cụ {khu vực} | W·GIS | fe/QgisWorkspace.tsx:55 | toolbar | none | as-is | OK |
| 153 | plugin palette | Công cụ plugin | W·shell | fe/plugins/PluginWorkspace.tsx:29 | toolbar (dock or float) | layout | as-is | OK |
| 154 | CAD editor toolbar | (lệnh CAD) | W·CAD | fe/cad/CadEditorPanel.tsx:91 | toolbar (portal to slot) | none | as-is | OK |
| 155 | desktop ribbon | Công cụ bản đồ | D·DS | fe/desktop/LocalWorkbench.tsx:628 | toolbar | none | as-is | OK |
| 156 | desktop advanced tools | Công cụ GIS nâng cao | D·DS | fe/desktop/LocalWorkbench.tsx:659 | toolbar | none | as-is | OK |
| 157 | desktop document tabs | Dự án đang mở | D·DS | fe/desktop/DesktopEntry.tsx:262 | workspace-tab | none | as-is | OK |
| 158 | CAD engine ribbon | Lệnh CAD | D·CAD | fe/desktop/CadEnginePanel.tsx:118 | toolbar (inside #60) | none | as-is | OK |
| 159 | inspector toolbar | Thao tác đối tượng | W·GIS | fe/LiveApp.tsx:1071 | toolbar | none | as-is | OK |

## 3. Remaining mismatches (29) and the smallest fix for each

K tier: kind, behaviour or lifecycle (10)
1. **#46 ProjectOpenDialog** (fe/ProjectOpenDialog.tsx:32, fe/project-open.css:1). Add a shade ref with `useLayoutEffect(()=>registerSurface("app.project-open","modal",ref.current!),[])` and set `.ovg-ws-shade{z-index:var(--ovg-z-modal)}`. Focus, trap and Escape already come from HostedDialog. The same z change covers #44 `gis.export`, which shares `.ovg-ws-shade`.
2. **#60 CAD engine editor** (fe/desktop/CadEnginePanel.tsx:115-118). Replace the `<dialog>`/`showModal()` pair with `<WorkbenchWindow id="cad.engine-editor" surface="modeless" size="xl" resizeScope="cad.engine-editor" closeDisabled={busy||steps.length>0}>`. The `onCancel` guard becomes `closeDisabled`. Use `surface="modal"` instead if CAD edits must block the map.
3. **#67 Native browser dialogs** (78 sites, §6). Inside async handlers, `if(!window.confirm(m))` → `if(!(await uiConfirm(m)))`, and `window.prompt` → `uiPrompt` (fe/desktop/DesktopEntry.tsx:178). Two synchronous guards cannot await a promise, so either keep them as documented EXCEPTIONs or make the guard API async: fe/LiveApp.tsx:650 (leave project) and fe/StudioDockview.tsx:153 (`canReset`). The Photo* and ProcessingPanel sites are contested (§4).
4. **#47 ui-react `Dialog` primitive** (ui/overlays.tsx:10, ui/styles.css:27-28, 34). It has no app caller. Either delete it, or set `.ovg-v2-backdrop,.ovg-v2-dialog{z-index:var(--ovg-z-modal)}` (and `.ovg-v2-positioner{z-index:var(--ovg-z-popover)}`) and register it like `app.confirm`.
5. **#98 Styling dock** (fe/LayerProperties.tsx:110, fe/layer-properties.css:6). Render the non-modal branch as `<Modal id="gis.layer-styling" surface="modeless" resizeScope=…>`, which gives the floating band, Escape when focused, focus return and the phone sheet. The alternative is a Dockview `styling` PanelSpec beside `inspector`.
6. **#99 Team collaboration** (fe/collaboration/TeamCollaboration.tsx:98, team-collaboration.css:1). Wrap the portalled `<aside>` in `WorkbenchWindow surface="modeless" id="collab.team"`, or at minimum call `registerSurface("collab.team","drawer",el)` plus `useModelessSurface(ref,close)`.
7. **#100 Map chat** (fe/collaboration/MapChat.tsx:75/103, ui/workbench/styles/qgis-theme.css:502). Call `registerSurface("collab.chat","drawer",root)` and `useModelessSurface` on the open pane, and set `.ovg-chat-root{z-index:var(--ovg-z-floating)}`.
8. **#103 AI Copilot floating panel** (fe/AiCopilotPanel.tsx:45-47). Call `registerSurface("ai.copilot","modeless",host)` and `useModelessSurface(host,onDismiss)`. The stacking token is already in place.
9. **#113 Display themes popover** (fe/QgisWorkspace.tsx:169). Add one effect that closes it on Escape and outside pointerdown, copied from the filter/batch popovers (fe/QgisWorkspace.tsx ~105).
10. **#116 Opacity popover** (fe/QgisWorkspace.tsx:184, qgis-theme.css:612). Same effect (Escape + outside click), and `z-index:var(--ovg-z-popover)`.

S tier: stacking only (9). One CSS edit sets each of these to `z-index:var(--ovg-z-popover)`:
`.qgis-context` (ui/workbench/styles/qgis-workspace.css:10; #109, #110), `.ovg-map-menu` (qgis-theme.css:179; #111), `.ovg-layer-quick` (qgis-workspace.css:207; #112), `.core-ribbon-menu.core-ribbon-menu-fixed,.ovg-plugin-submenu` (ui/menubar/host-menu.css:3, :27; #118, #119), `.ovg-account-popover` (ui/workbench/account.css:9, adaptive-workbench.css:54; #122), `.ovg-cursor-chat` (qgis-theme.css:286; #101), `.ovg-reminder-toast` (qgis-theme.css:460; #105).

P tier: `<details>` popovers (10): #124 hotkey menu, #125 toolbar presets, #126 workspace presets, #127 window menu, #128 compact layout menu, #130 3D options, #131 storage mode, #132 desktop appearance, #133 desktop display, #134 CAD about.
Smallest fix: generalise the single outside-click listener that already exists at fe/LiveApp.tsx:417 into one shared listener in `WorkbenchFrame` (ui/workbench/frame.tsx). On pointerdown outside, or on Escape while focus is inside, it removes `open` from `details[data-popover][open]` and focuses its `<summary>`. Then add `data-popover` to the 10 `<details>`.

## 4. Contested or out-of-scope files (owned by PRs #216/#218/#219/#221; no edits proposed)
- `fe/desktop/ProcessingPanel.tsx`: native confirm at :151; it is the content of dock #88.
- `fe/desktop/processing-form.ts` (+ test): no surface found.
- `fe/platform/desktop.ts`: no surface found.
- Photo*: `PhotoAccuracyReport.tsx:36` (#62), `PhotoGcpEditor.tsx:136` (#63), `PhotoModelPanel.tsx:88` (#64), `PhotoPipeline.tsx:111` (#65), `PhotoProcessingReport.tsx:126` (#66). These are all `<dialog>.showModal()`. Native confirms: `PhotoGcpEditor.tsx:33, :70, :174`, `PhotoModelPanel.tsx:86`, `PhotoProductsPanel.tsx:54`. Also `PhotoCloudPanel.tsx:150` (toolbar), `PhotoReferenceTable.tsx`, `PhotoTerrainPanel.tsx`, `PhotoWorkspacePanel.tsx`, `photo-cloud-view.*`, `photo-ui.css`.
- `fe/desktop/photo/PhotoGeorefPanel.tsx`, `georef.ts`: only inline `<details>` disclosures, not surfaces.
- Dock #87 "Xử lý ảnh Flycam" (fe/desktop/DesktopProject.tsx:27) is not contested itself; it only hosts PhotoDock.

## 5. Raw z-index > 100 at HEAD (38; BEFORE had 41)
Token users at HEAD: ui/workbench/window.css (modal, modeless, Arco mapping), ui/workbench/surfaces.ts (rank), fe/ai-copilot/first-party.css:6. Tokens are defined in `packages/design-tokens/workbench.css:16` (`--ovg-z-floating:3900; modal:4800; confirm:5000; popover:5100`). **None of the values below uses a `--ovg-z-*` token.**

| file:line | value | selector | note |
|---|---|---|---|
| ui/workbench/account.css:9 | 150 | .ovg-workbench-account.ovg-account-popover | popover, S |
| ui/workbench/styles/workspace-picker.css:1 | 160 | .ovg-picker-pop | no TSX user found (dead CSS?) |
| fe/layer-properties.css:6 | 850 | .ovg-styling-dock | #98 |
| ui/workbench/styles/qgis-workspace.css:141 | 900 | [data-inspector=float]/.qgis-table[data-table=float] | no TSX sets these attributes (dead CSS?) |
| ui/workbench.css:6 | 999 | .dockview-theme-ovg | base workbench layer |
| fe/collaboration/team-collaboration.css:1 | 1000 | .team-collaboration | #99 |
| fe/header.css:23, fe/compat/header.css:23 | 1000 | .ovg-mega-popup | public landing |
| ui/styles.css:27 / :28 / :34 | 1000 / 1001 / 1010 | .ovg-v2-backdrop / .ovg-v2-dialog / .ovg-v2-positioner | #47 |
| ui/workbench/styles/qgis-workspace.css:135 | 1000 | .dock-menu-pop | no TSX user found (dead CSS?) |
| fe/landing.css:6, fe/compat/landing.css:6 | 1200 | .landing-skip | skip link (public) |
| ui/workbench/styles/qgis-theme.css:179 | 1200 | .qgis-studio .ovg-map-menu | #111, S |
| ui/workbench/styles/qgis-workspace.css:207 | 1200 | .ovg-layer-quick | #112, S |
| fe/ai-copilot/first-party.css:1 | 1300 | .ovg-ai-copilot (inline host) | host only; the panel uses the token |
| ui/workbench/splitter.css:5 | 3000 | .ovg-split-ghost | transient |
| ui/workbench/styles/qgis-theme.css:288 | 3500 | .ovg-chat-bubble | chat |
| ui/workbench/styles/qgis-theme.css:502 | 3800 | .ovg-chat-root | #100 |
| ui/workbench/styles/qgis-theme.css:545 / :562 / :563 | 3900 / 6000! / 6000! | .ovg-danmaku / .ovg-danmaku / .ovg-burst | decor (#102) |
| ui/workbench/styles/qgis-theme.css:286 | 4000 | .ovg-cursor-chat | #101, S |
| ui/workbench/frame.css:3 | 4100 | .ovg-workbench-frame > .top.ovg-project-header | header above F by design; should be a token |
| ui/workbench/styles/adaptive-workbench.css:18 | 4100 | .ovg-adaptive-main>.top.ovg-project-header | same |
| ui/workbench/styles/header-status.css:1 | 4100 | .qgis-studio .top | same |
| fe/cartography/layout-designer.css:1 | 4200 | .layout-designer | #45 modal below the M band |
| ui/workbench/styles/qgis-theme.css:460 | 4200 | .ovg-reminder-toast | #105, S |
| ui/workbench/styles/adaptive-workbench.css:48 | 4201 | .ovg-adaptive-frame .ovg-activity-host | rail above F |
| ui/workbench/styles/adaptive-workbench.css:54 | 4300 | .ovg-rail-account .ovg-account-popover | #122, S |
| fe/project-open.css:1 | 4500 | .ovg-ws-shade | #44, #46 (modal below the M band) |
| ui/workbench/styles/qgis-theme.css:612 | 4600 | .qgis-opacity-pop | #116 |
| ui/workbench/styles/qgis-theme.css:203 | 5000 | .ovg-dialog-shade | #43 app.confirm (equals C, but literal) |
| fe/style.css:4 | 10000 | .ovg-skip-link | a11y skip link (acceptable) |
| ui/menubar/host-menu.css:3 / :27 | 10000 / 10001 | .core-ribbon-menu-fixed,.ovg-plugin-submenu / .ovg-plugin-submenu | #118, #119, S (above confirm) |
| ui/workbench/styles/qgis-workspace.css:74 | 20000 | .qgis-tool-drag-preview | transient |

Removed since BEFORE: `.ovg-ai-copilot [data-ai=panel]` 2147483000, `.qgis-studio .live-shade:not(.partner-docked)` 4800 and `.ovg-feature-dialog .live-shade` 4800. These now use tokens through window.css.

## 6. Native window.confirm / alert / prompt at HEAD (78 call sites; BEFORE 82)
Moved to uiConfirm in `24e3a012`: fe/AccountMenu.tsx (sign out everywhere), fe/StudioDockview.tsx (delete saved layout; replace server layout), fe/editing/AdvancedEditor.tsx (shared vertex/edge changeset).
- Web GIS shell: fe/LiveApp.tsx:650 (leave project, sync guard); fe/StudioDockview.tsx:153 (canReset, sync guard)
- Web connectors and pages: fe/features/collaboration/connectors/DataSources.tsx:78; fe/features/collaboration/connectors/Qgis.tsx:138, 146; fe/workbenches/features/offline/OfflineFieldPage.tsx:103, 254, 265, 323, 573, 583; fe/workbenches/features/platform/ExtensionWorkbenchPanel.tsx:50, 228, 260, 282
- Desktop CAD: fe/desktop/CadCanvasPanel.tsx:37, 40; fe/desktop/CadEnginePanel.tsx:43, 56, 61, 99, 104, 111, 181; fe/desktop/NativeCadBridgePanel.tsx:68, 71, 74, 78, 82, 83, 87, 91, 99, 104, 108, 111
- Desktop Studio: fe/desktop/DesktopEntry.tsx:155, 158, 178 (**prompt** "Tên dự án"), 267; fe/desktop/DesktopProject.tsx:193; fe/desktop/LocalAttributeTools.tsx:36; fe/desktop/LocalPluginPanel.tsx:42; fe/desktop/LocalWorkbench.tsx:118, 205, 411, 427, 518; fe/desktop/ManagedCandidateWorkbench.tsx:260, 293, 346, 355, 372, 379, 448, 497, 521, 534, 553; fe/desktop/RemoteCopcPanel.tsx:8; fe/desktop/RemoteTiffPanel.tsx:14; fe/desktop/UnifiedWorkbench.tsx:135, 150, 317, 332, 405, 412, 419, 420, 434, 441, 478
- Contested (no edits): fe/desktop/PhotoGcpEditor.tsx:33, 70, 174; fe/desktop/PhotoModelPanel.tsx:86; fe/desktop/PhotoProductsPanel.tsx:54; fe/desktop/ProcessingPanel.tsx:151
- No `window.alert` call remains. fe/ui-dialog.tsx:6 only mentions the names in a comment.

## 7. Follow-up after this inventory (Wave 14, 2026-12-07)

The matrix above was taken at `93abda1c`. These commits close the remaining items:

| Item | Fix | Commit |
|---|---|---|
| S tier (9): context menus, map menu, quick style, ribbon/plugin menus, account popovers, cursor chat, reminder toast | `z-index:var(--ovg-z-popover)`; project-open shade `--ovg-z-modal` | `f907438d` |
| P tier (10): `<details>` popovers | `data-surface="popover"`; one listener closes on outside pointer / Escape, focus back to summary; ui-react test | `f907438d` |
| #46 ProjectOpenDialog | registered `app.project-open` modal | `2e86bc83` |
| #113 / #116 themes and opacity popovers | Escape + outside click, popover band | `2e86bc83` |
| Layout Designer (z 4200) | modal band | `2e86bc83` |
| #99 Team collaboration | modeless surface `collab.team` (stacking, Escape when focused, focus return); mention picker is a popover | `dd9ac73f` |
| #47 ui-react `Dialog` | kept (demo/tests use it); modal band | `dd9ac73f` |
| #60 CAD engine editor | registered `cad.engine-editor` modal while open | `94047507` |
| Popover inside a modeless window | Escape closes the popover first, not the window; ui-react test | `dd9ac73f` |

Documented exceptions (business reason, not forced into one window type):
- **#98 Styling dock**: a docked inspector beside the map while styling; contract `inspector` (Escape is not its key). Stacks just below floating windows.
- **#100 Map chat**: a side rail with its own open/close; stacks just below floating windows (`--ovg-z-floating` − 100/400).
- **#103 AI Copilot**: open state lives inside the first-party widget mount (`ai-copilot/first-party.js`); its panel already uses the floating band.
- **#60 CAD engine editor**: stays a native top-layer modal; it holds an engine command chain and the spec083 smoke drives the native dialog.
- **Native `confirm()` in synchronous guards** (`LiveApp.tsx` sync guard, `StudioDockview` `canReset`): cannot await a promise.

Still open: native `confirm()/prompt()` sites inside async handlers (convert to `uiConfirm`/`uiPrompt`); Photo* sites now that #218/#219 are merged.
