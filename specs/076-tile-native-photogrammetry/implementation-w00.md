# SPEC 076 Revision 2 — Wave 00 implementation checkpoint

Status: PARTIAL; all real photogrammetry capabilities remain disabled. The full 16-document Revision 2 kit is not yet imported in this branch; this is an implementation checkpoint, not a replacement.

## Pinned platform inputs
- Desktop 074 base: 1fe44b3457090ceef2320fa1f364bbaf43ea7307.
- Mobile 073 observed branch tip: 245651a016bb0fa059205516d5dedad8ed43f003. Desktop itself pins b2c7a1fcbf80ae0da70a4c8e495efd25f2cb3517 for shared engine/storage/spatial dependencies; do not silently repin.
- Plugin 075 observed tip: 62368bea3050037c48b9fe692ffce3cbec4f5fea. Not merged or assumed accepted.
- main observed: a4ae85a5e3d956de1870dcf65ff3fb21da7f0367. PR must initially target 074, not main, to avoid importing unrelated changes.

## ADR proposal and ownership
Reuse React/Tauri and existing data plane, project store and local runtime. Place provider protocol in ovg-processing (existing serde dependencies; no new lockfile or independent authoritative storage). Desktop bridge must expose typed commands, opaque handles, project asset references and bounded data-plane reads. No arbitrary shell/SQL or raw file paths from UI. Linux and Windows CPU worker prototypes exist; only the Windows sparse path has a manual candidate smoke. Integrated Desktop IPC, provider packaging and release qualification remain open. Host verifies signatures/licenses and artifact digest, owns grant and lease registry, performs actual resource admission and OS containment. Protocol validation alone does not enforce process limits or sandboxing. No network by default; remote worker requires explicit opt-in.

## W00 status
| Task | State | Evidence or remaining gate |
|---|---|---|
| T01 | partial | pinned inputs and proposed ADR; reconcile dependencies and review adapter |
| T02 | partial | typed negotiation and 229 photogrammetry unit tests pass at `fc1c554`; full operation contracts and real provider integration remain open |
| T03 | blocked | no rights-cleared real flight fixture, approved pinned provider pack, GPU dense run/VRAM peak, or independent accuracy baseline; the synthetic panorama CPU smoke does not satisfy these gates; VPS remains deploy-only |
| T04 | open | inventory exact packages, models, SPDX, hashes and license approvals |
| T05 | partial | Windows CPU sparse worker now ran on the rights-cleared synthetic panorama subset and emitted a valid COLMAP model; offline IPC/data-plane preview, sandbox qualification and failure tests remain open |
| T06 | partial | benchmark contract below; rights-cleared dataset and real baseline needed |
| T07 | partial | opaque handle and lease checks; host grant enforcement and malicious inputs still required |
| T08 | partial | release owner lanes and disabled-by-default policy below; no production capability advertised |
| T09 | open | verify legacy projects and rollback byte equality; no migrations introduced |

## Qualification contract
Measure same fixture hashes, machine, driver, OS, GSD, controls, quality and output extent on baseline and candidate. Report wall time, RSS and VRAM peaks, scratch/output bytes, XY/Z independent checkpoint error, nodata, seam residual, reconstruction completeness; record failures and cold/warm runs separately. No synthetic benchmark presented as real. COLMAP sparse/dense and native GPU providers must be independently qualified per operation, hardware and license. Windows reference is mandatory for desktop vertical slice. Do not mark W00 complete or enable processing flags until real evidence passes.

## Targeted verification — 2026-11-29
- Candidate source SHA: `fc1c554cb9b9a6b70b236a835e1801a7f80a21f6`.
- `cargo test --locked -p ovg-processing --lib photogrammetry -- --test-threads=2` — exit 0 after the Windows path fix; 230 passed, 0 failed, 10 filtered; 10 compiler warnings. Test IDs are the `photogrammetry::*` unit tests. This does not qualify an external provider or real imagery.
- `pnpm --filter @openvietgis/web-next build` — exit 0; TypeScript, Vite production bundle and offline shell generation passed. Local Node was 24.22.3 while the project requires Node 26, so CI remains authoritative for the supported runtime.
- `git diff --check` — exit 0; smoke hashes and results are retained in `evidence/tartanair-v2-windows-cpu-smoke.txt`.
- Windows MSVC host `x86_64-pc-windows-msvc`, Rust 1.85.1: `cargo test --locked -p ovg-processing --lib photogrammetry::windows_worker::tests -- --nocapture` — exit 0; 2 passed, 0 failed, 238 filtered; 10 existing warnings. The `windows_plan_paths_are_bound_to_staging_root` test covers the corrected `/work` mapping and traversal rejection.
- `cargo run --locked -p ovg-processing --example tartanair_windows_smoke -- <OldTownSummer-easy-P000/images> <COLMAP-4.2.1-noCUDA/bin/colmap.exe> <fresh-temp-root>` — exit 0; 20 images staged and processed by `windows_worker::sparse_candidate`, 103,787 ms; verified model files `cameras.bin` 1,128 bytes, `images.bin` 3,503,772 bytes, `points3D.bin` 619,944 bytes. `colmap.exe model_analyzer --path <fresh-temp-root>/sparse/0` — exit 0; 20/20 registered, 7,296 points, 30,980 observations, mean track length 4.246162, mean reprojection error 1.317920 px. Reproducibility details and hashes: [evidence/tartanair-v2-windows-cpu-smoke.txt](evidence/tartanair-v2-windows-cpu-smoke.txt). This is a synthetic panorama smoke and is not accuracy acceptance.
- GitHub workflow 46255350989 core acceptance passed at prior head `4417c92`; it predates the Windows path fix. The current exact candidate still needs CI after push. Other platform and integration runs at that prior head were still in progress or cancelled at last observation; this is not full acceptance.

## Release lanes (proposed)
Core/quality W00–W04: platform and processing owners; W05–W07: geometry/survey; W08 and W11: ortho; W09–W12: dense/surface; W13: desktop; W14: revision; W15: AI/multispectral; W16: distributed; W17: independent acceptance. All capabilities disabled until their release lane passes; no cloud deployment in this scope.
