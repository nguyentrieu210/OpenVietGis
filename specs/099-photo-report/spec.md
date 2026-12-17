# SPEC 099 — Photogrammetry processing report (Desktop)
**Parent roadmap:** R008 Processing & Jobs, R009 Cartography & Output. Inherits SPEC 076 photogrammetry obligations.
**Status:** the ReportModel and the PDF renderer were merged in #201, with tests for SC-001 to SC-004. #248 (`f4b07bde`) removed `desktop_photo_report` and the preview panel, so nothing produces the report. Open work: [tasks.md](tasks.md). Inventory: [inventory.md](inventory.md).

## Goal
A Metashape-style processing report that a survey client or a Vietnamese authority can accept as evidence of accuracy: an A4 PDF in Vietnamese with selectable text, plus the same data as JSON for machines. Every number comes from a pipeline result. A stage that has not run reads "Chưa chạy"; a value the pipeline does not record reads "Chưa ghi nhận". Neither is ever a placeholder number.

## Workflows
1. In the Desktop Flycam panel the user picks a sparse model and, optionally, a GCP alignment, then opens "Báo cáo xử lý". The panel shows an HTML preview built from the ReportModel.
2. "Xuất báo cáo xử lý (PDF)" opens a native save dialog and writes the PDF. It never overwrites an existing file.
3. "Tải ReportModel JSON" downloads the exact model behind the preview and the PDF.

## Functional requirements
- **FR-001** `ReportModel` (`crates/ovg-processing/src/photogrammetry/report_model.rs`, schema `openvietgis.photo.report.v1`) is plain serde data. Every section is optional.
- **FR-002** Project summary: images total and aligned, images with EXIF GPS, flying altitude, mean GSD and coverage area. The last three need a qualified alignment; otherwise they are absent.
- **FR-003** Camera calibration from the original COLMAP `sparse/<n>/cameras.bin`: model, size, f/fx/fy, cx, cy, k1–k3, p1–p2 as the model defines them. σ stays empty until a bundle adjustment supplies it.
- **FR-004** Camera locations versus GNSS priors: per-camera error (estimated minus prior) and RMSE X/Y/XY. EXIF GPS is compared only when the alignment CRS is WGS 84 / UTM; Z is not compared because the EXIF height datum is unknown.
- **FR-005** GCP and checkpoint tables: target, σ, image count and role, rejected controls, checkpoint residuals and RMSE X/Y/Z/XY/total recomputed from recorded residuals, plus the receipt XY/Z RMSE and maximum 3D error.
- **FR-006** Tie points from `model-text/points3D.txt`: point count, observations, mean observations per point and per image, and the mean, RMS and maximum reprojection error recorded by COLMAP.
- **FR-007** Processing parameters that the jobs recorded (GCP thresholds and triangulation policy, dense grid) and timings (absent on main).
- **FR-008** CRS: EPSG code with name, and the declared vertical datum.
- **FR-009** Products with resolution and extent: dense cloud (local reconstruction frame, `epsg: null`), DSM and ortho preview from the `DenseReceipt` the user selected; it must belong to the selected alignment.
- **FR-010** Figures drawn in Rust: an image-overlap map (distinct images observing tie points per ground cell, with a colour scale, legend and camera centres); GCP locations with residual arrows; camera-location error arrows; DSM and ortho thumbnails when the product exists.
- **FR-011** PDF: A4 portrait, title page, table of contents with page numbers, sections in Metashape order, and page footers. Text is drawn in the embedded Noto Sans (SIL OFL 1.1) with a ToUnicode map, so it stays vector and selectable.
- **FR-012** Desktop IPC `desktop_photo_report(handle, id, sparse_id, alignment_id?, product_id?, pdf)` returns the ReportModel. With `pdf=true` it also renders the PDF and writes it through the native save dialog. It runs as a cancellable photo job and verifies the model hash and the receipts before reading.
- **FR-013** UI: the panel shows an HTML preview, a "Xuất báo cáo xử lý (PDF)" button and a JSON download, mounted next to the accuracy report.

## Sibling ownership (fields filled later)
| Field | Owner | On main today |
|---|---|---|
| `camera_locations` from XMP/RTK priors (with Z), `source` | 096-photo-georef | EXIF GPS, XY only |
| `control.control_residuals`, `control.control_rmse_m` | 096-photo-georef | `None` |
| `cameras[].params[].sigma`, `tie_points.bundle_rmse_px` | 096-photo-georef | `None` |
| `crs.geoid`, `timings` (job manifest stage times) | 096-photo-georef | `None` |
| `products[]` kinds `dtm`, `ortho`, `las` with `gsd_m`/`extent`; DSM/ortho thumbnails from final products | 097-photo-products | dense cloud, DSM, ortho preview |
| `mesh` (vertices, faces, texture size) | 098-photo-mesh | `None` |

## Success criteria
- **SC-001** Unit tests build a ReportModel from a synthetic COLMAP model (binary cameras, text points) and check calibration, tie-point and RMSE values against hand-computed values.
- **SC-002** A model with no alignment, products or mesh renders "Chưa chạy" for those sections, with no numeric placeholder.
- **SC-003** Text extracted from the PDF bytes (ToUnicode map plus content strings) contains the Vietnamese headings exactly, and every character used maps to a real glyph of the embedded font.
- **SC-004** The PDF has A4 pages, a TOC whose page numbers match the section pages, and a size limit.
- **SC-005** Targeted CI and the Desktop jobs are green on the Draft PR.

## Out of scope
Server/Web report endpoint; DOCX; error ellipses (no covariance yet); signing or stamping; producing the missing data itself (GNSS priors, control residuals, DTM, LAS, mesh); VN-2000 conversion of EXIF positions.

## After (inventory delta)
Calibration, tie points, camera-location errors (EXIF), overlap/GCP/camera figures, processing-report PDF and JSON: D → A. Processing parameters: B → A. Control residuals, timings and mesh remain D and are owned by the siblings above.
