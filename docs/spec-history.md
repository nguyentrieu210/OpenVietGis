# Historical OpenVietGIS specifications — immutable reference

On **2026-12-02**, the project retained two active specifications under `specs/`: 084 (unified Frontend) and 085 (Unified Rust Native Backend and Identity/Kanidm). This is a documentation consolidation, not a claim that all prior features or acceptance criteria have been implemented.

- **Pinned baseline:** `e58dc615d81dc967cc2416e16531cc0b98fd5ddb` — https://github.com/nguyentrieu210/OpenVietGis/tree/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs
- **Safety/rollback branch:** https://github.com/nguyentrieu210/OpenVietGis/tree/archive/specs-before-084-20261202/specs
- **Archived content:** 78 historical directories, 964 files. No production database or deployed code was removed by this tree cleanup.
- **Legacy specifications:** original requirements, decisions, matrixes and evidence remain retrievable by Git commit; any previously accepted security, tenant isolation, CRS, revision, plugin, data and engine obligations remain applicable until explicitly superseded through approved architecture change.

## Active, machine-readable inputs relocated out of historical SPEC folders
- [`contracts/openapi/`](../contracts/openapi): SDK/OpenAPI source contracts, including the [application session contract](../contracts/openapi/auth-session-api.yaml) that carried forward the PR #160 integration.
- `contracts/permissions/permission-registry.md`: authorization permission contract.
- `contracts/runtime/engines/e01.json` ... `e18.json`: frozen API operation inventory for Rust parity gates.
- `fixtures/rust-platform/e13-fixtures.json` and `fixtures/photogrammetry/soil-uav-20-camera-centres.csv`: Rust/offline and photogrammetry test inputs.
- `tests/fixtures/legacy-mobile/`, `tests/fixtures/legacy-qgis/`, `tests/fixtures/legacy-frontend/` and `fixtures/product-inventory/`: matrices/fixtures required by legacy regression tools.

At archive cutover, the transition notes tracked PR #160's session contract and PR #157's inherited UI dependencies. [PR #160](https://github.com/nguyentrieu210/OpenVietGis/pull/160) was merged. The session contract is now maintained under `contracts/openapi/`. Evidence in the historical archive applies to its recorded revision and environment.
On integration of the Backend branch, both independently authored SPEC 085 scopes were consolidated into `specs/085-native-identity-kanidm/spec.md` (Part A: identity; Part B: Backend Revision 2). The original Backend specification is preserved at commit 670366d2. This retains exactly two active SPEC directories without weakening either scope.

## 2026-12-06 update — Rauthy identity, Open Core & SPEC 086–099 integration

- **Identity authority:** Rauthy (`OPENVIETGIS_OIDC_PROVIDERS` key `rauthy`) is the sole identity provider in source; historical directory/spec references to `Kanidm` or `Keycloak` are kept strictly for traceability and file-path stability.
- **Unified frontend & Python API retirement:** `apps/frontend/` is the sole React/TypeScript frontend (replacing `apps/web-next/`), and `apps/api-rust/` + `crates/` serve all HTTP endpoints (`apps/api/` retains SQL migrations only).
- **SPEC 086–099 integrated onto `main`:** Added end-to-end VN-2000 vector workflows, production raster/terrain (`ovg-terrain`), Desktop GIS parity, 31 vector analysis tools, OGC server publishing (`090`), multi-format `ovg-formats` (`091`), data rules/field calculator (`092`), Rust PDF/symbol cartography (`093`), point-cloud 3D analytics (`094`), and Desktop UAV photogrammetry (`096–099`). See [`specs/README.md`](../specs/README.md) for the active table and qualification caveats.
- **Licensing model:** Adopted **AGPL-3.0-or-later Core + Open Core Enterprise modules + Dual-Licensing** ([`LICENSING.md`](../LICENSING.md), [`CLA.md`](../CLA.md)).
