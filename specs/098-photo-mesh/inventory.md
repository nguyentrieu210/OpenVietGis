# SPEC 098 inventory — UI → Tauri IPC → library → output

Grades: **A** works from the UI · **B** library and IPC, no UI · **C** library only · **D** missing.
Baseline: `origin/main` @ 275483d3f (code-read).

| Capability | Before | Evidence (before) |
|---|---|---|
| Height-field mesh from DSM | C (A as a 50k-cell untextured preview) | `mesh::terrain`; `desktop_photo_terrain_scene` caps 50 000 cells, view only |
| Arbitrary mesh (TSDF / Poisson) | C | `tsdf*`, `flight::reconstruct_tsdf`, `poisson` (external exe), `cloud_normals`; no IPC |
| Face-count target / decimation | C (partial) | `mesh_simplify` clusters by cell size, aborts on any unsafe cell; `mesh_lod` ladders; no target |
| Close small holes | D | — |
| Texture atlas + bake with visibility | C | `texture_bake` (per-face charts, needs depth maps), `texture_visibility`, `texture_atlas` |
| Atlas size 4096 / 8192 | D | atlas and GLB capped at 32 MP |
| Multi-view colour blending | C | `texture_visibility::Sampler` |
| OBJ + MTL + JPG | D | no OBJ writer, no JPEG encoder in `ovg-processing` |
| GLB with embedded texture | C | `glb_export::encode_textured` / PNG atlas; untextured terrain GLB in export (B) |
| Georeference sidecar | C (partial) | GLB extras `projectedOrigin`; product `metadata.json` |
| 3D Tiles | A (untextured, one leaf, no LOD) | `desktop_photo_export_products(tiles=true)` → `tileset::terrain_leaf` |
| 3D Tiles LOD | C | `mesh_lod` independent ladders (Windows export only) |
| Desktop textured 3D view | D | `PhotoTerrainPanel` uses `parseStaticModel`, which rejects textures |
| Web view of model tileset | D | `tilesets_codec` accepts only untextured GLB (no `images`/`textures`), `region` volumes, ≤ 128 tiles |
| Mesh quality stats (tri/vert/mm per px) | D | — |

## After (this branch)

Grades are from code and unit tests (`photogrammetry::{mesh_decimate,model_texture,model_export,model3d}`); no real flight has been run through the new path yet.

| Capability | After | Evidence (after) |
|---|---|---|
| Height-field mesh from DSM | A | `model3d::height_field` on the verified `dem.raw` (any product grid ≤ 16M cells, block-averaged above 2M vertices); `desktop_photo_model_build` |
| Arbitrary mesh (TSDF / Poisson) | C | unchanged; out of scope (spec) |
| Face-count target / decimation | A | `mesh_decimate` (QEM, locked boundary, link + flip checks); presets 200k/1M/3M or 1k–4M; `desktop_photo_model_decimate` makes a new version |
| Close small holes | A | `model3d::fill_holes`: interior holes ≤ 4096 cells; border/large holes stay open; count in receipt |
| Texture atlas + bake with visibility | A | `model_texture::bake`: planar atlas, mesh depth buffer per view, top-4 views by angle × resolution |
| Atlas size 4096 / 8192 | A | UI select → `atlas_side`; `model.jpg` encoded by `jpeg-encoder` |
| Multi-view colour blending | A | weighted running mean (score²), one decoded image in memory at a time; push-pull fill |
| OBJ + MTL + JPG | A | `model_export::write_obj`; `desktop_photo_model_export` → `OpenVietGIS-model-<id>/` |
| GLB with embedded texture | A | `model.glb` (`KHR_materials_unlit`, JPEG in BIN); tests validate chunks, views, accessors, min/max, JPEG |
| Georeference sidecar | A | `model.json` (offset, EPSG, datum, axes, ENU origin, counts, mm/px) + `model.prj` (WGS 84 / UTM WKT) |
| 3D Tiles | A (WGS84 ellipsoidal heights only) | `tileset/tileset.json`: 1.1, glTF content, REPLACE, `region`, ENU root transform |
| 3D Tiles LOD | A | quadtree depth ≤ 3 (≤ 85 tiles); leaves full mesh, parents QEM-decimated + downsampled texture |
| Desktop textured 3D view | A | `desktop_photo_model_scene` (≤ 400k tris, ≤ 4096 px, SHA-256 header) → `PhotoModelPanel` Cesium `Model` |
| Web view of model tileset | D (hook) | see below |
| Mesh quality stats (tri/vert/mm per px) | A | `receipt.json` (triangles, vertices, mm/px, texel coverage, views used, holes, QEM error, file digests); UI table |

### Web hook (SPEC 097 owns publishing)
The exported `tileset/` already meets the Web tileset rules in `apps/api-rust/src/tilesets_codec.rs` (top-level `asset`/`geometricError`/`root`, `asset.version` 1.1, `region` volumes nested in the parent, `REPLACE`, ≤ 128 tiles, URIs `tiles/L<d>_<x>_<y>.glb`) except one: `validate_model_json` rejects `images`, `textures` and `extensionsUsed`. To show the textured model on Web: (1) admit exactly one embedded `image/jpeg` image, one texture/sampler and `KHR_materials_unlit` in that validator (size already bounded by `MAX_EXTRACTED_BYTES`); (2) have SPEC 097 upload `tileset/` to the project 3D tileset route, which `prepareCesiumTiles3d` already renders.
