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

Filled in when the branch is complete.
