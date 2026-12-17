# SPEC 091 — Wider vector file formats on Web and Desktop

**Status:** Web API integrated on `main`; not release-qualified. The Web UI is now OpenViet-Framework (PR #248) and does not reach the new formats yet ([tasks.md](tasks.md)). The Desktop part (workflows 3–4, FR-002, FR-007, SC-003) has no host since PR #248 and waits for an owner decision.

## Goal
Close the most visible file-format gaps against QGIS. One pure-Rust parser per format lives in
`crates/ovg-formats`; the Web API (`apps/api-rust`) and the Desktop host (`apps/desktop/src-tauri`)
both call it. No GDAL is required on either host for the formats below.

## Workflows
1. **Web import:** the user picks a file in the import panel. Shapefile ZIP and GeoPackage keep their
   current sandboxed inspection. KML, KMZ, CSV with a WKT column, FlatGeobuf and GeoParquet are
   converted to a WGS84 GeoJSON FeatureCollection inside the same resource-limited child process,
   then follow the existing GeoJSON inspection, review and confirm steps. A file that declares
   another CRS, a CRS without a recognised EPSG code, or no CRS, or holds records without a
   usable geometry, is refused with a clear message. KML and GeoParquet without a `crs` key are
   WGS 84 by specification. CSV has no CRS and the upload carries no CRS choice, so it is accepted
   only when every coordinate is a longitude/latitude. The conversion runs after the request's
   transaction ends; the asset is written in a re-authorized one.
2. **Web export:** whole layers export through the integration hub as FlatGeobuf (native EPSG)
   or GeoParquet (EPSG:4326, from 4326 or 3857 layers only);
   selected or in-view features export in the browser as KMZ (KML zipped as `doc.kml`).
3. **Desktop import:** "Nhập tệp" picks SHP (with sibling files), Shapefile ZIP, KML, KMZ, CSV,
   FlatGeobuf or GeoParquet, reads it with `ovg-formats`, transforms it to WGS84 with the portable
   CRS kernel (round-trip checked) and creates a new layer through the bulk-import path. A file
   without a CRS (CSV, SHP without `.prj`) needs an explicit EPSG; a conflicting choice is refused.
4. **Desktop export:** a layer exports to CSV (WKT), KML, KMZ, Shapefile ZIP, FlatGeobuf, GeoParquet
   or DXF (R2010 template shared with the Web CAD writer, projected CRS only) in a chosen EPSG.

## Requirements
- FR-001 Shapefile reading (archive limits, SHP/SHX/DBF decoding, `.prj` → EPSG, DBF code pages)
  is one implementation in `ovg-formats`, used by the Web inspector and by Desktop.
- FR-002 Desktop reads Point, MultiPoint, PolyLine and Polygon shapes including Z/M variants
  (XY kept), multipart lines and multi-polygons. The Web profile stays single-part as today.
- FR-003 DBF text decodes as UTF-8, Windows-1258, Windows-1252 or Latin-1, chosen by `.cpg`
  (also `65001`), then declared encoding, then UTF-8 when the bytes are valid UTF-8.
- FR-004 KML/KMZ: placemarks with Point, LineString, LinearRing, Polygon and MultiGeometry;
  `name`, `description`, ExtendedData `Data`/`SimpleData` and the folder path become attributes;
  styles are ignored; DTDs are refused.
- FR-005 CSV (UTF-8, optional BOM): delimiter detection (`,` `;` tab `|`); geometry from a WKT column
  (`wkt`, `geometry`, `geom`, `the_geom`, `wkt_geom`, `shape`) or X/Y columns
  (`x/y`, `lon/lat`, `lng/lat`, `longitude/latitude`); other cells stay text.
- FR-006 FlatGeobuf read/write with the header CRS; GeoParquet read/write with WKB geometry and
  `geo` metadata (CRS84 or an EPSG `id`). Every Parquet page header is read and charged against
  the host's decode budget before any page is decoded; GZIP and LZ4 (Hadoop) pages are refused
  because their decoders grow past the declared size.
- FR-007 Desktop CSV export writes a `WKT` column; DXF export reuses the R2010 template writer.
- FR-008 Untrusted input: input size, feature count, archive entries and expanded bytes are bounded;
  path traversal, symlinks, encrypted entries and duplicates in archives are refused; malformed
  input returns an error, never a panic, in both hosts. Archive and Parquet limits come from the
  host profile (Web: 64 entries, 50 MiB). An empty geometry (null shape, empty cell, placemark
  without geometry) is counted and skipped; a present but malformed one fails the whole import
  with its record index.
- FR-009 Web conversion runs only in the sandboxed inspector child (CPU, memory, file-size limits).

## Success criteria
- SC-001 Existing Shapefile parity tests (`transfers/shapefile/tests.rs`, house-numbering import)
  pass unchanged after the move.
- SC-002 `ovg-formats` tests cover round trips (write → read) for SHP, KML/KMZ, CSV, FGB and
  GeoParquet, plus rejection of traversal, zip bombs, DTD and truncated binaries.
- SC-003 Desktop `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml` passes with a test
  that imports and exports a layer through the new commands' host functions.
- SC-004 Focused development CI is green on the draft PR.

## Out of scope / investigation notes
- **TCVN3 (ABC) and VNI DBF text:** not decoded. Both are font-hack 8-bit encodings with no
  registered code page; correct decoding needs verified 256-entry (TCVN3) and composed-sequence (VNI)
  tables plus a detector. Today such files decode as Windows-1258/Latin-1 mojibake; the user can
  re-encode with an external tool. Next step: add the tables with a golden fixture per font family.
- **Web non-WGS84 for converted formats:** the Web GeoJSON path is WGS84-only; FGB/GeoParquet/CSV
  in another CRS are refused on Web with a clear message (Desktop transforms them). Supporting them
  needs a new `detected_format` value (migration 0079) and the binary inspection report.
- **Web mixed geometry:** the Web layer model is one single-part family per layer, so mixed KML
  documents are reported as findings, not split.
- **MapInfo MIF/MID:** text format, feasible as a pure-Rust reader (~400 lines) once CoordSys →
  EPSG mapping for VN-2000 is agreed. **MapInfo TAB:** binary `.map` geometry is undocumented;
  needs a port of GDAL MITAB (large) or GDAL itself (Desktop `native-ogr`).
- **MicroStation DGN v7:** ISFF is reverse-engineered (GDAL dgnlib, ~5k lines); a read-only port is
  possible but large. **DGN v8:** proprietary; only via ODA/Bentley SDKs or the existing licensed
  MicroStation V8i COM bridge (R025).
- **File Geodatabase:** GDAL OpenFileGDB reads/writes without the Esri SDK; there is no mature
  pure-Rust crate. Options: Desktop `native-ogr` with folder picking, or a port of the documented
  `.gdbtable/.gdbtablx` layout (read-only first).
- Styles (KML styles, QML/SLD), raster formats, GPX, GML and TopoJSON.
