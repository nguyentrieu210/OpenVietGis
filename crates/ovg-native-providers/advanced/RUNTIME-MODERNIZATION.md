# Runtime modernization — SPEC 084/085 Part C

Source integration, not hardware or production qualification.

- Desktop default analytics is DataFusion / GeoDataFusion; the old DuckDB
  execution code, build features and direct dependencies are removed.
- Desktop local tiles use the direct MLT path from the shared clipped feature
  records when linked. MVT is retained as an explicit interchange and
  older-host codec, not an intermediate MLT format.
- Desktop built-in workspace inspection: `native-sandbox` is a default feature.
  The existing consent, catalog and revision checks precede both commands in a
  bundled, import-free Wasmtime guest. Workspace summary passes typed-layer flags
  and schema inspection passes optional field counts. Layer IDs and names stay
  on the host. Each invocation has its own memory and fuel limits. External
  marketplace plugins do not yet execute in Wasmtime.
- `native-vello`: existing DXF preview authority provides a bounded, read-only
  outline frame via wgpu/Vello. No persisted CAD geometry is rounded or rewritten.
  The interactive editing renderer is unchanged.
- `native-cubecl` with `native-ogr`: native GeoTIFF sample reading also computes
  display samples on CubeCL/WGPU; raw values and georeferencing remain unchanged.
- `VITE_OVG_NATIVE_WEBGPU=1` packages the pinned MapLibre Native FFI WebGPU WASM.
  The Desktop Workbench presents authorized local MLT vector layers on its
  map canvas and picks features by stable ID. It shares the revision-scoped
  tile scheduler, camera, feature reader and edit state with MapLibre GL JS.
  The compatible renderer supplies raster and MVT views and resumes the
  viewport on unsupported bounds, GPU loss or a failed native surface.
  With this variable set, `pnpm build:desktop` applies the Tauri isolation
  profile via cargo-tauri 2.4 or later. Keep the isolation headers scoped to
  this profile and the Vite lab.
- Linux COLMAP sparse: `OVG_PHOTO_SPARSE_DEVICE=cuda` selects the existing
  digest-pinned rootless CDI runner for CUDA feature extraction/matching and
  sparse mapping; the host must provide the existing approved CUDA image,
  GPU allocation, resource limits and CPU preparation pack. Dense reconstruction
  already uses that runner. Windows and other platform migration remains open.
- Rauthy: see `infra/dev/RAUTHY.md`. The opt-in `pnpm dev:identity:rauthy` command starts the
  service and the canonical OIDC flow accepts an exact trailing-slash issuer.
  The actual identity data/account migration and live cutover are separate.

Cargo and pnpm lockfiles are pinned. No full GPU, packaged Desktop, external
plugin, OIDC account migration or cross-platform acceptance was run for this
source-integration batch. Do not label these paths release-qualified.
