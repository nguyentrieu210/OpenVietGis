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

## Next batch: deferral ranking and embedded worker status (UNVERIFIED, not compiled or run)

Deferral reasons of the native E10 path, most likely first for real drawings. A deferral runs the embedded Python worker; the reference stays the oracle.

1. A CRLF file (what AutoCAD writes): every value keeps the CR, no section name matches, ezdxf loads an empty R12 document. Ported: the reader returns version AC1009 (answer CAD_VERSION_UNSUPPORTED, as in the reference, 336 of 336 oracle variants); draft export still defers it.
2. Bytes that are not UTF-8 (ANSI_1258 and other code pages): ported as INVALID_DXF with CPython's decode message (probed); the draft export still defers.
3. Registered kinds without a verified loader: ported TOLERANCE, LIGHT, SHAPE, OLE2FRAME, ACAD_PROXY_ENTITY, ARC_DIMENSION, LARGE_RADIAL_DIMENSION, MPOLYGON and 3DSOLID/REGION/BODY/SURFACE/PLANESURFACE/EXTRUDEDSURFACE (R2010 SAT, R2013/R2018 SAB) as unsupported rows with the chain ezdxf writes. Still deferring: MULTILEADER, ACAD_TABLE, HELIX, LOFTED/REVOLVED/SWEPT surfaces, underlays, VIEWPORT, TABLE, CLASS.
4. A value ezdxf's tag compiler rejects anywhere in the file (bad number, point without y, odd binary data): defers, so the native path never answers for a stream the reference refuses. Valid numbers pass without deferral.
5. A layer or `410` outside the AcDbEntity subclass of a non-simple kind, repeated identity codes, XDATA before the class chain, more than 100 application groups: defer (recovery differs per loader).
6. Rotated or scaled INSERT, block extents, BLOCKS/TABLES content other than handles and the linker: not decoded natively; INSERT stays an unsupported row (reference does not expand blocks), so no deferral. A malformed block definition ezdxf rejects may be read natively (see above).
7. DXF write/export: native XY patching covers coordinate updates of entities it can attribute; any other case, CRLF/non-UTF-8 input, version other than R2010/R2013/R2018, more than 10 000 entities, or a layout the patcher cannot attribute defers to export_georef_draft.
8. Preview conversion (preview_native_import) and 3D: defer whenever the draft path or the reader defers; no 3D geometry is decoded natively (3D kinds are unsupported rows).

Embedded workers (cad_worker.rs include_str!), still needed?
- domains/platform_errors.py: still needed only as an import of the modules below; native error types exist (CadError, WorkerError). Retire with dxf_codec/native_delta.
- domains/tenancy/domain.py: still needed only transitively (imported by spatial/domain.py); no native counterpart required for CAD.
- domains/authorization/context.py: still needed only transitively; no CAD logic.
- domains/spatial/crs.py: native replacement exists (CRS profile and grid handling in cad_import/ovg-core); needed only because spatial/domain.py imports it.
- domains/spatial/domain.py: native replacement exists (geometry families, limits in cad_import/geometry.rs); needed only transitively by dxf_codec/editing.
- domains/editing/domain.py: native replacement exists (editing.rs, geometry validation); needed only transitively by dxf_codec.
- domains/cad/domain.py: native replacement exists (cad_dxf::Unit); needed only transitively.
- domains/cad/georeference.py: native replacement exists (ovg-core cad_placement, cad_import/delta.rs); needed by native_delta on the deferral path.
- adapters/cad/dxf_codec.py: still needed: it is the reference for every deferral above and needs ezdxf (and numpy through ezdxf) for loading; not portable without porting ezdxf's loaders.
- adapters/cad/native_delta.py: still needed for draft export/preview deferrals (non-XY entities, CRLF or non-UTF-8 originals, other versions); needs ezdxf layout and re-serialization (doc.write), not portable to byte patching.
None can be removed yet: each still has a reachable deferral path. python3/numpy/ezdxf in Dockerfile.api-rust stay until items 1 to 8 stop deferring or the owner accepts a 422 instead of a deferral.
