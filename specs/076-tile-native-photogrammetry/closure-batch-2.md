# Remaining-scope batch — 2026-11-29

Source integration, not SPEC completion. Earlier core acceptance at 3baf6117 passed Linux cargo test and Python syntax (run 46234155304). Current Windows GNU cargo check --locked -p ovg-processing --tests passed; full Desktop and new provider execution not verified.

| Scope | Candidate delivered | Release gate still open |
|---|---|---|
| Desktop | Camera inventory, visual marks exported as GCP JSON, product catalog, DSM and optional PMF DTM GeoTIFF export | Native UI runtime, direct GCP persistence, field-tested classifier |
| 3D | Local 20k-point sampled orbit preview; terrain 3D Tiles 1.1 ECEF for declared WGS84 ellipsoidal heights, <=1M vertices | Cesium photogrammetry scene import, textured hierarchical tiles and large cloud streaming |
| Survey | Pinned RTKLIB binary/config RINEX provider; existing VN-2000 zone and grid interfaces | Actual RTKLIB pack, qualified 3D datum/geoid grid and VN-2000 end-to-end output |
| AI | Calibrated thermal conversion, neural SDF fitting, ONNX segmentation on supplied weights | Built/run providers, qualified SDF samples, weights/class metrics and sensor radiometry |
| Distributed | TLS1.3 mutual authentication, certificate pins, bounded batch transfer and SHA256 | TLS handshake fixture, scheduler adapter and remote dense execution |
| Performance | Wall clock, peak child RSS, sampled device-wide GPU memory | Actual controlled benchmark, process-tree RAM and process VRAM |
| Acceptance | Paired independent checkpoint evaluator | Real images, controls/checkpoints, Agisoft licensed run with matched settings |
| Packaging | Candidate NSIS/DEB/DMG build matrix | Successful binaries, installation, signatures/notarization, provider packs and platform qualification |

No fabricated results. Terrain tiles are not full textured reconstruction. Elevation GeoTIFF is single-strip with horizontal CRS and separately declared vertical datum, not COG. Camera image reopening rehashes the prepared model and may be slow. Original complete SPEC baseline and signed releases still absent.
