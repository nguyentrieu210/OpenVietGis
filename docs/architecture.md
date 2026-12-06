# OpenVietGIS Architecture

OpenVietGIS is a platform-first monorepo. Governance lives in the Constitution, replaceable
technical decisions live in ADRs, feature intent lives in Spec Kit artifacts, and runtime behavior
lives in source code.

## Ownership boundaries

The following paths are canonical. Keep existing package names and public interfaces stable;
move implementation only with its imports, tests, assets and build references updated together.

| Directory | Ownership |
| --- | --- |
| `apps/frontend/` | Sole React frontend for Web and Desktop; application composition and browser adapters (unified from `apps/web-next/` under SPEC 084). |
| `apps/desktop/` | Native Tauri host, IPC and managed desktop host; no second frontend. |
| `apps/mobile-flutter/` | Flutter application composition and device adapters. |
| `apps/api-rust/`, `apps/mcp-rust/` | Rust HTTP and MCP application entry points. |
| `apps/api/` | SQL schema history under `migrations/sql`, applied by `ovg-migrate`. |
| `apps/mcp/` | Non-Python MCP assets only (partner plugin and browser smoke scripts); the server is `apps/mcp-rust`. |
| `crates/` | Reusable Rust platform engines, storage, sync, processing, multi-format I/O (`ovg-formats`), terrain (`ovg-terrain`), native adapters and FFI. |
| `packages/design-tokens/` | Canonical design definitions and generated platform tokens. |
| `packages/ui-react/`, `packages/ui-flutter/` | Platform-specific component implementations sharing the design standard. |
| `packages/spatial-workspace/` | Reusable spatial workspace and renderer contracts. |
| `packages/client-sdk/`, `packages/dart-sdk/`, `packages/plugin-sdk/`, `packages/flutter-plugin-sdk/` | Public client and extension interfaces. |
| `modules/` | Vertical business modules; depend on public platform interfaces. |
| `providers/`, `integrations/` | Replaceable processing providers and external product connectors. |
| `infra/`, `tools/` | Deployment definitions and development/build tooling, not canonical engine source. |
| `tests/`, `fixtures/`, `docs/`, `specs/` | Cross-platform evidence, test data, documentation and active specifications (`084–099`, indexed in `specs/README.md`). |

Within `apps/frontend/src/`, group cohesive features with their adapters and local tests.
The geometry measurement family now resides in `geometry/` (including its worker and
WASM artifact); the Rust kernel source resides in `crates/ovg-spatial/wasm/` and the
existing reproducible build entry point remains in `tools/geometry-wasm/`.

`apps/web/` was retired by SPEC 066; historical specs retain the original paths.
See [legacy frontend history](archive/legacy-frontend-history.md).

Source layout within applications:

- Web: `src/geometry/`, `editing/`, `cad/`, `attributes/`, `cartography/`, `symbology/`,
  `point-cloud/`, `raster/`, `processing/`, `transfer/`, `terrain/`, `navigation/`,
  `georeference/`, `collaboration/`, `plugins/`; keep app entry points, integration and
  workbench shell paths stable while active UI work converges. Feature-local tests and
  styles follow their implementation. Cross-feature fixtures remain under `src/fixtures/`.
- Desktop: `src-tauri/src/{cad,data,project,processing,platform}/`; `main.rs` owns
  module assembly, preserving Rust module identities and IPC contracts.
- Mobile: `lib/features/{cloud,attributes,processing,search,survey,map,workspace,ai}/`;
  `main.dart` owns shell composition and generated Rust bridge paths remain unchanged.
- Shared packages and Rust crate roots retain established public exports, package names,
  generated contracts and workspace boundaries. Do not rename stable paths merely for
  cosmetic symmetry. Existing Python migration and compatibility paths are preserved.

The native hosts now declare in-repository path dependencies for the shared mobile,
project-store and managed crates. Plain SQLite consumers pin the same rusqlite version;
the Desktop managed SQLCipher host remains independent. The Mobile managed candidate
explicitly opts into SQLCipher using that same SQLite ABI; default Mobile builds do not. Native candidates
use Rust 1.89.0 or a compatible newer toolchain. The server workspace builds with pinned
Rust 1.89.0. Its Rust API and webhook relay share the same lockfile-pinned, bundled
SQLite to avoid the vulnerable SQLite in Debian Bookworm. The Desktop managed host keeps
its separate SQLCipher linkage. Independent workspaces remain intentional. A common checkout is not
proof of a qualified resolved dependency graph; native build and runtime evidence is required. Do not remove
legacy runtime or migration directories based solely on their names.

## Allowed dependency direction

```text
UI -> client/application contracts -> application/domain ports -> infrastructure adapters

vertical module -> public Core/platform contract
Core/platform   -X-> vertical module
```

Core must build and run when `modules/` is empty or absent.

## Artifact roles

- `docs/product.md`: product intent, target workflows, release outcomes, and decisions still due.
- `ROADMAP.md`: stable capability IDs, scope boundaries, dependencies, milestones, feature status,
  and links to the feature specifications; provisional future labels are not implemented features.
- `.specify/memory/constitution.md`: non-negotiable project laws.
- `docs/adr/`: consequential but replaceable technical decisions.
- `specs/`: active WHAT/WHY requirements for SPEC 084 (Frontend/Product) and SPEC 085 (Rust Identity). Historical specs are pinned at Git branch `archive/specs-before-084-20261202`; live machine-readable contracts and regression fixtures live outside the specs tree.
- runtime source: implementation only.

Before creating a feature, read [Product](product.md) and its entry in the [Roadmap](../ROADMAP.md).
New feature specs link their roadmap entry in Input/summary and the roadmap links back to the spec.
Specs 001 and 002 have companion `roadmap-reference.md` files so traceability does not rewrite their
accepted/in-progress requirements. Product/roadmap changes do not silently supersede the Constitution,
Accepted ADRs, or feature acceptance criteria. See the roadmap for isolated parallel agent work.

## Extending architecture rules

Add an automated boundary rule only when a real ownership boundary exists and a violation would be
costly or difficult to detect in normal review. Each new rule must:

1. name the owning and downstream areas;
2. include one controlled failing fixture and one valid fixture;
3. ignore generated/vendor content such as `node_modules`, virtual environments, and build output;
4. produce an actionable source path in its diagnostic.

Do not create rules for empty future packages.

## Spec 001 boundary

Spec 001 proves the architecture runway only. It does not implement map rendering, GIS editing,
production identity, tenant billing, field/offline behavior, processing, or House Numbering.
Future folders/services are created only when their first real feature needs them.

After the Spec 002 P1 browser gate, migration 0005 retires the disposable FoundationSampleRecord.
The real tenant Project slice now exercises the same create/read, process restart and persistent
browser acceptance path. Health endpoints, dependency boundaries and historical R001 evidence
remain available; the retired sample data is not a product domain or a migration target.

## Core boundary standardization (Spec 033)

The canonical frontend is `apps/frontend/`. The former parallel `apps/web/` and `apps/web-next/` paths have been consolidated; application-specific workbench code remains in `apps/frontend/` while reusable snap, CRS/session and engine contracts live in `spatial-workspace` or `client-sdk`. Shared browser calculations do not replace authoritative backend CRS/geometry validation.

Official module discovery is an adapter responsibility: Rust module registration lives under `crates/ovg-module-sdk` and `apps/api-rust/src/state.rs`, and generic browser discovery lives in the respective extension registry. Domain code must not import transport or persistence frameworks. Reusable frontend runtime packages cannot depend on application internals; test fixtures may exercise applications.
These constraints are checked by `ovg-ops check-architecture` as part of the
existing CI architecture gate. The static check is not a substitute for
security review or real runtime acceptance.

See [Spec 033](../specs/033-core-standardization/spec.md) and
[implementation evidence](../specs/033-core-standardization/AUDIT.md).
