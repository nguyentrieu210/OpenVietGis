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
