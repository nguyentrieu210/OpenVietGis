# OpenVietGIS Architecture

OpenVietGIS is a platform-first monorepo. Governance lives in the Constitution, replaceable
technical decisions live in ADRs, feature intent lives in Spec Kit artifacts, and runtime behavior
lives in source code.

## Ownership boundaries

The following paths are canonical. Keep existing package names and public interfaces stable;
move implementation only with its imports, tests, assets and build references updated together.

| Directory | Ownership |
| --- | --- |
| `apps/api-rust/`, `apps/mcp-rust/` | Rust HTTP and MCP application entry points. |
| `apps/api/` | SQL schema history under `migrations/sql`, applied by `ovg-migrate`. |
| `apps/mcp/` | Operator documentation for the MCP binaries. |
| `crates/` | Reusable Rust platform engines, storage, sync, processing, multi-format I/O (`ovg-formats`), terrain (`ovg-terrain`), native adapters and FFI. |
| `packages/client-sdk/`, `packages/dart-sdk/`, `packages/plugin-sdk/`, `packages/flutter-plugin-sdk/` | Public client and extension interfaces. |
| `modules/` | Vertical business modules; depend on public platform interfaces. |
| `providers/`, `integrations/` | Replaceable processing providers and external product connectors. |
| `infra/`, `tools/` | Deployment definitions and development/build tooling, not canonical engine source. |
| `tests/`, `fixtures/`, `docs/`, `specs/` | Cross-platform evidence, test data, documentation and the [specification index](../specs/README.md) covering 084–103, including historical integration records. |

See the [Vietnamese source guide](ban-do-ma-nguon.md) for a path from the map client to the server.

## Backend distribution

The GIS repository ships the API, MCP binaries, migrations and reusable Rust engines.
The public SDKs and signed plugin fixtures remain contract consumers. The application
hosts and UI packages from commit `0c49d37` are retired here. `apps/web/` was retired by SPEC 066.
SPEC 084 remains the historical client baseline. Client acceptance requires a separately
tested host. The API cannot render a map editor, complete a browser invitation or display
a consent prompt on its own. The optional CAD relay needs separately verified assets
via `OVG_CAD_RELAY_DIR`.

The server uses Rust 1.89.0 and bundled SQLite. Independent workspaces preserve
SQLCipher isolation. Storage, identity, ACLs and sync keep the SPEC 085 contracts.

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

Clients consume the API contracts and supply their own workspace. The server
enforces CRS and geometry validation independently of any client calculation.
The map symbol compatibility fixture in `apps/api-rust/src/cartography/symbol-catalogue.json`
records the marker paths, fills and line patterns from the former Web application.

Official module discovery is an adapter responsibility: Rust module registration lives under `crates/ovg-module-sdk` and `apps/api-rust/src/state.rs`, and generic browser discovery lives in the respective extension registry. Domain code must not import transport or persistence frameworks. Reusable frontend runtime packages cannot depend on application internals; test fixtures may exercise applications.
These constraints are checked by `ovg-ops check-architecture` as part of the
existing CI architecture gate. The static check is not a substitute for
security review or real runtime acceptance.

See [Spec 033](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/033-core-standardization/spec.md) and
[implementation evidence](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/033-core-standardization/AUDIT.md).
