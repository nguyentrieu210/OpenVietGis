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

## Follow-up on exact SHA `314eba1d7b4db8a74019b8dad55424d4100b9f43`

- `corepack pnpm@12.21.0 --filter @openvietgis/web-next exec vitest run src/desktop/transport.test.ts` — exit 0, 1 file and 6 tests passed. Added coverage for rejecting invalid/oversized resource IDs before IPC, response byte limits, and cancellation of an in-flight read.
- `corepack pnpm@12.21.0 --filter @openvietgis/web-next exec tsc --noEmit` — exit 0.
- Both commands ran on Windows x64 with Node `24.20.0` and emitted the repository engine warning (`>=26 <27`). These focused checks do not qualify the Node 26 CI gate or close SPEC 074 acceptance.
- `git diff 1f5ea0c0dfe0130459227ecc344cc9b273fd17b8 HEAD --check` — exit 0; the code change is limited to the two new transport tests.

## Windows CAD sidecar build and handshake — code SHA `314eba1d7b4db8a74019b8dad55424d4100b9f43`

- Pinned source: OpenVietCAD `3e738a2447d0cccf196f3b0f81823cd6a3e1d62d`, clean tracked worktree, Windows x64, stable MSVC toolchain.
- `cargo +stable build --release --locked --bin OpenCADStudio` — exit 0 after 109 minutes. Binary: `target/release/OpenCADStudio.exe`, 265,688,576 bytes, SHA-256 `afeb08e165e1cfe4e052a81874ae9ed0ab0fe29f71685b206c937b86ea16941f`. Upstream emitted warnings; no compile errors.
- `cargo +stable run --locked --manifest-path infra/desktop/tooling/Cargo.toml -- package-cad-sidecar --source <pinned-source> --binary <binary> --resource-root <temp-resource-root>` — exit 0; generated pinned manifest, license and source pointer.
- `cargo +stable run --locked --manifest-path infra/desktop/tooling/Cargo.toml -- verify-cad-package --resource-root <temp-resource-root>` — exit 0; verified manifest digest and license/source metadata, then launched the packaged binary in a temporary directory with restricted environment and validated its bounded stdio `--serve` ready/state handshake.
- This qualifies a local Windows binary build and package handshake only. It does not qualify a Tauri installer, signing, upgrade/rollback, malware/security review, CAD editing workflows, or macOS/Linux packages; those acceptance gates remain open.

## Desktop frontend regression — code SHA `314eba1d7b4db8a74019b8dad55424d4100b9f43`

- `corepack pnpm@12.21.0 --filter @openvietgis/web-next exec vitest run src/desktop` — exit 0, 9 files and 40 tests passed, including transport, resource scheduler, point streaming, local tiles and desktop layout tests.
- Windows x64 / Node `24.20.0`; repository engine warning requires Node `>=26 <27`. The targeted suite does not replace pinned-runtime CI or integrated browser/WebView/platform acceptance.

## Desktop dependency security and license audit — code SHA `314eba1d7b4db8a74019b8dad55424d4100b9f43`

- Installed the repository-pinned `cargo-deny 0.22.1` with `cargo +stable install cargo-deny --version 0.22.1 --locked` — exit 0.
- Root workspace `cargo +stable deny check all` — exit 0 (`advisories ok, bans ok, licenses ok, sources ok`). This scans the root Rust workspace, not the standalone Tauri graph.
- Desktop graph `cargo +stable deny --manifest-path apps/desktop/src-tauri/Cargo.toml --config deny.toml --locked --all-features check all` — exit 1. Advisory and license subchecks fail; Git sources are rejected because the repo policy has an empty `allow-git` list. Separate `check advisories` exited 1; `check licenses` exited 4.
- `cargo tree --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --all-features -e features -i libsqlite3-sys` confirms `libsqlite3-sys 0.30.1` with `bundled`, through `rusqlite 0.32.1`. The graph includes the pinned SPEC 073 Git crates at `b5b58ca7096735bb6460b21df925e86695e47184` and the local project-store crate. RustSec RUSTSEC-2026-0459 reports bundled SQLite before 3.54.0 can expose uninitialized page-cache memory when a crafted database and sibling WAL are opened; patched `libsqlite3-sys` is 0.39.0+, which declares Rust 1.88, and rusqlite 0.41 declares Rust 1.89. See [RustSec RUSTSEC-2026-0459](https://rustsec.org/advisories/RUSTSEC-2026-0459.html).
- The desktop graph also contains exact-pinned `zip 2.4.2`, required by both the desktop and pinned `ovg-mobile-engine`. `cargo deny check advisories` reports ZIP advisories RUSTSEC-2026-0367/-0368/-0369/-0429/-0545/-0548. Static call-site search found no `ZipArchive::extract`, `ZipStreamReader` or `.extract()` calls in the desktop/store source; the AES feature is not enabled. Those API-specific advisories are not asserted as directly exploitable through current call sites, but the pinned dependency still fails the configured advisory gate and requires owner review/update. See [RustSec RUSTSEC-2026-0369](https://rustsec.org/advisories/RUSTSEC-2026-0369.html), [RUSTSEC-2026-0429](https://rustsec.org/advisories/RUSTSEC-2026-0429.html), [RUSTSEC-2026-0545](https://rustsec.org/advisories/RUSTSEC-2026-0545.html) and [RUSTSEC-2026-0548](https://rustsec.org/advisories/RUSTSEC-2026-0548.html).
- Desktop license check rejects transitive `CC0-1.0`, `MPL-2.0` and `CDLA-Permissive-2.0` packages because they are not explicitly approved in `deny.toml`. Git-source check also rejects the internal SPEC 073 pin and external renderer/CAD Git dependencies. No allowlist or advisory exception was added; redistribution/compatibility review and shared dependency approval are unresolved.
- These findings keep T004/T025/T029 and integrated release acceptance open. Changing SPEC 073-owned shared storage/engine pins or legal allowlists requires the appropriate integration/security review; no shared source or policy file was modified by this audit.

- Repeated the full desktop deny check with explicit target overrides `x86_64-unknown-linux-gnu`, `x86_64-pc-windows-msvc`, and `aarch64-apple-darwin`; each exited 13. All three report advisory IDs RUSTSEC-2026-0367/-0368/-0369/-0429/-0459/-0545/-0548, rejected licenses and unapproved Git sources. Linux had 7 rejected license packages; Windows/macOS had additional target-specific rejections. The per-target checks are dependency-graph audits only, not platform builds.

## GeoPackage sidecar isolation and desktop Rust tests — code SHA `8077521b357cf29ddc8ced69f4a3d4b31c261871`

- `cargo +stable test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml gpkg_import::tests::checkpointed_copy_rejects_sqlite_sidecars -- --exact` — exit 0; 1 passed, 0 failed, 84 filtered. It verifies bounded private copying and refusal when `-wal`, `-shm`, or `-journal` siblings exist.
- `cargo +stable test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml` — exit 0 on Windows x64; 80 passed, 5 ignored, 0 failed. The 5 ignored tests still require packaged CAD/GPU qualification. Compilation emitted 11 warnings in existing desktop code.
- Mitigation: user-selected GeoPackage catalog, import and direct-read routes now copy only a bounded main database into an app-private temporary file before SQLite opens it; source sidecars are rejected before/after copy, and direct reads stop if the source changes or gains a sidecar. Snapshot restore already used a private copy and sidecar rejection.
- This closes the external GeoPackage/WAL opening path on this desktop candidate. It does not patch `libsqlite3-sys 0.30.1` in the shared SPEC 073 storage graph; cargo-deny advisory results for shared dependencies, license review, Git source approvals, and cross-platform package/release gates remain open.
