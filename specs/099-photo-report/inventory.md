# SPEC 099 inventory — processing report building blocks (main @ 275483d3f)

Grades: **A** works from the UI · **B** library + IPC, no UI · **C** library only · **D** missing.

| Capability | Where | Grade | Note |
|---|---|---|---|
| Checkpoint accuracy dialog (XY/Z RMSE, max 3D, per-point ΔE/ΔN/ΔZ, run comparison, JSON) | `apps/frontend/src/desktop/PhotoAccuracyReport.tsx` | A | Reads `AlignmentReceipt`; JSON only, no PDF. |
| GCP/checkpoint book import (TSV, Mobile GeoJSON) | `apps/frontend/src/desktop/photoSurveyBook.ts` | A | Feeds the GCP editor, not a report. |
| SPEC 076 survey thresholds (`survey_failures`) | `crates/ovg-processing/src/photogrammetry/quality.rs` | C | No caller; needs GSD, seam and colour metrics that no job records yet. |
| `checkpoint.rs` | `crates/ovg-processing/src/photogrammetry/checkpoint.rs` | C | Ortho **tile restart journal** used by `pipeline.rs`; not survey checkpoints and not a report source. |
| `manifest.rs` | `crates/ovg-processing/src/photogrammetry/manifest.rs` | C | In-memory artifact revision store; no job metadata (no timings, CRS or parameters). |
| Survey checkpoint residuals | `control_network::Report.checkpoint_residuals` → `AlignmentReceipt` | A | Older receipts may omit them. |
| GCP **control** residuals / control RMSE | `control_network.rs` | D | Only fitted IDs and rejected IDs are kept. |
| Images total / aligned | `SparseReceipt` | A | |
| Camera calibration (f, cx, cy, k1–k3, p1–p2) | `sparse/<n>/cameras.bin` on disk | D | `colmap_model` parses only the undistorted PINHOLE text model. No σ (COLMAP gives no covariance). |
| Tie points (count, reprojection error, track length) | `model-text/points3D.txt` on disk | D | Hashed into `model_sha256`, never parsed. |
| EXIF GPS | `exif.rs`, `desktop_photo_inspect` | A (count only) | Positions never compared with solved cameras. |
| Camera location error vs GNSS | — | D | |
| Flying altitude, GSD, coverage area | — | D | Dense grid GSD is user input, not measured. |
| CRS (EPSG) and vertical datum | `AlignmentReceipt`, `DenseReceipt` | A | Datum is declared text, not a qualified operation. |
| Products (dense cloud, DSM, ortho preview) with grid GSD/size | `desktop_photo_products`, `DenseReceipt` | A (partial) | UI lists EPSG and point count; GSD and extent unused. DTM/3D Tiles only as export. |
| Ortho overview image | `preview::read`, `desktop_photo_overview` | A | Map view only. |
| DSM raster | `photogrammetry-dense/<id>/dem.raw` | A (3D view) | No thumbnail. |
| Processing parameters | `gcp.json` thresholds, `DenseGrid`, `qualify_gcp` policy | B | Stored, not reported. |
| Processing timings | — | D | No stage records times. |
| Overlap / camera-location / GCP figures | — | D | |
| Desktop PDF writer | `apps/desktop/src-tauri/src/processing/layout_pdf.rs` | A | One A4 page holding one JPEG; no text or fonts. |
| Server PDF writers | `apps/api-rust/src/cartography/renderer.rs` (raster PDF), `house_numbering/file_codec/packet_pdf.rs` | A (server) | `packet_pdf` uses pdf-writer 0.14 and embeds Noto Sans (OFL) as a CID font with ToUnicode: selectable Vietnamese text. Not used on Desktop. |
| Processing report PDF / ReportModel JSON | — | D | |

After SPEC 099: see the table at the end of `spec.md`.
