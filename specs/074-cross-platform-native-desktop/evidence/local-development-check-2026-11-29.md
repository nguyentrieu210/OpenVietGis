# Local desktop development checks — 2026-11-29

## Scope and revision

- PR: #104, `074-cross-platform-native-desktop`.
- Test source before this change: `37e430fc851254ed80bd8845ee5f418f6441fc12`.
- PR head observed afterward: `67d14df598b987830d440191c78e01cd0236e326`.
- These local runs exercised the working tree changes based on the former revision. They are development evidence only, not acceptance evidence for an immutable PR SHA. Exact-SHA CI and integrated acceptance remain required.
- Host: Windows x64. Rust stable and Rust 1.85.1 (MSVC). Node `24.20.0`, pnpm `12.21.0`; repository CI pins Node 26.

## Results

- Desktop tooling: `cargo test --locked --manifest-path infra/desktop/tooling/Cargo.toml` — exit 0, 9 passed. Repeated with Rust 1.85.1 — exit 0, 9 passed.
- Desktop frontend targeted regression: eight Vitest files — exit 0, 37 passed.
- Browser and desktop web production builds — exit 0. Desktop build used `VITE_OVG_DESKTOP=1`. Node 24 emitted the repository's Node >=26 <27 engine warning, so pinned-runtime CI is still needed.
- Desktop Tauri suite: `cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml` — exit 0, 79 passed, 5 ignored. The ignored tests require packaged native CAD/GPU assets.
- Desktop Tauri build: `cargo build --locked --manifest-path apps/desktop/src-tauri/Cargo.toml` — exit 0 on Windows x64.
- Cargo metadata and Rust native-graph check — exit 0, 508 active packages; no prohibited backend/Flutter crates or duplicate OVG crate identities.
- Desktop UI launch: standalone project picker rendered with “Chọn hoặc tạo dự án, không cần tài khoản.” This was a launch smoke only; no project fixture was created or edited.
- `git diff --check` — exit 0.

## Known failures and gaps

- `cargo test --locked --manifest-path crates/ovg-project-store/Cargo.toml` — 19 tests passed before `tests/encrypted_media.rs::authenticated_media_atomic_migration_backup_and_wrong_key` failed on Windows with `PermissionDenied` at directory `sync_all()` in the pinned shared SPEC 073 storage crate. The shared dependency was not modified; resolve with its integration owner and verify on an approved runner.
- No approved separate build runner is connected in this session. VPS1 is deploy-only under repository policy.
- No Linux/macOS runs, real isolated PostGIS tests, packaged CAD handshake, signed installers, accessibility/security/fuzz qualification, benchmarks, or full integrated CI were completed here.
- SPEC 074 tasks and acceptance criteria remain open; this note does not close any task or gate.
