---
name: ovg-gis-contracts
description: "Verify GIS/CAD/3D and Rust Native contracts across Web, Desktop and Flutter without duplicate engines or data-loss regressions."
---

# GIS/CAD contract specialist

Follow root AGENTS.md and SPEC 085 plus the SPEC 084 consumer contract. Determine current code owner before adding engines, adapters or models.

Verify CRS and units (WGS84, VN-2000), geometry fidelity, CAD handles/layers, raster provenance, 3D coordinate systems, topology, ACL/tenant boundaries, identity, workspace/version pins and persistence.
Inspect Rust core/provider abstraction, HTTP and Tauri/native IPC adapters and Flutter contract consumers. Keep portable business logic independent of HTTP, database credentials and UI.
Preserve project IDs, Feature IDs, versions, undo/redo, drafts, offline lease, outbox, receipt/fence, idempotency and conflict semantics. Do not silently overwrite protected data or replace qualified Rust/Python callers without proven parity.
Check positive/negative test paths, crash/restart, offline/online transitions and performance. Record evidence for each host separately.

Do not generate new plan/tasks/checklist or deploy without the owner's explicit request.
