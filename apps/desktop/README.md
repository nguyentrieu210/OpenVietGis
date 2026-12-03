# OpenVietGIS Studio
Standalone desktop host under SPEC 074, with the existing web-next Vite/React application as the sole frontend build source. The desktop entry is an additive local workspace panel and empty MapLibre map, not full shared GIS workbench parity. Web entry and HTTP transport are unchanged when VITE_OVG_DESKTOP is unset.

Build from repository root with the project Node/pnpm versions:
- pnpm install --frozen-lockfile
- Set VITE_OVG_DESKTOP=1 in your shell, then pnpm --filter @openvietgis/web-next build
- `cargo run --locked --manifest-path infra/desktop/tooling/Cargo.toml -- generate-icons "$PWD"`
- cargo generate-lockfile --manifest-path apps/desktop/src-tauri/Cargo.toml
- cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml
- cargo run --locked --manifest-path apps/desktop/src-tauri/Cargo.toml

Tauri runtime/toolchain resolution and lockfile still exploratory until W0 qualification. The shared engine and LocalStore use one exact 073 git revision (2acf58d897bb093966f18639d087ef904a72a720) from the earlier SPEC 073 candidate. PR 103 has since merged; the native dependency graph still needs convergence and qualification. Check the actual Cargo.toml pins rather than treating the historical revision above as current. See [Downloads](../../docs/DOWNLOADS.md) for platform build status.

The host creates its own app-local standalone projects, using UUID-based directories and real GeoPackage store; no arbitrary path, Cloud credentials, managed data, shell or network API. Create/open/close and native CRS jobs are typed IPC. W1 data plane is fail-closed pending W2 real tile provider. No remote access, installer, arbitrary local file import, protected sync, full rendering or performance claims. Do not use with real protected data. No release until platform and security qualification.

## Windows GeoTIFF GPU smoke test

Run this from the repository root after preparing the frontend and icons as above. The test needs Windows x64 and a WGPU hardware adapter. The conda-forge `libgdal-core` Windows SDK provides matching GDAL/PROJ headers, libraries and data in a local test prefix. The `gdal_i.lib` alias is for the pinned `gdal-sys` build script.

```powershell
$qa = Join-Path ([System.IO.Path]::GetTempPath()) 'ovg-geotiff-qa'
$prefix = Join-Path $qa 'gdal310'
micromamba create -p $prefix --override-channels -c conda-forge 'libgdal-core=3.10.3=h6e9dab2_27'
$env:GDAL_HOME = Join-Path $prefix 'Library'
$env:GDAL_LIB_DIR = Join-Path $env:GDAL_HOME 'lib'
$env:GDAL_INCLUDE_DIR = Join-Path $env:GDAL_HOME 'include'
$env:GDAL_VERSION = '3.10.3'
$env:GDAL_DATA = Join-Path $env:GDAL_HOME 'share/gdal'
$env:PROJ_DATA = Join-Path $env:GDAL_HOME 'share/proj'
$env:PROJ_NETWORK = 'OFF'
$env:PATH = (Join-Path $env:GDAL_HOME 'bin') + ';' + $env:PATH
Copy-Item (Join-Path $env:GDAL_LIB_DIR 'gdal.lib') (Join-Path $env:GDAL_LIB_DIR 'gdal_i.lib')
$asc = Join-Path $qa 'raster.asc'
$env:OVG_TEST_GEOTIFF = Join-Path $qa 'cubecl-qa.tif'
@'
ncols 4
nrows 4
xllcorner 106
yllcorner 10
cellsize 0.25
NODATA_value -9999
100 101 102 103
104 105 106 107
108 109 110 111
112 113 114 -9999
'@ | Set-Content -LiteralPath $asc -Encoding ascii
gdal_translate -q -a_srs EPSG:4326 $asc $env:OVG_TEST_GEOTIFF
cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --features native-vello,native-cubecl --bin openvietgis-desktop geotiff_preview_preserves_nodata_on_cubecl -- --ignored
```

The test exercises the Desktop raster preview after file selection. It requires `cubecl-wgpu`, checks the CRS and original values, and verifies the normalized output and NoData mask.
