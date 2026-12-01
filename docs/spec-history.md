# Historical OpenVietGIS specifications — immutable reference

On **2026-12-02**, the project retained two active specifications under `specs/`: 084 (unified Frontend) and 085 (Unified Rust Native Backend and Identity/Kanidm). This is a documentation consolidation, not a claim that all prior features or acceptance criteria have been implemented.

- **Pinned baseline:** `e58dc615d81dc967cc2416e16531cc0b98fd5ddb` — https://github.com/nguyentrieu210/OpenVietGis/tree/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs
- **Safety/rollback branch:** https://github.com/nguyentrieu210/OpenVietGis/tree/archive/specs-before-084-20261202/specs
- **Archived content:** 78 historical directories, 964 files. No production database or deployed code was removed by this tree cleanup.
- **Legacy specifications:** original requirements, decisions, matrixes and evidence remain retrievable by Git commit; any previously accepted security, tenant isolation, CRS, revision, plugin, data and engine obligations remain applicable until explicitly superseded through approved architecture change.

## Active, machine-readable inputs relocated out of historical SPEC folders
- `contracts/openapi/*.yaml`: SDK/OpenAPI source contracts, including the identity contract used by PR #160.
- `contracts/permissions/permission-registry.md`: authorization permission contract.
- `contracts/runtime/engines/e01.json` ... `e18.json`: frozen API operation inventory for Rust parity gates.
- `fixtures/rust-platform/e13-fixtures.json` and `fixtures/photogrammetry/soil-uav-20-camera-centres.csv`: Rust/offline and photogrammetry test inputs.
- `tests/fixtures/legacy-mobile/`, `tests/fixtures/legacy-qgis/`, `tests/fixtures/legacy-frontend/` and `fixtures/product-inventory/`: matrices/fixtures required by legacy regression tools.

Before merging PR #160, reconcile its still-open edit to `specs/002-identity-organization-tenancy/contracts/auth-session-api.yaml` with canonical `contracts/openapi/auth-session-api.yaml`, so the deleted SPEC 002 folder is not reintroduced. Likewise review PR #157's inherited UI dependencies. The historical archive is not a production acceptance record.
On integration of the Backend branch, both independently authored SPEC 085 scopes were consolidated into `specs/085-native-identity-kanidm/spec.md` (Part A: identity; Part B: Backend Revision 2). The original Backend specification is preserved at commit 670366d2. This retains exactly two active SPEC directories without weakening either scope.
