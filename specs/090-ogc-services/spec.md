# SPEC 090 — OGC data publishing: OGC API Features, WFS 2.0, WMS 1.3.0

**Status:** Active requirement. Services integrated on `main`; FR-008 UI (now OpenViet-Framework), SC-001 and a run of SC-003 are open ([tasks.md](tasks.md)). Parent roadmap: R010 (dịch vụ GIS/OGC), builds on R002 (tenancy,
service principals), R003 (catalog, CRS) and R009 (server cartography).

## Goal
Other agencies and desktop GIS (QGIS, ArcGIS) consume a project's layers through open standards,
closing the gap with QGIS Server and ArcGIS Enterprise, without opening a second access path to
tenant data.

## Workflows
1. A project manager opens **Xuất bản dịch vụ OGC**, turns publishing on for chosen layers
   (default off) and copies the service URLs.
2. An organization admin creates an access token for the project (a service-principal credential
   with a project `viewer` grant and an empty permission ceiling, i.e. OGC-only), sees the secret
   once, and revokes it.
3. A QGIS/ArcGIS user adds the WMS, WFS or OGC API Features URL with the token as
   `Authorization: Bearer <token>` (QGIS "API Header" auth). A token in the URL is refused.

## Functional requirements
- **FR-001** Base path `/api/v1/organizations/{org}/projects/{project}/ogc/`; read-only (GET).
- **FR-002** OGC API Features Part 1 Core + GeoJSON: landing page, `conformance`, `api` (minimal
  OpenAPI 3.0 document), `collections`, `collections/{layerId}`, `.../items` with `bbox`, `limit`
  (1-1000, default 100) and `offset` paging with `next`/`self` links, `.../items/{featureId}`.
  Any other query parameter on items (`filter`, `datetime`, `properties`, ...) is refused with 400,
  never ignored (the `f` format hint excepted). No `next` link (nor WFS `next`)
  points past the offset bound.
- **FR-003** Part 2 CRS by reference: every collection lists CRS84, EPSG:4326 (latitude first)
  and the layer's native CRS (`storageCrs`); `crs` and `bbox-crs` select them; responses carry
  `Content-Crs`. Supported bbox combinations: bbox CRS equals the output CRS, or the native CRS;
  otherwise 400.
- **FR-004** WFS 2.0.0 KVP: `GetCapabilities`, `DescribeFeatureType` (XSD, GML 3.2),
  `GetFeature` with `TYPENAMES`, `BBOX` (optional CRS URI), `COUNT` (≤1000), `STARTINDEX`,
  `SRSNAME` (default `urn:ogc:def:crs:EPSG::4326`, latitude first in GML), `OUTPUTFORMAT` GML 3.2
  (default) or GeoJSON (always x/y), `RESULTTYPE=hits` (`numberMatched="unknown"`). `FILTER`,
  `RESOURCEID`, `STOREDQUERY_ID`, `SORTBY` and `PROPERTYNAME` are refused, never ignored.
  Errors are `ows:ExceptionReport`.
- **FR-005** WMS 1.3.0: `GetCapabilities`, `GetMap` (PNG, `TRANSPARENT`, `CRS:84`, `EPSG:4326`
  with lat/lon axis order, native CRS) drawn by the existing print renderer with each layer's saved
  style; `GetFeatureInfo` as `application/json` or `text/plain`. Errors are
  `ServiceExceptionReport`.
- **FR-006** Only active, ready layers with publishing on are listed or served; others are 404 /
  `LayerNotDefined` exactly like a missing layer.
- **FR-007** Management: `GET .../ogc/publications` (human session, project read) lists published
  layer IDs;
  `PUT .../ogc/publications/{layerId}` `{"published": bool}` needs a human session, CSRF and
  `project.manage`, and writes an audit event.
- **FR-008** The UI page lists layers with a publish switch, shows the three service URLs, and
  creates/lists/revokes OGC-only tokens through the existing service-principal API.

## Security requirements
- **SEC-001** Every endpoint authenticates (human session, or service credential in the
  `Authorization: Bearer` header) and authorizes through the canonical `read_as` → `ProjectRead` path with
  `ProjectReadPolicy::Unrestricted`: same project grants, credential ceiling, tenant pinning and RLS
  as the REST API. GIS-scoped (layer ACL) accounts are refused (403), as for print export.
- **SEC-001a** An OGC-only credential (empty permission ceiling) is accepted by the OGC endpoints
  alone, through `authenticate_ogc_service`, as a read through its project grant; it never edits.
  Every other bearer route uses `authenticate_service`, which refuses it (401), so a token handed
  out for published layers never reads an unpublished one through the REST API.
- **SEC-002** A credential works only in its own organization; another tenant's project, a revoked
  or expired token or a missing grant answers 401/403/404 before any data is read.
- **SEC-003** No anonymous access in this slice. Public layers are out of scope.
- **SEC-003a** Credentials never travel in the URL: a request with an `access_token` query
  parameter (key matched decoded and case-insensitively) is refused with 400 before
  authentication, and generated links never carry a credential. For clients that still send one,
  the shared HTTP trace span logs the request URI with every `access_token` value replaced by
  `REDACTED`, and the shipped nginx gateways log the request line and referer through a map that
  replaces everything from the first `access_token` parameter to the end of the URI with
  `REDACTED` (format otherwise `combined`). nginx error-log lines of such a refused request still
  carry the raw request line.
- **SEC-004** Bounds: `limit`/`COUNT` ≤ 1000, `offset`/`STARTINDEX` ≤ 1 000 000, WMS
  `WIDTH`/`HEIGHT` ≤ 2048, ≤ 10 layers per GetMap, ≤ 2500 features per layer per map (a denser
  view is refused, never drawn partially), ≤ 200 published layers per project, finite and ordered
  bboxes. Over-limit requests fail with 400 or a service exception.
- **SEC-005** All XML output escapes text and attributes and drops characters XML 1.0 forbids.
- **SEC-006** Token issue/revoke and publish changes are audited (existing service-credential audit
  plus `ogc_publication.update`). Secrets are shown once and never logged or stored in clear.

## Success criteria
- **SC-001** QGIS adds the WMS, WFS and OGC API Features endpoints with a token and draws a
  published layer; an unpublished layer does not appear.
- **SC-002** Contract tests cover each endpoint's parsing and output, GetCapabilities XML
  structure (parsed and checked), and negative cases: no credential, malformed or other-tenant
  token, unpublished layer, oversize or malformed request.
- **SC-003** PostGIS-backed tests (ignored without a database) cover revoked token, other tenant,
  unpublished layer and published-layer reads through the real RLS path.

## Out of scope
Transactions (WFS-T), filters beyond BBOX (CQL, FES), WMTS, SLD, HTML output, anonymous/public
layers, numberMatched counts, CRSs other than WGS 84 and the layer's native CRS (no on-the-fly
reprojection to e.g. EPSG:3857), cascading external sources, raster layers.
