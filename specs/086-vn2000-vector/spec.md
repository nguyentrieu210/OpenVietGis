# SPEC 086 — VN-2000 vector data end to end

**Status:** Active. Backend integrated on `main` (FR-001–FR-008, SC-001–SC-006 tested). The Web client is now OpenViet-Framework (PR #248); its FR-010, FR-011 and SC-007 gaps are in [tasks.md](tasks.md). The Desktop part of FR-009 and workflow 4 has no host since PR #248 and waits for an owner decision.
**Parent:** ROADMAP R003 (CRS) and R005 (vector transfer). Owner priority: Vietnamese land, planning and survey users.
**Amended 2026-12-07 by [SPEC 101](../101-desktop-reproject-layer/spec.md):** Desktop project layers may also be stored in WGS 84 UTM 48N/49N (32648/32649). FR-001 and SC-004 are unchanged for Web storage and for import.
**Amended 2026-12-07 by owner decision:** FR-010 is narrowed to what the code does. Web edits VN-2000 layers only in their stored coordinates, so the EPSG:6960 datum shift (about 1 m) never enters a Web edit. The Web map sketch tools stay EPSG:4326-only.

## Goal
A user who holds VN-2000 data (geographic, national TM-3, provincial TM-3 or UTM) or WGS 84 UTM 48N/49N data can import it, see it on the map, edit it, convert it and export it in any of those systems, on Web and Desktop, with the coordinate operation and its accuracy recorded.

## Why the old limit existed
SPEC 003 (archived) allowed the EPSG:6960 datum shift only inside rectangles that had independent published control points (Quang Ninh, Da Nang, Hai Phong, Dong Nai). It was an evidence-gathering safeguard for the first slice, not a defect of the operation. EPSG:6960 is the national Decision 05/2007/QĐ-BTNMT operation with stated 1 m accuracy over Vietnam onshore, and it is PROJ's default nationwide. The regional evidence profiles stay as preferred, stricter labels.

## User workflows
1. Upload a Shapefile, GeoPackage or GeoJSON; the source CRS is detected (EPSG authority or ESRI/MapInfo VN-2000 `.prj` parameters) or picked from a list of VN-2000 zones by province; choose the storage CRS; import.
2. Open the imported VN-2000 layer on the map; read its features in WGS 84.
3. Export a layer to GeoPackage/Shapefile in any supported CRS, or GeoJSON (WGS 84).
4. Desktop: import CSV/GeoPackage/GeoJSON whose coordinates are VN-2000 or UTM; convert coordinates between datums.
5. Edit features of a layer stored in VN-2000 in its own coordinates on Web (FR-010); Desktop: draw them on the map (each vertex through the national route, SPEC 101 FR-007).

## Functional requirements
- **FR-001** Supported exchange CRS: 4326, 3857, 4756, every VN-2000 zone in `NATIVE_VN2000_ZONES` (3405, 3406, 5896-5899, 9205-9218) and WGS 84 UTM 32648/32649. Storage CRS: the same set without 32648/32649.
- **FR-002** One route builder in `ovg-core` composes inverse projection, datum operation and forward projection from fixed PROJ strings. No caller-supplied pipeline text.
- **FR-003** Datum changes use EPSG:6960 (Decision 05/2007 parameters, coordinate-frame convention) anywhere inside the EPSG:6960 area of use (102.14–109.53 E, 8.33–23.40 N). Every vertex is checked at each geographic node. WGS 84 UTM 32648/32649 <-> 4326/3857/UTM changes no datum: a projection only, recorded as `wgs84-utm-transverse-mercator`, inside 99–117 E, 0–84 N (both UTM zones widened by half a zone).
- **FR-004** Import transforms every vertex to the storage CRS in PostGIS and records source CRS, stored CRS, operation id, method, accuracy and evidence in the job result.
- **FR-005** Unsupported codes are rejected with a message that lists the supported codes.
- **FR-006** `.prj` detection recognises EPSG authorities and ESRI/MapInfo VN-2000 and WGS 84 UTM definitions by datum, central meridian and scale factor.
- **FR-007** Export writes `.prj`/`gpkg_spatial_ref_sys` definitions for every exchange CRS and discloses the operation and its accuracy.
- **FR-008** Map and feature reads of a VN-2000 layer use the regional evidence profile when the source is a verified fixture chain, otherwise the national profile, which checks each feature read rather than scanning the whole layer. A claimed fixture chain that fails verification (tampered data, failing independent controls) is refused with `TRANSFORMATION_UNAVAILABLE` and never falls back to the national profile.
- **FR-009** The portable kernel in `ovg-spatial` offers the same national routes; Desktop CSV, GeoPackage import and coordinate conversion use it.
- **FR-010** Web edits a layer stored in VN-2000 only in the layer's own coordinates; no coordinate operation is applied to a Web edit.
  - EPSG:4756 and 5899: the native-grid editor of the editing workbench (draw and edit vertices in stored coordinates).
  - Extended zones (3405, 3406, 5896–5898, 9205–9218): the native-coordinate text editor. A commit must declare `acknowledge_native_crs` equal to the layer EPSG and the base schema revision, and needs unrestricted project edit permission. The workbench grid editor also opens on these layers but sends no acknowledgement, so the server refuses its commits there.
  - The Web map sketch tools edit EPSG:4326 layers only.
  - Desktop map sketching on a VN-2000 layer converts each new vertex through the national EPSG:6960 route (about 1 m, SPEC 101 FR-007); a vertex snapped to a stored feature keeps its stored coordinates.
- **FR-011** Import and export pickers list VN-2000 zones with their provinces.

## Acceptance criteria
- **SC-001** Portable national transform matches recorded PostGIS 3.7 / PROJ 9.9 EPSG:6960 output within 1 cm at all 39 reference points (20 zones, north to south), both directions.
- **SC-002** EPSG:5899 matches the published Quang Ninh EIA projected/WGS 84 control pairs within 1 m.
- **SC-003** A VN-2000 route outside the EPSG:6960 area, a WGS 84 UTM route outside 99–117 E / 0–84 N, an unknown code, or a NaN coordinate is rejected; a WGS 84 UTM route records no VN-2000 operation.
- **SC-004** Import inspection accepts each FR-001 code as source and target and rejects 32648/32649 as storage target; the error lists supported codes.
- **SC-005** VN-2000 ESRI `.prj` files for TM-3 and UTM zones and WGS 84 UTM are detected to the right EPSG code.
- **SC-006** Export plans exist for every pair of exchange CRS; GeoJSON stays WGS 84 only.
- **SC-007** Frontend CRS list covers every storage code and names provinces; display coordinates match EPSG:6960 within 5 cm.
- **SC-008** A commit to an extended-zone layer without `acknowledge_native_crs` equal to its EPSG is refused with `NATIVE_CRS_ACK_REQUIRED`. The `editing::branches` unit tests cover branch save, rebase and merge, and `editing::native_crs_tests` covers the direct-commit check in `editing/mod.rs`.

## Accuracy statement
National EPSG:6960 accuracy is about 1 m. It is not survey or cadastral accuracy and does not replace local control or RTK.

## Out of scope
Grid-based or local (province) 7-parameter sets not in the EPSG registry, heights/vertical datums, Hoang Sa/Truong Sa offshore areas, Hanoi-72, custom user CRS definitions, server-side Reproject processing job changes.
