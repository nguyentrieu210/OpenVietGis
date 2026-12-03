# OpenVietGIS active specifications

**Current active specification set:** [SPEC 084 — Unified Frontend](084-product-architecture/spec.md) and [SPEC 085 — Unified Rust Backend & Identity/Rauthy](085-native-identity-kanidm/spec.md).

The 78 historical spec directories and their 964 files are preserved in Git history at `e58dc615d81dc967cc2416e16531cc0b98fd5ddb` and the read-only archive branch `archive/specs-before-084-20261202` (https://github.com/nguyentrieu210/OpenVietGis/tree/archive/specs-before-084-20261202/specs). Their removal from the current tree **does not repeal** accepted data/security/CRS/compatibility constraints or imply that previous capabilities were delivered. Review historical acceptance on the pinned commit when required by SPEC 084.

Runtime OpenAPI and permission contracts now live under `contracts/`. Frozen route inventories and legacy matrices used by regression tools live under `contracts/runtime/`, `fixtures/`, and `tests/fixtures/`. Do not put active build inputs under historical SPEC documentation paths.
