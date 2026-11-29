# Local checks on the desktop tooling change — 2026-11-29

## Candidate

- Pull request: #104, kept open and in Draft.
- Exact candidate SHA: `f4d4fea61dfa08665845e1c03daad3d6fa523cc2`.
- Host: Windows x64. Rust 1.85.1 and stable MSVC toolchains.
- Node was `24.20.0`; pnpm was `12.21.0`. The repository requests Node `>=26 <27`, so local JS results do not replace pinned Node 26 CI.

## Passed

- `cargo +1.85.1 fmt --manifest-path infra/desktop/tooling/Cargo.toml -- --check` — exit 0.
- `cargo +1.85.1 test --locked --manifest-path infra/desktop/tooling/Cargo.toml` — exit 0, 9 passed.
- `corepack pnpm@12.21.0 install --frozen-lockfile` — exit 0; reported the Node engine mismatch above.
- `VITE_OVG_DESKTOP=1 corepack pnpm@12.21.0 --filter @openvietgis/web-next build` — exit 0; TypeScript, Vite and offline shell generation completed. Existing chunk-size and `use client` bundling warnings were emitted.
- `cargo +stable metadata --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --format-version 1` — exit 0.
- Rust `check-native-graph` on that metadata — exit 0; no denied backend/Flutter crates or duplicate OVG crate identities.
- `cargo +stable test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml` — exit 0, 79 passed, 5 ignored (packaged native CAD/GPU qualification).
- `cargo +stable build --locked --manifest-path apps/desktop/src-tauri/Cargo.toml` — exit 0.

## Not passed or not run

- GitHub Actions and combined status had no runs/statuses for this SHA when checked. The separate approved runner requested by the user is not connected; VPS1 cannot compile/test under repository policy.
- The Windows project-store test previously failed at the pinned SPEC 073 shared crate's directory `sync_all()` with `PermissionDenied`; see [local development checks](local-development-check-2026-11-29.md). Shared storage code was left unchanged.
- The ignored CAD/GPU tests, real isolated PostGIS, CAD sidecar packaging handshake, Linux/macOS builds, signed installers, security/fuzz, performance and full integrated acceptance remain outstanding.
- SPEC 074 task checkboxes and A1–A8 acceptance remain open. This evidence does not close those gates.
