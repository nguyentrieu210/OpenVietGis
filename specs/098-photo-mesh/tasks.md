# Tasks: SPEC 098 — Flycam 3D model

**Input**: [spec.md](spec.md). Gaps re-checked on 2026-12-17 against OpenVietGis `main` at `a1466a6b`
and OpenViet-Framework `main` at `f54fefb`.

**Tests**: SC-001 to SC-006 are met by library tests. Each task below names the test it adds.

**Host**: the OpenViet-Framework Flycam desktop. See [096 tasks.md, "Host after #248"](../096-photo-georef/tasks.md#host-after-248) for the sparse root, run folders, boundaries, build layout, Python-check rule and Framework gate.

**Format**: each task is one line with these parts, in order:

- the T id;
- optional tags: `[P]` means the task shares no files and can run in parallel; `[W#]` is the spec workflow;
- the FR/SC ids;
- a description;
- the exact paths, in backticks;
- `| check:`.

## Checked state

Present and tested in `crates/ovg-processing/src/photogrammetry/`. Rust Platform CI passed at `42d8cb20`, and no code changed after that.

| Requirement | Code | Tests |
|---|---|---|
| FR-001 (height field only), FR-002 | `model3d::height_field`, `fill_holes` | `fills_small_interior_holes_only` (SC-001) |
| FR-003 | `mesh_decimate.rs` | `reaches_target_keeps_boundary_and_orientation` (SC-002) |
| FR-004, FR-005 | `model_texture.rs` | `bakes_source_colours_and_rejects_occluded_view` (SC-003) |
| FR-006 to FR-009 | `model_export.rs` | `model_glb_and_scene_are_valid` (SC-004), `obj_mtl_and_prj_are_consistent` (SC-005), `tileset_has_lod_regions_and_enu_root` (SC-006) |
| FR-011 | `model3d::Receipt` | `builds_reopens_decimates_and_exports_a_package` |

Missing:

- **FR-001, input verification.** `photo_workspace::model_source` checked three things: the DSM digest, that the alignment, GCP and sparse model agree, and that the GCP transform was qualified. #248 deleted it, so `model3d::build` has no caller.
- **FR-012, host bounds.** These were: at most 4 models (`MAX_MODELS`), one job at a time, cancel when the project closes, and no paths from the WebView. They were host code and were deleted. Staging plus rename is still in the library (`model3d.rs` lines 1–5).
- **FR-010.** The Cesium panel (`PhotoModelPanel.tsx`) was deleted. Framework has no textured-mesh view:
  - Flycam `Results.tsx` draws points and cameras on a 2D canvas.
  - GIS `cloudMesh.ts` `glb()` reads POSITION only.
  - Framework has no Cesium dependency.
- **Workflows 1, 2 and 4** have no entry point. Framework Flycam builds an untextured `mesh::terrain` in `tools/flycam/src/main.rs`, plus an OBJ draped with the ortho. It has none of the following: QEM target, multi-view bake, GLB, 3D Tiles or receipt.

Dropped after checking:

- **SC-007 (Desktop type-check).** The Desktop host was removed. Its replacement is the Framework checks below.
- **Web hook.** The spec puts the textured-GLB validator in `tilesets_codec.rs` and publishing out of scope.
- **The 3D Tiles WGS 84 limit for heights.** The spec already states this limit.

## Phase 1: Library (OpenVietGis)

- [ ] T001 FR-001 FR-010 FR-011 FR-012 Add the model job as `model_job.rs` on `run_store`, ported from the deleted `photo_model.rs` and `photo_workspace::model_source`. Its source is a completed products run. The job reads `DSM.tif` only once its SHA-256 matches `products.json`. It reopens the run's alignment (097 T001) and gets the cameras through `model3d::cameras`. A run made from a "Tối ưu camera" run is refused with `PHOTO_MODEL_REQUIRES_GCP_ALIGNMENT` (SPEC 100 FR-011), and a mismatch with `PHOTO_MODEL_MISMATCH`. Provide `build`; `decimate`, which writes a new id and leaves the original unchanged; `open`; `scene`; `export`, which uses `copy_package` into a fresh folder; and `delete`. Allow at most 4 models (`PHOTO_MODEL_LIMIT`) and a 3 GiB working set. In the spec, reword the source in FR-001 from the removed dense job's `dem.raw` to the products run's verified `DSM.tif`, and the view in FR-010 from the removed Desktop's Cesium panel to the Flycam textured view of T002. Tests on a synthetic products run: `build` publishes a receipt; an altered `DSM.tif` gives `PHOTO_MODEL_MISMATCH` and publishes nothing; a 5th model is refused; `decimate` leaves the source receipt byte-identical `crates/ovg-processing/src/photogrammetry/model_job.rs` `crates/ovg-processing/src/photogrammetry.rs` `specs/098-photo-mesh/spec.md` | check: `cargo test -p ovg-processing --lib photogrammetry::model_job`

## Phase 2: Flycam desktop (OpenViet-Framework)

- [ ] T002 [P] [W3] FR-010 Add a textured model view with no new dependency. Parse the scene GLB as strictly as `cloudMesh.ts` does: one mesh with POSITION, TEXCOORD_0 and indices; one embedded `image/jpeg`; no external URI; accessors inside the buffer; at most 400k triangles and a 4096 px texture. Draw it in WebGL2 with orbit and zoom, and show the EPSG, the origin (lon/lat/height) and the ENU axes. The owner must sign off only if a globe is required. Framework anchor: 030 FR-007 `OpenViet-Framework:apps/web/src/flycam/glb.ts` `OpenViet-Framework:apps/web/src/flycam/ModelView.tsx` `OpenViet-Framework:apps/web/tests/gis-flycam.test.mjs` | check: `node --test apps/web/tests/gis-flycam.test.mjs` (a GLB built in the test is accepted; an external URI, an accessor past the buffer, a PNG texture and 400 001 triangles are refused)
- [ ] T003 [W1] [W2] [W4] FR-003 FR-004 FR-011 FR-012 Add "Dựng mô hình 3D" with the kernel commands `model-build`, `model-decimate`, `model-scene`, `model-export` and `model-delete`. The user picks a products run, a face preset (Thấp 200k, Trung bình 1M, Cao 3M) or a custom count from 1k to 4M, and a 4096 or 8192 atlas. The job shows progress and can be cancelled; closing the project also cancels it. The model list shows triangles, vertices, atlas size and mm/px. "Giảm số mặt" makes a new version, and "Xem 3D" opens T002. "Xuất mô hình" uses a folder dialog and writes a fresh `OpenVietGIS-model-<id>/`. Framework anchor: 030 FR-006, FR-007, FR-008, FR-017 `OpenViet-Framework:tools/flycam/src/main.rs` `OpenViet-Framework:tools/flycam/flight.py` `OpenViet-Framework:tools/flycam/desktop/main.cjs` `OpenViet-Framework:tools/flycam/desktop/preload.cjs` `OpenViet-Framework:apps/web/src/flycam/desktop.ts` `OpenViet-Framework:apps/web/src/flycam/Model3d.tsx` `OpenViet-Framework:apps/web/src/flycam/HostedFlycam.tsx` `OpenViet-Framework:apps/web/tests/gis-flycam.test.mjs` `OpenViet-Framework:e2e/flycam.desktop.mjs` | check: `cargo test --manifest-path tools/flycam/Cargo.toml` (a synthetic products run gives a model; decimating to 1000 faces gives a new id; the export folder holds `model.obj/.mtl/.jpg`, `model.glb`, `model.json`, `model.prj` and `tileset/tileset.json`; export into a non-empty folder is refused); `node --test apps/web/tests/gis-flycam.test.mjs`; `node scripts/verify-flycam.mjs` where the Python env exists

## Dependencies

T001 needs 097 T001 and 097 T002. T002 depends on nothing and can run in parallel. T003 needs T001, T002 and 097 T005.
