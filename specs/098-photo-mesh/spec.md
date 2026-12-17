# SPEC 098 — Flycam 3D model: Build Mesh, Build Texture, Export, View (Desktop)
**Status:** the library was merged in #200, with tests for SC-001 to SC-006. #248 (`f4b07bde`) removed the Desktop IPC and the Cesium panel. As a result, no workflow is reachable, and SC-007's Desktop type-check no longer applies. Open work: [tasks.md](tasks.md). Inventory before/after: [inventory.md](inventory.md).
**Inherits:** SPEC 084 (one frontend, two hosts) and SPEC 085 (Rust-native core). Coordinates with 094 (3D viewer), 096 (georef), 097 (DSM/ortho/LAS products), 099 (PDF report).

## Goal
A Desktop user who already has a verified dense product (fused cloud + DSM + qualified GCP alignment) produces a textured 3D model the way Agisoft Metashape does: Build Mesh → Build Texture → Export → view it in 3D. Every step is bounded (memory, triangles, bytes), cancellable and writes into a fresh directory that is published only after it is complete.

## Workflows
1. **Build model.** Products section → choose a dense product → choose a face-count preset (Thấp 200k · Trung bình 1M · Cao 3M) or a custom target, an atlas size (4096 or 8192), then *Dựng mô hình 3D*. Progress and cancel are visible. The result is listed with triangles, vertices, atlas size and texture resolution (mm/px).
2. **Decimate in place.** For a listed model, enter a smaller face count → a new model version is produced from the same mesh and texture (the original stays unchanged).
3. **View.** *Xem 3D* opens the textured model in the Desktop Cesium panel at its georeferenced location (offline globe, no network).
4. **Export.** *Xuất mô hình* → native folder picker → a fresh `OpenVietGIS-model-<id>/` folder with OBJ+MTL+JPG, GLB, georeference sidecars and a 3D Tiles tileset.
5. **Web.** The tileset is structurally ready for the Web 3D Tiles route; publishing it to a project belongs to SPEC 097 (hook documented in inventory.md).

## Functional requirements
- **FR-001 Height-field mesh.** Build the surface from the verified DSM (`dem.raw`, checked against `dsm_sha256`) on the product grid in the product's projected CRS. Vertical walls between neighbouring cells are kept (no artificial gaps at building edges).
- **FR-002 Small-hole closing.** Interior nodata holes up to a bounded area (default 4096 cells) are filled before meshing; holes touching the DSM border or larger than the bound stay open. The number of filled cells is reported.
- **FR-003 Face target.** The mesh is reduced to the requested face count by quadric-error edge collapse that never moves open-boundary vertices and refuses collapses that flip or pinch faces. Input grids larger than 2M vertices are block-averaged first. Targets are bounded to 1 000 … 4 000 000 faces.
- **FR-004 Texture atlas.** Orthophoto (planar) UV mapping; atlas long side 4096 or 8192 px; texture resolution in mm/px is derived and stored.
- **FR-005 Texture bake.** Colours come from the aligned undistorted source images. Per face, the best views are chosen by viewing angle and image resolution; a depth buffer rendered from the mesh rejects occluded samples; up to 4 views are blended with resolution-and-angle weights. Uncovered texels are filled by push-pull inpainting and counted.
- **FR-006 OBJ export.** `model.obj` + `model.mtl` + `model.jpg`, local coordinates relative to a documented offset, Z up, `vt` in OBJ convention.
- **FR-007 GLB export.** `model.glb` with the JPEG atlas embedded, unlit material, projected origin and EPSG in node extras.
- **FR-008 Georeference sidecars.** `model.json` (EPSG, vertical datum, offset, axes, units, counts, texture resolution) and `model.prj` (WKT) for WGS 84 / UTM.
- **FR-009 3D Tiles.** `tileset/tileset.json` (3D Tiles 1.1, glTF content, `REPLACE` refinement, `region` bounding volumes, ENU root transform at the model origin) with a quadtree LOD: leaves hold the full-resolution mesh, parents hold decimated meshes with downsampled textures; ≤ 85 tiles, depth ≤ 3.
- **FR-010 Desktop view.** A bounded scene (≤ 400k triangles, ≤ 4096 px texture) is served through IPC and rendered as a textured glTF in Cesium with an east-north-up placement.
- **FR-011 Quality receipt.** `receipt.json` records triangles, vertices, target, atlas size, mm/px, texel coverage, holes filled, decimation error, views used, tile count and the SHA-256 and size of every file, for the report (SPEC 099).
- **FR-012 Safety.** The WebView cannot pass paths; output goes to a fresh staging directory that is renamed only after success; at most 4 models per project; cancel or closing the project stops the job and leaves nothing published.

## Success criteria
- **SC-001** Unit tests build a height-field mesh, fill a small hole and keep a border hole open.
- **SC-002** Decimation reaches the target within 5 %, preserves the open boundary and produces no flipped faces on a test surface.
- **SC-003** A synthetic two-camera scene bakes a texture whose colours match the source images; an occluder hides the occluded view.
- **SC-004** The GLB passes structural validation in tests: chunk alignment, buffer views inside the buffer, accessor counts and POSITION min/max equal to the data, embedded JPEG decodable.
- **SC-005** OBJ/MTL files reference each other and the JPEG; every face index is in range; the offset in `model.json` reproduces projected coordinates.
- **SC-006** `tileset.json` validates: child geometric error ≤ parent, child region inside parent, every content URI exists and is a valid GLB, root transform equals the ENU frame of the origin.
- **SC-007** CI (targeted-development Rust and Web jobs) is green; the Desktop type-checks with the new panel.

## Out of scope (this spec)
- Arbitrary (non-height-field) surfaces from the fused cloud or depth maps (TSDF/Poisson libraries exist; no qualified engine on Desktop yet).
- Non-UTM CRS (VN-2000) placement in 3D Tiles; datums other than declared heights.
- Per-tile texture re-baking above the model atlas resolution; Draco/KTX2 compression; b3dm.
- Publishing to the Web project (SPEC 097) and accepting textured GLB in the Web tileset validator.

## Design notes (as built)
- **Library** (`crates/ovg-processing/src/photogrammetry/`): `mesh_decimate` (QEM), `model_texture` (planar mapping + bake), `model_export` (OBJ, GLB, ENU frame, scene, 3D Tiles), `model3d` (hole fill, height field, build, decimate, package, receipt, reopen, copy).
- **Desktop IPC** (`apps/desktop/src-tauri/src/processing/photo_model.rs`): `desktop_photo_model_{build,decimate,status,cancel,scene,export,delete}`, `desktop_photo_models`. Inputs are re-verified by `photo_workspace::model_source` (DSM digest, alignment/GCP/sparse model consistency, qualified GCP transform, undistorted cameras).
- **Storage:** `photogrammetry-models/<job id>/` holds the export files, the private `mesh.bin` (input of decimate in place) and `receipt.json`, written last; a staging `.model-*` directory is renamed only on success.
- **Budgets:** one model job at a time; 3 GiB working set per job, checked before allocation; decoded source images ≤ 80 MP each; scene GLB ≤ 128 MiB; tileset leaves ≤ 100k triangles, parents with 1024 px textures.
- **Frames:** OBJ is local east/north/up metres plus `model.json.offset`; GLB is glTF Y-up of the same frame; the scene and tiles are ENU at the model origin (lon/lat/height in the receipt); tiles are produced only for WGS 84 / UTM with ellipsoidal heights.
- **Viewer:** Cesium `Model.fromGltfAsync` with the GLB bytes (the Desktop CSP blocks `blob:` fetches), `upAxis` Y and `forwardAxis` X, placed with `eastNorthUpToFixedFrame` at the anchor, offline globe.
