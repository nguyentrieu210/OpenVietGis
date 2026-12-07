# SPEC 103 — Cloud Storage and Publication (candidate)

**Status:** Candidate. Number reserved 2026-12-07 for the owner-approved Cloud work on branch
`feat/photogrammetry-studio-cloud-20261207` (PR #235). Not integrated on `main`, not production
certified, every route off by default.
**Parent roadmap:** R005 (Import & Export) and R010 (External Sources: raster, tile), ADR-010
(S3-compatible object storage).
**Input:** the owner's 2026-12-07 requests for OpenVietGIS Cloud: VNData S3 as the initial managed
provider in Vietnam, SeaweedFS for internal QA, optional R2 or bring-your-own storage through the
same provider-neutral contract; Cloud Drive upload; explicit publication of a committed GeoTIFF as a
project raster layer; large-raster publication; WebP XYZ/TileJSON and PMTiles where native
generation and independent verification exist.
**Scope exception:** the 2026-12-06 feature freeze still holds. This SPEC records requirements the
owner already gave; it adds no new scope and approves no new trust boundary. SPEC 101 and the
candidate SPEC 102 (#231) are unaffected.

## Owner requirements (recorded, not extended)

1. **One object-storage contract.** SourceAsset, DerivedArtifact and Attachment semantics per
   ADR-010. Keys are tenant-scoped and immutable per version
   (`orgs/{org}/projects/{project}/artifacts/{artifact}/v{version}/{name}`). The database keeps
   metadata, ownership and pins (size, ETag), never payloads. Provider credentials stay on the
   server; the browser receives only presigned part URLs.
2. **Durable verified uploads.** Quota per organization, reserved before upload; fenced state
   machine; resume, abort, expiry and unknown provider outcome are explicit states; integrity is
   verified per part (signed length and SHA-256) and at completion.
3. **Stored is not published.** A committed upload becomes a map layer only when a project editor
   explicitly publishes their own upload. Publication is permission-checked and idempotent (one
   layer per upload), records source metadata (EPSG, extent, pixel size, bands, checksum or pinned
   ETag, provenance) and an audit event, and refreshes the raster catalog on the same page.
4. **Originals stay.** The original object is never rewritten, copied into the database or exposed
   anonymously. Derived tiles reference it by upload ID, size and ETag.
5. **Bounded reads only.** The API reads cloud objects only through version-pinned (`If-Match`)
   byte ranges of at most 1 MiB with an exact `Content-Range`, under a byte, request and time
   budget. No whole-object download, no client-supplied URL or path, no anonymous bucket, no CDN
   tenant leak.
6. **No duplicate engine.** Rendering reuses `ovg-raster-worker` (GDAL) and the existing tile
   endpoints. The worker has no network access and no provider credentials; it reads the pinned
   object only through the API.
7. **Honest capability.** An operation a cloud-backed layer cannot do (whole-file download, analysis
   input, 3D terrain) answers with a typed unsupported error, never a fake success or a bare
   protocol error.
8. **Desktop.** Desktop hands files to the signed-in Web Cloud Drive through a verified receipt.
   Direct Desktop publish needs the qualified managed session (SPEC 085) and is a gap until then;
   no new Desktop authentication is invented.
9. **Default off.** Read routes need `OPENVIETGIS_CLOUD_UPLOADS_CANDIDATE=1`; writes and publication
   also need `OPENVIETGIS_CLOUD_UPLOADS_WRITE_CANDIDATE=1` in a development, test or QA
   environment. Machine principals are refused.

## Functional requirements

- **FR-001** Upload ledger, quota and provider adapter as in requirement 1–2 (migrations 0078–0079).
- **FR-002** `POST …/raster/layers/from-cloud-upload` publishes the caller's own committed GeoTIFF
  as band (DSM) or RGB layer (migration 0080). Repeat requests return the existing layer (200).
- **FR-003** Objects up to 64 MiB are staged whole into the worker's private scratch through 1 MiB
  pinned ranges and hashed (SHA-256) before rendering.
- **FR-004** Larger objects are published without a whole copy: the worker opens the object through
  a range broker served by the API (requirement 5–6) and renders the finest internal overview level
  whose Float32 grid keeps the existing 64 MiB COG limit even when incompressible (≤ 12,582,912
  pixels for a band, ≤ 4,194,304 for RGB; never above the existing 20,000,000-pixel limit). A
  GeoTIFF without such a level is refused with a typed error. The layer records the published level
  and the source size (`source_raster`); its SHA-256 is not computed because the object is not read
  whole, so the pin is the size and ETag verified at completion.
- **FR-005** Cloud-backed layers answer whole-file reads with `RASTER_SOURCE_RANGE_ONLY` (409) and
  serve only single pinned ranges of at most 1 MiB.
- **FR-006** WebP XYZ tiles with TileJSON, packaged as PMTiles v3 in the private bucket and delivered
  through pinned ranges, only once native generation and an independent reader verify them.
- **FR-007** Positive and negative tests on real boundaries: PostGIS (quota races, cross-tenant,
  idempotency, downgrade guards), an S3-compatible server (multipart, integrity mismatch, ETag pin,
  abort), the browser (upload and publish), and the worker (multi-GB sparse BigTIFF fixtures).

## Resource budgets

| Path | Budget |
| --- | --- |
| Range read | ≤ 1 MiB per request, exact `Content-Range`, `If-Match` ETag, 30 s per request, response ≤ 2 MiB |
| Small publication (FR-003) | object ≤ 64 MiB; provider reads share 120 s; worker store limits below |
| Large publication (FR-004) | logical object ≤ 64 GiB; ≤ 256 MiB read in ≤ 4096 brokered ranges; 240 s wall time for reads and rendering |
| Worker | 1 GiB address space, 55 s CPU (store), 256 MiB output files, one GDAL thread, 32 MiB block cache, no network |
| Selected level (FR-004) | ≤ 12,582,912 pixels (band) or 4,194,304 (RGB), 1–16 bands; the existing 20,000,000-pixel limit is not raised |
| Tile pyramid | ≤ 1024 tiles, ≤ 128 MiB with the COG |
| Concurrency | one publication rendering at a time per API process |

## Success criteria

- **SC-001** A 64 MiB+ COG publishes and renders with fewer bytes read than the object size, within
  the budgets above, on a CI fixture whose logical size is several GiB.
- **SC-002** No route returns a payload, key, ETag or provider ID of another tenant; no anonymous
  read succeeds; candidate flags off hide every route.
- **SC-003** Each typed refusal (oversize, no overview, range-only, quota, foreign upload) is tested.

## Acceptance gaps at reservation

Durable background jobs for publication; direct Desktop publish; analysis and 3D terrain on
cloud-backed rasters; real VNData or Milion SeaweedFS evidence (credentials not available to agents);
FR-006 until its verification exists.
