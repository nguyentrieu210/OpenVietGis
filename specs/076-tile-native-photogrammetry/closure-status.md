# SPEC 076 closure status — 2026-11-29

## Rust-native source gate
- All 13 custom Python files formerly introduced by this PR were removed; no Python replacement is claimed for operations without verified Rust parity. The photogrammetry workflow now fails if custom `.py` sources reappear under `providers/photogrammetry` or `infra/photogrammetry`.
- Rust distributed framing/artifact intake, DC-only reference Gaussian rendering, provider control ABI, and RTKLIB solution parsing remain. These do not provide mTLS transport, full-SH CUDA gsplat inference/training, neural SDF/ONNX inference, or RINEX solving. Such capabilities are unavailable and must remain disabled pending native equivalents and qualification.
- Previous CI Python syntax/unit results apply only to older SHAs and do not verify the Rust-native source state. Current targeted Rust CI must run on the resulting source SHA.

Not a completed or released SPEC. The original revision 2 task baseline contains 150 parent tasks and 450 subtasks. This branch contains implementations/candidates but the full baseline task file is not committed here. Do not infer completion from file or commit count.

## Integration evidence
- Merged current SPEC 074 desktop branch c8b8cb6ca2e56fa5da447992cc289ac793c7f83c at 9120255d. Resolved both main.rs invoke registration and transport.ts conflicts retaining both feature sets.
- Saved GCP receipt and source JSON, requalification, resumed sparse model, operator-qualified Linux CUDA dense -> cloud -> DSM -> tile orthomosaic and local map preview are connected in candidate Desktop code.
- Windows MSVC Rust 1.85.1: focused Windows worker tests passed (2/2). COLMAP 4.2.1 no-CUDA CPU sparse runs completed on both a 20-image TartanAir panorama subset (103.787 s; 20/20 registered, 7,296 points) and 20 rights-cleared real UAV images (423.812 s; 20/20 registered, 23,611 points). The panorama run exposed and fixed `/work/...` path translation in the Windows adapter. See both smoke evidence files under `evidence/`.
- Full flight source availability checked on 2026-11-29: 320 UAV JPEGs and four metadata files match the official Mendeley manifest sizes and SHA-256 values. The metadata contains 320 camera EO rows and four ground control points. On 2026-12-01 the full run's last mapper log reported 247 registered frames, its process had stopped and its sparse output directory contained no model. The saved 20-image reconstruction provided a separate [camera trajectory comparison](evidence/soil-uav-20-eo.md). Full-flight reconstruction and independently surveyed ground accuracy remain open.
- Windows GNU execution had been blocked by incomplete binutils/assembler (`dlltool CreateProcess`); current host MSVC can execute focused tests and candidate sparse smokes. These are small CPU pilots, not full-flight accuracy runs. Linux containment, full Desktop frontend/Tauri integration, provider GPU hardware/dense execution and independent survey accuracy remain unverified. Dedicated core test workflow added.
- VPS observed 8.6 GiB disk free, 93% utilization and nearly full swap: no heavy builds there.

## Remaining release blockers
- Real CPU/GPU flight runs and provider packaging across Windows/Linux/macOS; Windows raw-flight workflow, provider provenance and actual resource containment.
- A file-level hash inventory now exists for the COLMAP 4.2.1 Windows no-CUDA archive; bundled dependency license mapping, SPDX and signed SBOM/redistribution approval are still missing.
- Learned matching, global SfM/seams/survey optimization at scale; independently qualified RTK/PPK datum/geoid resources and VN-2000 end-to-end output.
- DTM/COG/COPC/3D Tiles export UI, Cesium/point cloud integration, image-based GCP editor, product catalog and incremental/temporal integration.
- Neural surface and multispectral/thermal/AI qualification; authenticated remote execution, failure recovery and multi-GPU benchmarks.
- Full original acceptance matrix, independent accuracy fixtures, fault tests, Agisoft comparison, SBOM/security, signed platform packages and performance evidence.
No merge/release authorization is implied by this status.
