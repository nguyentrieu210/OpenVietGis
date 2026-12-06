# 096 inventory — drone georeferencing on Desktop (code read at 275483d3f)

Grades: **A** works from the UI · **B** library + IPC, no UI · **C** library only · **D** missing.

| Capability | Grade | Evidence (code, not docs) |
|---|---|---|
| EXIF GPS lat/lon/alt per image | C | `photogrammetry/exif.rs`; IPC `desktop_photo_inspect` only returns a `gps_count`, UI shows "Ảnh có GPS x/y" |
| EXIF capture time (DateTimeOriginal, SubSec) | D | `exif.rs` reads Orientation and GPS IFD only |
| XMP `drone-dji:` (Rel/AbsAltitude, gimbal/flight YPR, RtkFlag, RtkStd*) | D | no XMP reader anywhere |
| Camera position priors with per-image accuracy | C | `bundle::Prior`, `gnss::associate` (nearest fix, no interpolation); nothing builds priors from photos |
| Camera reference table (positions, accuracy, RTK status) | D | `PhotoReferenceTable.tsx` is the GCP table, not cameras |
| GCP import: TSV paste / Mobile GeoJSON | A (UTM only) | `photoSurveyBook.ts` `readReferenceTable`, `readMobileSurveyBook`; `validPhotoFrame` accepts EPSG 326xx/327xx only |
| GCP import: CSV in VN-2000 zone / WGS 84 / UTM, ellipsoidal or orthometric | D | — |
| Place GCP marks on undistorted images | A | `PhotoGcpEditor.tsx` + `ImageMarker`, draft IPC `desktop_photo_gcp_draft`/`_save_gcp_draft` |
| Suggested mark positions projected from the model | D | — |
| Control / checkpoint role per GCP | A | draft `role`, `control_network::Role` |
| 7-parameter similarity to GCPs + checkpoint residuals | A (UTM, Linux model) | `control_network::align`, `flight::qualify_saved_model`, `desktop_photo_align`, `PhotoAccuracyReport.tsx` |
| Joint BA poses + points | C | `bundle::optimize` (block coordinate), `bundle::optimize_sparse` (LM + `schur.rs`), gauge = two fixed cameras |
| BA with intrinsics (f, cx, cy, k1-k3, p1-p2) | D | `colmap_model.rs` rejects distortion models; `ortho::Camera` is pinhole |
| BA weighted by control GCPs and camera priors | C (priors only) | `bundle::Pose.prior`; GCPs are never BA observations |
| Sparse Schur with intrinsics blocks | D | `schur.rs` supports 6x6 camera blocks only |
| Reprojection RMSE, control RMSE, X/Y/Z split | D | only checkpoint XY/Z RMSE and per-check 3D residual |
| Cancellable, bounded "Tối ưu camera" job writing an updated model | D | — |
| Tie points / tracks from COLMAP text | D | `colmap_model::parse` skips the 2D-3D observation line and `points3D.txt` |
| Output CRS UTM | A | GCP EPSG drives products (`DenseReceipt.epsg`) |
| Output CRS VN-2000 zone | C | `survey_crs::project` behind a qualified `Datum3d`; no IPC |
| Ellipsoidal / orthometric heights with user geoid grid | C | `vertical_grid.rs` interpolation; no grid file reader, no IPC |
| Horizontal + vertical datum in job manifest | B (label only) | `AlignmentReceipt.vertical_datum` free text |
| RTKLIB `.pos` import | C (ECEF + week/TOW only) | `gnss_ppk::read`; LLH and calendar time rejected |
| PPK matching to camera events / photo time with offset | C (nearest only) | `gnss::associate`; no interpolation, no MRK, no photo time |

Reconstruction itself: COLMAP on Linux (`desktop_photo_sparse`), prepared-model import on Windows (`desktop_photo_import_sparse`); Windows CPU engine arrives with PR #186. Georeferencing must therefore work on `model-text/{cameras,images,points3D}.txt` of either engine.

## After (branch `feat/096-photo-georef`)

Grades use the same scale. "A" means reachable from the Desktop UI and covered by synthetic-truth tests in CI; nothing below is field-tested on a real flight yet.

| Capability | Before → after | Where |
|---|---|---|
| EXIF GPS, capture time, XMP `drone-dji` | C/D/D → A | `exif.rs`, `xmp.rs`; `georef_io::camera_refs`; IPC `desktop_photo_georef_cameras`; camera table in `photo/PhotoGeorefPanel.tsx` |
| Camera priors with per-image accuracy (RTK fixed/float, GNSS, PPK) | C → A | `xmp::prior`, `georef_io::metadata_priors`, `ppk.rs`; weighted in `camera_opt::optimize` |
| GCP tables in VN-2000 zones / WGS 84 / UTM, ellipsoidal or orthometric | D → A | `photoSurveyBook.ts` (tab/comma/semicolon, geographic), height kind in the panel, `geodesy.rs` |
| Suggested mark positions | D → A | `georef::suggest`/`model_alignment`, IPC `desktop_photo_georef_suggest`, ghost marks in `PhotoGcpEditor.tsx` |
| Joint BA: poses, points, intrinsics (f, cx, cy, k1-k3, p1-p2), control GCPs, camera priors | C/D → A | `camera_opt.rs` (LM, Schur complement, block-Jacobi PCG, Huber), `georef::run` |
| Reprojection, control and check RMSE X/Y/Z, per-GCP residuals | D → A | `georef::Report` → `photogrammetry-optimized/<job>/report.json` |
| Cancellable bounded "Tối ưu camera" job writing an updated model | D → A | IPC `desktop_photo_georef_optimize`/`_cancel`/`_list`; `model-text/*.txt` in local ENU + `georef.json` |
| Output CRS VN-2000 / UTM, heights via user GTX geoid | C → A (job + manifest) | `georef::Manifest`; products must convert with `Frame::from_local` (SPEC 097) |
| RTKLIB `.pos` (ECEF or LLH, week/TOW or calendar GPST) | C → A | `gnss_ppk::read`, `calendar_time` |
| PPK: MRK events by capture order with antenna offset, or photo time + offset; interpolation | C → A | `ppk::camera_priors`, IPC `desktop_photo_georef_ppk` |

Legacy GCP JSON export / `desktop_photo_align` stays UTM-only and unchanged.
