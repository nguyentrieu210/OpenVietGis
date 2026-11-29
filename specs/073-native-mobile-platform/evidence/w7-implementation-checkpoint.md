# W7 implementation checkpoint
Wave 7 source and release tooling candidate; predecessor gates A0/A1/A2/A3 remain open, A4 not authorized, I1 independent. No formal acceptance checkbox modified.

- bebc7b9: fixed extra closing parenthesis in native map Flutter widget after analyzer failure in previous builds. New build still running.
- 22e5e29: ARM64 APK inspector records APK digest, signer, package identity, ZIP and ELF page alignment, per-entry payload hashes; candidate artifact only. Partial Cargo/Pub CycloneDX inventory from actual lock/metadata; no claim full native/Gradle SBOM. No actual approved signing key/AAB/split evidence.
- 552b5c5: reusable exact-commit test suite calls baseline, existing contract, native, raster, encrypted managed host, identity fixture, Dart SDK, plugin and Android workflows. Device capture harness checks installed artifact digest, physical ARM64, page size and collects raw process launch/soak evidence; no actual device supplied. Evidence checker validates 78 parents and 238 leaves; requires exact SHA/artifact hash and checked tasks; no implicit release authorization.
- 665e476: vi/en candidate user guides, iOS I1 gate document, capability profile, security self-review and fail-closed audit. Processing page lint repairs. Gate audit [46172950402](https://github.com/nguyentrieu210/OpenVietGis/actions/runs/46172950402) SUCCESS: 2 test cases, zero accepted leaves, release remains blocked.
- 64079c2: real subprocess kill with acknowledged WAL mutation and uncommitted update, simulated v2->v3 migration preservation fixture; pending native run. QGIS differential runs existing pinned QGIS 3.44.16 reference and actual Rust mobile adapter over checksummed fixture, compares 3 planar algorithms. Integrated suite includes QGIS and triggers on this checkpoint. Pending results.
- This checkpoint adds separate manually dispatched unsigned iOS ARM64/simulator workflow; no Mac/device execution or Apple signing evidence yet.

Verified prior focused evidence: plugin/renderer run 46172400708 SUCCESS, scoped Dart SDK 46172339172 and 46172879596 SUCCESS, GDAL raster host 46172879601 SUCCESS. Not final exact-candidate acceptance. Android Flutter build 46172950166 and native jobs pending at checkpoint.

Matrix check: 78 parent tasks, 238 leaves, 0 formally checked; 235 Android leaves and 3 independent iOS leaves still require complete evidence. Green audit means fail-closed logic works, not 0 implemented functionality or accepted release. T070–T078 remain open. Full security independence, data lifecycle device/fault injection, complete SBOM/NOTICE, locked reproducibility, release-signed APK/AAB, 4/16KiB devices, real QGIS/mobile correctness and complete A0–A4 evidence are required. Current work done directly on draft PR; no parallel agents were launched, no production server changes, no main merge. 

## Cross-SPEC shared project-store v8 pin
- Updated FFI crate and generated Android/iOS Rust host dependency to the same exact SPEC074 project-store source aa715a86ab2599048fe6dec4fea5052349f7dbed. Its additive v8 schema preserves CAD-link bindings and publication records on reopen/backup. Mobile does not yet expose CAD reconciliation; Desktop foreground reconciliation handles subsequent compatible GIS edits. A mobile downgrade to older v7-only kernel cannot reopen a v8 project.
- Actual cargo metadata resolution on dev Linux x86_64 passed with exactly one resolved identity each for ovg-core, ovg-local-storage, ovg-mobile-engine, ovg-mobile-ffi, ovg-processing, ovg-project-store, ovg-spatial and ovg-sync. Local path patches retained; no second project database. Full FRB compilation, generated Android/iOS apps and device backup interoperability still require qualification. No main merge or deployment.

## Cross-SPEC rich CAD link follow-up
- Align the exact project-store dependency with SPEC074 commit 8f5cae68d8fdea234668ed22dba5b677d60473b9 (schema remains v8). Mobile host remains a GIS consumer, not a native CAD editor.
- Fixed Python syntax failure in install-media-provider.py from Android candidate run 46187554596; all infra/mobile Python helper sources passed AST parsing. Full Android generation/build and iOS candidate remain unverified.

## Cross-SPEC v9 CRS and navigation follow-up
- Pin the exact shared SPEC074 store commit 368b3153502602d8b009438b3da6e7ef0a9031a9, additive schema v9. Older v8-only builds must upgrade before opening v9 projects. Mobile preserves CRS/link/navigation metadata but is not a native CAD editor.
- Fix Android host setup failure in workflow 46222603566 ("activity template changed"): recognize the bodyless generated Kotlin FlutterActivity declaration and the empty-brace variant; refuse custom nonempty bodies. Regex fixtures and all Python helpers passed syntax checks. Actual Flutter host build and iOS remain pending.

## Shared schema v10 and Flutter analysis
- Pin shared Desktop store commit 88de4278730bbdf8d5d12c8505c5268378735d45 for additive v10 deduplicated CAD restoration payloads and native command receipts. Mobile shares the store reader/integrity and migration, not a CAD editor. Desktop store regression and mobile-host shared-kernel unit test passed; Android/iOS app builds remain pending.
- Workflow 46224678003 passed generated Kotlin host setup and typed bindings; failed at ten informational Flutter analyzer lints. Fixed braces, interpolation and package imports at the reported locations without disabling lint checks. No local Flutter installation, so re-run actual analyze/tests on candidate CI.

## Portable snapshot dependency alignment
- Pin shared Desktop store commit 5cb6813b6532943fbf549828c37b78f9a7ded22c (same schema v10). Apply matching local-store writable file sync + Unix-only directory fsync to the Mobile source used by generated-host dependency patches, retaining atomic no-clobber publication. Desktop Linux actual LAZ/storage regression tests passed; Windows and Android/iOS require candidate CI.

## Android CameraX permission compile gate
- CI 46227378037 passed unified Rust graph/tests/build, Flutter analyzer/tests and reached Android Kotlin compilation. APK build failed at CameraCaptureActivity.kt:64:48: Array<out String> cannot be passed to AndroidX ComponentActivity's Array<String> callback. Replace legacy requestPermissions override with lifecycle-aware AndroidX ActivityResultContracts.RequestPermission launcher, retaining pending-capture ownership, finished/destroyed checks, denial cleanup and FLAG_SECURE. Actual APK rerun required; no local Kotlin/Android toolchain qualification.

## Cross-SPEC schema v11 alignment
- Pin all three Mobile build entry points to shared Desktop store d0e639e1aa00c65250f256490a05fb315631bdd0. Schema v11 adds bounded opaque tiles3d asset payload compatibility, preserving existing physical tables and migration history. Mobile preserves assets in backup/reopen; it does not implement a 3D Tiles renderer. Previous Android ARM64 debug APK run 46228979285 passed; the new shared-store pin requires a fresh Android/iOS qualification. Root CI on the preceding candidate still has unrelated Rust format, E07 parity, Python validation and strict UI typecheck failures; not waived.
