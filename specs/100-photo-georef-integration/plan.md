# SPEC 100 slice 2 plan: products from a "Tối ưu camera" run

Spec: [spec.md](spec.md) FR-010–FR-012, SC-004. Slice 1 (report) is PR #209.

## Findings that shape the plan
- The dense cloud in `photogrammetry-dense/<id>/worker/dense/fused.ply` is computed from the original sparse cameras, as `dense/images` + `dense/sparse/*.bin` (undistorted PINHOLE). Converting that cloud with `Frame::from_local` would carry the unadjusted geometry into products. Dense must run on the optimized cameras.
- The optimized model (`photogrammetry-optimized/<run>/model-text`) refines cameras of those undistorted images. A run without free distortion is PINHOLE, so the existing undistorted images are reused and only `dense/sparse` changes. With free k/p the images must be undistorted again with the residual distortion (COLMAP `image_undistorter` in the qualified CUDA image).
- Products apply a similarity `Alignment` in `cloud_dsm`, `tiled_surface`, `products` (LAS) and, through `colmap_model::align`, in ortho rendering. ENU to a map projection is not a similarity: on a 4 km block the tangent plane and the ellipsoid already differ by about 0.6 m.
- Float32 PLY cannot hold projected coordinates (≈ 0.25 m spacing at 2 300 000 m). Points stored relative to a whole-metre origin keep 1 mm spacing up to 8 192 m.

## Steps
| Step | What | Validation |
|---|---|---|
| 2a | `frame_cloud::to_product_crs`: ENU cloud to the product CRS point by point (f64 `from_local`, geoid grid), written relative to a whole-metre origin with a translation-only `Alignment`. DSM, DTM, LAS and contours then read it unchanged. | Unit tests: ≤ 1 mm against `from_local` on a 4 km block, orthometric through a grid, extent limit (SC-004). |
| 2b | `colmap_bin::text_to_binary` writes the run's text model as the binary `dense/sparse` the worker reads. PINHOLE only: a run with freed distortion is refused (`Model(Distortion)`); re-undistortion is a later step. `flight::reconstruct_dense_optimized` copies the flight's undistorted images, runs the qualified CUDA dense job, rechecks the inputs, and converts the cloud with 2a. | Unit tests: exact COLMAP binary bytes, distortion and inconsistent-track refusal. The dense job itself runs only on the qualified Linux CUDA provider. |
| 2c-1 | Ortho from an optimized run. `ortho::Ground` maps each grid cell back to ENU with `Frame::to_local`, then into the ENU cameras. This applies to the preview renderer and to the production mosaic. `footprint_in` bounds such a camera on the grid. (#214) | Unit tests: a synthetic camera over a known DSM reprojects to ≤ 0.1 px, through both renderers. |
| 2c-2 | The optimized dense job also builds its DSM and ortho preview. It is reachable through `desktop_photo_dense` with `optimized_id`. `DenseReceipt` records `optimized_id`, the `georef.json` SHA-256 and `cloud_offset`. Products, the DTM export and the cloud preview read the product-CRS cloud. `products.json` records the run. These land together because products accept a dense receipt only after its preview is published. | Compile and existing tests in CI. The CUDA dense job runs only on the qualified Linux provider. |
| 2d | Desktop UI: choose "Kết quả tối ưu camera" as the dense source. Products and the report show the run, the output EPSG, the height kind and the geoid. The report accepts a product made from the chosen run (FR-001, FR-013). | Vitest (`georef-source.test.ts`) and the Desktop CI jobs. |

Each step is its own PR, and 2c is two. 2b and 2c depend on 2a. 2c-2 depends on 2b and 2c-1, and 2d depends on 2c-2.
