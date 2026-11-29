# Remaining-scope batch — 2026-11-29

Source integration, not SPEC completion. Earlier core acceptance at 3baf6117 passed Linux cargo test and Python syntax (run 46234155304); that Python evidence predates the Rust-native migration and does not verify current sources. Current Windows GNU cargo check --locked -p ovg-processing --tests passed; full Desktop and provider execution not verified.

| Scope | Candidate delivered | Release gate still open |
|---|---|---|
| Desktop | Camera inventory, visual marks exported as GCP JSON, product catalog, DSM and optional PMF DTM GeoTIFF export | Native UI runtime, direct GCP persistence, field-tested classifier |
| 3D | Local 20k-point sampled orbit preview; terrain 3D Tiles 1.1 ECEF for declared WGS84 ellipsoidal heights, <=1M vertices | Cesium photogrammetry scene import, textured hierarchical tiles and large cloud streaming |
| Survey | Rust validates RTKLIB GPST/ECEF solution rows; caller-qualified transform interfaces | No RINEX solver is bundled or implemented natively; actual RTKLIB pack, qualified 3D datum/geoid grid and VN-2000 end-to-end output remain blocked |
| AI / Gaussian | Rust provides a bounded DC-color reference Gaussian renderer and provider ABI; optional native inference/training provider is absent | gsplat/PyTorch training, full-SH CUDA inference/session, neural SDF fitting, ONNX segmentation, weights/class metrics and sensor radiometry are unavailable; capability must remain disabled until Rust-native parity and qualification exist |
| Distributed | Rust typed control framing and artifact intake; bounded worker policy | mTLS socket transport, certificate pin checks, scheduler adapter and remote dense execution are unavailable; no remote processing capability is enabled |
| Performance | Quality contracts and runtime resource accounting primitives | Rust benchmark/paired-checkpoint CLI, actual controlled benchmark, process-tree RAM and process VRAM measurements remain open |
| Acceptance | Paired independent checkpoint evaluator | Real images, controls/checkpoints, Agisoft licensed run with matched settings |
| Packaging | Candidate NSIS/DEB/DMG build matrix | Successful binaries, installation, signatures/notarization, provider packs and platform qualification |

No fabricated results. Terrain tiles are not full textured reconstruction. Elevation GeoTIFF is single-strip with horizontal CRS and separately declared vertical datum, not COG. Camera image reopening rehashes the prepared model and may be slow. Original complete SPEC baseline and signed releases still absent.
