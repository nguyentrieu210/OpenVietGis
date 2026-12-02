# SPEC 064/083/085 — E10 placement and draft export native migration checkpoint

Baseline: 2f73d4d72821abb0e12251a7ac06ae8725cbf696. Governing E10 contract, SPEC 048 R048 interop, SPEC 064/083/085 R2 and existing authorization/transaction obligations. This is a development candidate, not a release certificate.

## Native paths

- The existing georeference inspect/import caller now invokes `inspect_placed_cad` through the bounded Rust connector child before the compatibility worker. Reuses the DXF decoder, stable feature mapping, loss report, portable placement fit, native/web extents and existing WKT/error/schema contracts. No database writes in the child.
- Both existing `export-georef-draft` profiles now try `export_placed_cad` in that same child. The derived-local profile inverse-transforms all pinned GIS features through ovg-core and uses the existing R2010 writer, with explicit loss acknowledgement. The native XY profile reuses the existing handle index and immutable mapping, preserves the source DXF bytes except the qualified existing coordinate value spans, and validates reopened geometry, handle set, family/layer mapping, and unchanged features. Unchanged native exports return the original bytes exactly.
- Native rewrite supports qualified straight POINT/LINE and LWPOLYLINE with unchanged vertex cardinality/closure representation, not arbitrary vertex identifiers, compound entities or unsupported formats. Changed geometry is bounded to 1000 handles; original and derived artifacts are capped at 25 MiB, geometry at 10000 features/200000 positions and 4096 positions per feature. Existing connector subprocess time/memory/concurrency limits remain. Parent verifies the returned artifact SHA-256. The original blob, GIS feature/source revisions, permission checks, approval fingerprint, PostGIS validation and review/download protocol remain controlled by existing callers. No gateway, schema or permission changes.
- General rotations, non-unit scale, noisy or fractional control grids are not advertised as exact legacy-receipt-compatible. During differential expansion, three nonorthogonal fits exposed floating-point receipt drift and, in two cases, extra changed-handle/no-op differences. The new inspection and both draft paths therefore use a conservative explicit compatibility gate: integer-metre, unit-scale orthogonal control-pair mapping (including independently paired VN-2000/web controls). General placement remains available in the portable arithmetic, and prior CAD-to-GIS delta candidate retains its existing geometry path. Only explicit unresolved profile/format results invoke the old adapter; validation/worker errors do not. Do not declare complete E10 conversion or silently quantize the coordinates/fingerprint.
- The known retained image Python 3.11 incompatibility with the PEP 695 reference remains a release blocker for the compatibility path. The isolated oracle environment below resolves verification locally, not deployment.

## Evidence

Windows MSVC Rust 1.85.1, locked offline dependencies:
- `cargo +1.85.1-x86_64-pc-windows-msvc test --locked --offline -p ovg-core -p openvietgis-api-rust --lib -j 2`: 11 Core and 185 API library tests passed; zero failed.
- `cargo +1.85.1-x86_64-pc-windows-msvc test --locked --offline -p openvietgis-api-rust --test spec085_cad_delta_cli -j 2`: 5 actual Rust child tests passed. They configure a nonexistent Python executable; cover stable receipt, derived reopen, exact coordinate-only native patch including color/lineweight preservation, no-op byte identity, stale pins, handle identity, explicit unsupported vertex count and unqualified numeric profile. Total 201 directly executed Rust tests passed.

Differential comparison used the unmodified embedded Python DRIVER from the pinned baseline, original Python modules, QGIS Python 3.12.15, and ezdxf 1.4.5 installed solely into an isolated test dependency directory. The local reproduction script is C:/tmp/ovg085-e10-compare.py; it is not a production dependency. It creates real R2010 DXF with POINT, LINE, closed LWPOLYLINE, metre/cm/mm units, translation, 90-degree rotation and paired VN-2000/web controls. It compares every report field (coordinates/metadata at absolute tolerance 2e-8), WKT structure and numeric coordinates, reopens output via ezdxf and compares geometry/entity attributes. It also verifies returned SHA and byte-identical native no-op. Final candidate:

| Fixture | Placed inspect | Derived export | CAD to GIS | Native XY export | All 3 fingerprints | No-op bytes |
| --- | --- | --- | --- | --- | --- | --- |
| points-meter | PASS | PASS | PASS | PASS | equal | equal |
| points-mm-rotated | PASS | PASS | PASS | PASS | equal | equal |
| line-cm | PASS | PASS | PASS | PASS | equal | equal |
| polygon-meter | PASS | PASS | PASS | PASS | equal | equal |
| vn2000-points | PASS | PASS | PASS | PASS | equal | equal |
| vn2000-line-mm | PASS | PASS | PASS | PASS | equal | equal |

24/24 supported fixture/action comparisons and 18/18 fingerprint matches. Three additional nonorthogonal fixture profiles explicitly deferred at the compatibility gate; not counted as native passes. Geometry tolerance and exact fingerprint results apply only to these fixtures, not all drawings or platforms.

## Remaining

Port arbitrary-rotation/scale numerical receipt semantics and native vertex-cardinality changes; expand decoder compatibility; qualify additional negative/large/host cases, Linux and actual HTTP/PostGIS workflow, including authorization and reviewed draft download. The previous interpreter remains referenced, no Python file was deleted; E12 external provider and E01 OIDC/Kanidm migration and legacy gateway/migrations/tooling remain. No full CI, main merge, release or Live deployment. No change to Kanidm branch, frontend or Raster E09.

## Decoder coverage: compound and annotated records (2026-12-02)

The native decoder used to send any drawing containing `POLYLINE`/`INSERT` (with their `VERTEX`/`ATTRIB`/`SEQEND` records), `102 {…}` reactor or extension-dictionary groups, trailing XDATA, or repeated group codes on non-geometry entities to the retained Python adapter. The reference never maps these to geometry. It reports them as `unsupported` rows (handle, type, layer) or ignores annotation groups, so `apps/api-rust/src/cad_import/records.rs` now does the same:

- **Compound owners:** collapse to one entity, as ezdxf model-space iteration does.
- **Annotation groups:** reactor and extension-dictionary groups may contain only `330`/`360` and are never treated as owners. XDATA must be the trailing data. Both are excluded from field checks.
- **Non-geometry kinds:** must be unambiguous only in handle, layer, space and owner.
- **Kinds added to the verified list:** `POLYLINE`, `INSERT`, `XLINE`, `RAY`, `TRACE`, `MESH`, `ATTDEF`.
- **Still sent to the reference:** orphan or unterminated sub-records, codes after XDATA, unknown group content, nested or unclosed groups, embedded objects (`101`), duplicate identity fields, and any other kind.

Mapped geometry (POINT/LINE/LWPOLYLINE/ARC/CIRCLE) keeps every existing check. Native draft spans and the delta preview only read codes below 1000, so they are unaffected.

Evidence. The harness is `tests/rust-parity/e10_dxf_compat_oracle.py`. It drives the real native child (`--connector-transfer`, with a nonexistent interpreter so it cannot fall back) and the unmodified embedded Python driver on identical ezdxf R2010 drawings. It compares placed inspection, derived draft, delta preview, native-XY draft and unchanged-bytes export, using the old script's tolerance (2e-8) and requiring an identical status, code and message for refusals. The local runtime was Python 3.13 with the apps/api lock (ezdxf ≥1.4.5).

| Drawings | Before | After |
| --- | --- | --- |
| 18 drawing families × 3 unit/CRS/rotation profiles = 54 | 3 pass, 51 deferred to Python | 54 pass, 0 deferred |

- XDATA, extension-dictionary and reactor variants pass every operation.
- Drawings containing compound or unsupported entities pass placed inspection and derived draft. Both implementations then refuse the delta preview and the native-XY draft with the same 422 `CAD_DELTA_UNSUPPORTED` response. The Python path adds an empty `details` object to that error; status, code and message are identical.

Unit tests in `cad_import::records::tests` cover the collapse and owner rules and 13 malformed structures that must stay on the reference decoder. `cargo test -p openvietgis-api-rust --lib`: 216 passed. `--test spec085_cad_delta_cli`: 5 passed.

Not verified: drawings saved by AutoCAD/BricsCAD/QGIS (the fixtures are ezdxf-generated), DXF versions other than R2010, Linux, HTTP/PostGIS workflow. The compatibility adapter is still required for the remaining deferred structures and for non-orthogonal placement receipts.

## General placement receipts: root cause and removal of the orthogonal gate (2026-12-02)

This supersedes the conservative gate described above, which allowed only integer-metre, unit-scale, orthogonal control grids natively.

**Root cause of the receipt drift.** The placement receipt (inspection and preview fingerprints) hashes the reference's float results. The project pins Python ≥ 3.13, and three operations there differ from what the Rust kernel computed:
- `sum()` of floats uses Neumaier compensated summation (since 3.12). This feeds the origin, the translation and the RMSE.
- `math.hypot` uses CPython's own `vector_norm`: power-of-two scaling, exact FMA squares and sums, one differential correction. This feeds the scale.
- `math.dist` uses the same `vector_norm`. This feeds the residuals and the radius checks.

Rust used naive summation and libm `hypot`. The remaining operations (`cos/sin/atan2/sqrt`) resolve to the same platform libm on both sides, and the formula order already matched. On integer orthogonal grids all three are exact, which is why only that profile qualified.

**Fix.** `crates/ovg-core/src/cad_placement.rs` now has exact ports `py_sum` and `py_hypot`, used for the origin, translation, scale, residuals, RMSE and radius checks. Unit test `cpython_hypot_and_sum_are_bit_exact` compares bit patterns with CPython 3.13.18: 17 `hypot` cases, 12 of them chosen where CPython differs from `sqrt(x²+y²)`, and 8 sums chosen where it differs from naive addition. `receipt_compatible_profile()` and its two call sites (placed inspection and both draft profiles) are removed.

**Evidence.** `tests/rust-parity/e10_dxf_compat_oracle.py` now also requires the placed `inspection_fingerprint` and both drafts' `preview_fingerprint` to be identical, not just close.

| Placement profiles (all four operations) | Result |
| --- | --- |
| 3 orthogonal integer-grid profiles | identical |
| Rotations of 23.7°, -17.3°, 13.5° (13.5° with VN-2000 paired controls) | identical receipts |
| Scale 1.0031; scale 0.9987 with 0.013 m control noise; VN-2000 at -44.4° with scale 1.0007 and 0.021 m noise | identical receipts |
| Whole harness (with the 51 structural drawings) | 60/60 |

Control run: with the helpers switched back to libm `hypot` and naive `sum`, 3 of the 6 non-orthogonal profiles produce a different fingerprint. That is the drift seen earlier, so the harness detects it. The CLI test `arbitrary_rotation_reproduces_the_reference_receipt_natively` pins fingerprint `9de93b23…4f53`, computed by the unmodified Python driver on the same request bytes.

Test runs: `cargo test -p ovg-core -p openvietgis-api-rust --lib`: 12 + 216 passed. `--test spec085_cad_delta_cli`: 5 passed.

**Limits.**
- The Python reference and the native child each call the host's libm for `cos/sin/atan2`. Receipts are therefore compared on the same platform, and receipts persisted by one platform's runtime are not claimed to match another platform's bit for bit (true before this change too).
- Linux has not been run.
- The compatibility adapter remains for the structural deferrals listed in the previous section and for native polyline vertex-cardinality changes.

## Native-XY vertex-count changes (2026-12-02)

When a reviewed GIS edit changes the number of vertices of an LWPOLYLINE, the reference calls ezdxf `set_points(points, "xy")`, which writes a new `90` count and one plain `10/20` pair per vertex, and re-serializes the whole document. `cad_import::native_draft::rewrite_vertices` now does this natively and byte-preservingly. It patches the `90` value and replaces the contiguous vertex block, reusing the file's own group-code lines and line endings. The closure representation (closed flag or a repeated first/last vertex) and every other group stay identical.

It applies only to pure-XY vertex blocks. Blocks with per-vertex widths, bulges or vertex identifiers (`40/41/42/91`), or a non-contiguous layout, still defer to the reference, because `set_points` would silently discard that data. Wide polylines never reach this path anyway: both implementations refuse them at inspection with the same `CAD_WIDTH_UNSUPPORTED` response.

Evidence (`tests/rust-parity/e10_dxf_compat_oracle.py`). These three edits were deferred before this change and now pass every operation, with identical preview and inspection fingerprints and identical reopened geometry:
- a closed triangle gaining a vertex;
- an open 4-vertex polyline losing one, with a 23.7° placement;
- a polygon closed by a repeated vertex gaining one, with VN-2000 placement at 13.5°.

The CLI test `native_polyline_vertex_count_change_rewrites_only_the_vertex_block` asserts the exact output bytes and the continued deferral of a `91` vertex-ID polyline.

## Paper-space records and annotation kinds (Sonnet pass, 2026-12-02) — UNVERIFIED

Source edits only: nothing in this section has been compiled or run (hard constraint of this pass: no cargo, no CI). The ezdxf behaviour below was confirmed with read-only Python probes against ezdxf 1.4.5 in an existing local venv; the Rust code and its tests are unverified.

- **Paper-space entities in ENTITIES.** AutoCAD writes the active paper layout's entities (and its `VIEWPORT`) into the same section. `cad_import::records::read` used to send every drawing containing a `67 1` or non-`Model` `410` record to the compatibility decoder. ezdxf's `EntitySection._build` chooses the layout by owner handle first (`*Model_Space` or `*Paper_Space` block record) and only then by the `67` flag, so the reference never reports these entities. The native reader now reads the `*Paper_Space` block record, skips such records after claiming their handle (duplicate handles still defer) and does not count them. An entity owned by the model block record with `67 1` stays in model space, as in ezdxf (probe). Owner tag must precede the first `100`, the flag must follow it, and neither may repeat; otherwise the record still defers. Model-space entities whose owner is neither block record still defer.
- **IMAGE, WIPEOUT, LEADER, MLINE** are accepted as unsupported rows (handle, type, layer only) when their subclass chain is exactly the one ezdxf writes (`AcDbEntity` plus `AcDbRasterImage`/`AcDbWipeout`/`AcDbLeader`/`AcDbMline`); any other chain defers. Not added on purpose: `ACAD_TABLE` (the reference reports layer `0` regardless of the record), `MULTILEADER`, `3DSOLID`/`REGION`/`BODY`/`SURFACE` and similar kinds, whose reference behaviour on real files was not established.
- Evidence prepared, not executed: Rust unit tests `paper_space_entities_are_skipped_like_ezdxf_modelspace` and `annotation_kinds_with_known_class_chains_are_unsupported_rows`, CLI test `paper_space_records_never_reach_the_model_space_report`, and four new `EXTRAS` families (`image`, `wipeout`, `leader`, `mline`, `paper_space`) in `tests/rust-parity/e10_dxf_compat_oracle.py`. They must be run (Rust tests and the differential harness) before any claim; the harness reports a family as "deferred", never as passed, if the native reader declines it.
- No Python was removed; the compatibility adapter is still required for the other structural deferrals.
