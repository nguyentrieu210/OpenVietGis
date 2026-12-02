# SPEC 064/083/085 — Rust migration checkpoint and CAD native delta candidate

Audited source: 751055d55ac52a46804516c3f9db785bf4e1adb0. This is a development migration checkpoint, not a release certificate.

## Runtime inventory

Git tracks 755 Python paths at this baseline (783 at b7c44880421a86da2a0650799af61d858e41df8a). The file count is not a Rust conversion percentage: the retained Python application, migration history, independent oracles, build scripts and bindings have different purposes.

| Owner | Python paths |
| --- | ---: |
| apps | 494 |
| modules | 77 |
| integrations | 13 |
| packages | 4 |
| infra | 7 |
| tools | 83 |
| tests | 64 |
| fixtures / specs | 4 / 9 |

The FastAPI subtree contains 184 application-source paths, 76 migration paths and 212 test paths. Remaining direct interpreter callers located in Rust API source: E10 cad_worker (georeference inspection/import, draft export, unresolved DXF compatibility), E12 provider_worker (external-source preview/viewport), E01 oidc_worker (identity discovery/exchange). These are minimum confirmed groups, not a complete runtime inventory. OIDC migration must coordinate with the separate Kanidm branch. Rust Dockerfile still installs Python dependencies and hybrid staging gateway retains FastAPI. Do not remove runtime or migration dependencies or change gateway before qualification. QGIS host bindings and reference tests must be classified separately.

## E10 — saved DXF to GIS preview

Existing preview-native-import calls the bounded Rust connector child first. The new Preview action compares both original/candidate digests and pinned content/schema revisions, reconstructs reviewed placement from controls with the portable ovg-core CAD placement kernel, and reuses cad_import's decoder and loss accounting. It indexes qualified homogeneous straight XY geometry by uppercase native handle, checks the complete one-to-one mapping, rejects additions/deletions, changed entity/layer/family, and produces only bounded R006 geometry update proposals. No authoritative edits or original CAD blob mutations. Existing API permission checks, PostGIS validation and revision/transaction requirements remain unchanged. Each input remains capped at 25 MiB and existing connector process time/memory/concurrency limits apply.

Unresolved decoder formats explicitly use the retained compatibility adapter; validation conflicts and worker errors never trigger that fallback. The new code is an initial candidate for the supported decoder profile, not complete E10 parity. The ordinary inspect report has no new geometry field; only the internal delta consumer receives the original decoder geometry. No new dependency, database schema or gateway changes.

## Targeted verification

Windows, Rust 1.85.1 MSVC, locked offline dependencies:
- `cargo test --locked --offline -p ovg-core --lib cad_placement -j 2`: portable placement test passed.
- `cargo test --locked --offline -p openvietgis-api-rust --lib cad_import -j 2`: two delta unit tests passed.
- `cargo test --locked --offline -p openvietgis-api-rust --test spec085_cad_delta_cli -j 2`: actual Rust child test passed with nonexistent configured Python interpreter, including reordered handles, original feature identity, stale source/blob rejection, removed handle rejection and explicit unsupported-format response. Synthetic fixtures; not a full HTTP/PostGIS or differential test.

Reference oracle blocker: isolated retained API image exposes Python 3.11 and ezdxf 1.4.5; importing the pinned Python CAD reference fails at the PEP 695 type alias in spatial/domain.py. Local QGIS Python 3.12 lacks ezdxf. Full Python differential, Linux and actual HTTP/PostGIS, wider DXF and CRS/profile coverage, performance and CI remain unqualified. Keep the compatibility source for investigation and do not claim its runtime is healthy or this port production-ready. The candidate code is not deployed.

Remaining Rust migration scope: E10 placement inspection/import and draft export plus unresolved codec formats, E12 external provider transport and decode, E01 with Kanidm, retained legacy HTTP routes, migrations, tools, test/reference and host SDK bindings. No Python source path removed in this slice. SPEC 064/083/085 acceptance remains open.

## Review follow-up: DXF reader (UNVERIFIED, not compiled or run)

- Probed with ezdxf 1.4.5 and kept: the entity linker message names the offending record (`Expected DXF entity LINE or SEQEND`); simple loaders take the last `8`/`67` over all subclasses including the base class (every SIMPLE kind); ENTITIES handles are generated before BLOCKS/OBJECTS are bound, so BLOCKS handles never consume `$HANDSEED`; `EOF\r` does not stop the tag loader; 999 comments are dropped; `REGISTERED` equals the 93 names of `factory.ENTITY_CLASSES` (TABLE and CLASS are registered and fail differently, so they defer).
- Added: BLOCKS/OBJECTS handle validation and the BLOCKS linker error in ezdxf order; curve details excluded by handle; chains cut short by XDATA and application groups after the base class defer.
- Caps (all 422): `CAD_FILE_LIMIT` 25 MiB, `CAD_TAG_LIMIT` 3 000 000 pairs, `CAD_ENTITY_TAG_LIMIT` 500 000 pairs per record, `CAD_VERTEX_LIMIT` 200 000 children per compound, `CAD_RETAINED_LIMIT` 48 MiB of handle data, `CAD_PARSE_DEADLINE` 10 s; `CAD_ENTITY_LIMIT` keeps the reference position (after earlier entity errors). A drawing above a native cap that the reference could still read is refused rather than allocated; the child also runs under the 512 MiB rlimit and 20 s timeout.
- Not ported: TablesSection/BlocksSection errors other than handles and the linker (a malformed BLOCKS definition ezdxf rejects may be read natively), vertex-level defaults of truncated entities (those defer).
