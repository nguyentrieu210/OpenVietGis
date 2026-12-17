# SPEC 103 — Cloud Storage and Publication (candidate)

**Status:** Candidate. Number reserved 2026-12-07 for the owner-approved Cloud work of PR #235, merged on
`main` 2026-12-08 (27093efd). Not production certified, every route off by default. PR #248 removed the
browser client (Cloud Drive panel and its smoke); OpenViet-Framework does not call these routes. Open work:
[tasks.md](tasks.md).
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
  Implemented for publications (FR-002 to FR-004):
  - The worker encodes every PNG pyramid tile as lossless WebP (GDAL WEBP driver) into one
    `tiles.pmtiles`: PMTiles v3, one clustered root directory in the first 16 KiB, directories
    and metadata in stored (uncompressed) gzip, tiles uncompressed (`crates/ovg-pmtiles`, no
    dependencies, shared by worker and API).
  - The API checks the archive before it leaves the scratch: reported size, header, and a root
    directory addressing exactly the pyramid's tiles, each at most 1 MiB.
  - After the layer commits, the API stores the archive as a DerivedArtifact at
    `orgs/{org}/projects/{project}/artifacts/{layer}/v1/tiles.pmtiles` with the verified
    multipart completion (8 MiB parts, SHA-256 each). It then pins size and ETag in server-only
    columns (migration 0081), adds `webp` to the layer metadata, counts the bytes in the layer
    size and records `raster.layer.derive`. 0081 grants the runtime `UPDATE` on exactly those
    four columns, within the existing row policy; every other column stays insert-only.
  - A failure leaves the already committed PNG layer intact. Storing, pinning and receipt
    reconciliation run in their own task. If a pin acknowledgement is lost, a fresh authorized
    lookup compares the exact size and ETag. Only a matching committed receipt confirms WebP;
    an unconfirmed pin returns `503 RASTER_ARCHIVE_OUTCOME_UNKNOWN` and retains the object.
    Cleanup is allowed after a fresh authorized lookup confirms that the unique layer ID is
    gone, never on a failed query, revoked access or a nonmatching receipt.
  - `tiles/{z}/{x}/{y}.webp` reads the header and root, then the tile, as two `If-Match`
    ranges. `tilejson` (TileJSON 3.0) lists them. Both are for human sessions only and answer
    404 while Cloud is off, when the catalog also omits `webp`. PNG tiles keep their existing
    actor policy. Deleting a cloud-backed layer deletes its archive (whether pinned or not) and
    keeps the original.
  - Verification: GDAL decodes every WebP tile and matches it to its PNG: alpha exactly, and
    colour exactly wherever alpha is not 0 (`crates/ovg-raster-worker/tests/pmtiles.rs`). CI then reads the archive with the reference
    `pmtiles` 3.8.1 Python reader, pinned by hash, which must return those exact bytes at every
    z/x/y (`tests/pmtiles_reference.py`).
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
| WebP archive (FR-006) | ≤ 1024 lossless WebP tiles, ≤ 128 MiB of tiles; root directory ≤ 16 KiB; counted in the project raster quota (512 MiB) |
| Derived upload | 8 MiB parts from the scratch file (one part in memory), 30 s per provider request |
| WebP tile read | 2 pinned ranges: ≤ 16 KiB (header and root), then the tile (≤ 1 MiB) |
| Concurrency | one publication rendering at a time per API process |

## Success criteria

- **SC-001** A 64 MiB+ COG publishes and renders with fewer bytes read than the object size, within
  the budgets above, on a CI fixture whose logical size is several GiB.
- **SC-002** No route returns a payload, key, ETag or provider ID of another tenant; no anonymous
  read succeeds; candidate flags off hide every route.
- **SC-003** Each typed refusal (oversize, no overview, range-only, quota, foreign upload) is tested.

## Integrity proof across providers

SeaweedFS 4.55 (the QA provider) enforces the signed `x-amz-checksum-sha256` on every part, but
its ListParts does not report part checksums. The adapter therefore:

- before completion, checks part numbers and sizes, and any checksum the provider lists;
- completes with the declared checksums, which the provider compares with the stored parts;
- after completion, accepts the object only when every part checksum was listed, or when its
  composite SHA-256 (HEAD with `x-amz-checksum-mode: ENABLED`) equals the composite of the plan.

The composite proof holds only because the provider rejects a part whose bytes do not match its
signed SHA-256 at upload. `s3_qa` proves that for SeaweedFS 4.55, so any other provider (VNData,
R2, bring-your-own) must pass `s3_qa` first. When the provider offers neither proof, or the
object's size or ETag is wrong, the adapter removes the object. The session then returns to
`uploading` with `UPLOAD_INTEGRITY_FAILED` or `UPLOAD_INTEGRITY_UNPROVEN`, and the user's abort
releases its quota. Only an unknown provider answer leaves it `completing`.

## Acceptance gaps

- Durable background jobs for publication: rendering begins inside the request, under the global
  120 s HTTP guard, which may end it before the internal 240 s broker budget. Archive storage
  and receipt reconciliation continue in the bounded task once the PNG layer commits.
  An unconfirmed pin is retained for reconciliation; durable orphan cleanup and recovery
  of an unpinned archive still require qualification.
- Direct Desktop publish.
- Analysis and 3D terrain on cloud-backed rasters.
- Real VNData or Milion SeaweedFS evidence: credentials are not available to agents, and CI
  uses a job-local SeaweedFS.
- WebP archives are not made for layers published before 0081 or for non-cloud layers.
- The browser map requests `.webp` only for layers whose catalog entry carries `webp`.
- Archive bytes count in the project raster quota, not the organization Cloud quota.
- An incomplete derived upload survives only an API process crash, or a delete that failed
  (logged). A bucket rule that aborts incomplete multipart uploads (ADR-010 operations) cleans
  those up; none is configured by this candidate.
- Cloud-off and machine-actor refusals are covered by a source-order test
  (`spec085_machine_actor_inventory.rs`), not by an HTTP test with Cloud off.
