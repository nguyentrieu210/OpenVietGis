# SPEC 076 closure status — 2026-11-29

Not a completed or released SPEC. The original revision 2 task baseline contains 150 parent tasks and 450 subtasks. This branch contains implementations/candidates but the full baseline task file is not committed here. Do not infer completion from file or commit count.

## Integration evidence
- Merged current SPEC 074 desktop branch c8b8cb6ca2e56fa5da447992cc289ac793c7f83c at 9120255d. Resolved both main.rs invoke registration and transport.ts conflicts retaining both feature sets.
- Saved GCP receipt and source JSON, requalification, resumed sparse model, operator-qualified Linux CUDA dense -> cloud -> DSM -> tile orthomosaic and local map preview are connected in candidate Desktop code.
- Windows MSVC Rust 1.85.1: focused Windows worker tests passed (2/2) and a Windows CPU sparse worker smoke with COLMAP 4.2.1 no-CUDA plus 20 CC BY 4.0 TartanAir V2 panoramas completed in 103.787 s (20/20 registered, 7,296 sparse points). The run exposed and fixed `/work/...` path translation in the Windows adapter. This is synthetic panorama execution only; see `evidence/tartanair-v2-windows-cpu-smoke.txt`.
- Windows GNU execution had been blocked by incomplete binutils/assembler (`dlltool CreateProcess`); current host MSVC can execute the focused tests and sparse smoke. Linux containment, full Desktop frontend/Tauri, provider GPU hardware and flight data remain unverified. Dedicated core test workflow added.
- VPS observed 8.6 GiB disk free, 93% utilization and nearly full swap: no heavy builds there.

## Remaining release blockers
- Real CPU/GPU flight runs and provider packaging across Windows/Linux/macOS; Windows raw-flight workflow, provider provenance and actual resource containment.
- Learned matching, global SfM/seams/survey optimization at scale; independently qualified RTK/PPK datum/geoid resources and VN-2000 end-to-end output.
- DTM/COG/COPC/3D Tiles export UI, Cesium/point cloud integration, image-based GCP editor, product catalog and incremental/temporal integration.
- Neural surface and multispectral/thermal/AI qualification; authenticated remote execution, failure recovery and multi-GPU benchmarks.
- Full original acceptance matrix, independent accuracy fixtures, fault tests, Agisoft comparison, SBOM/security, signed platform packages and performance evidence.
No merge/release authorization is implied by this status.
