# Android candidate evidence
The CI debug APK uses a test signature. The Rust CLI records its SHA-256, signer fingerprint, application ID, ARM64 ELF load segments, ZIP alignment and payload hashes. It runs the pinned Android SDK tools on the same private APK copy it hashes. The report records `release_authorized=false` and `runtime_4k_16k=NOT_TESTED`.

From the repository root, run `cargo run --locked --manifest-path infra/mobile/release/tooling/Cargo.toml -- <command> --help` for the inputs to each command.

| Command | Output |
| --- | --- |
| `verify-elf` | One report per input file, in argument order |
| `inspect-candidate` | APK report, SDK output and SHA256SUMS |
| `dependency-inventory` | Partial CycloneDX 1.5 inventory from resolved Cargo and Pub graphs and the two lockfiles |
| `compare-payload` | Changed paths for independently built APKs of the same identity. Exit 0 for equality, 1 for differences, 2 for invalid evidence |
| `check-gate` | Exact-candidate evidence for SPEC 073, with separate Android and iOS results. Exit 0 requires complete Android evidence |

Run `cargo test --locked --manifest-path infra/mobile/release/tooling/Cargo.toml` to exercise the host-side tools. Native dependencies, Gradle and license review need additional evidence for a release.

For actual release: use a reviewed offline-managed release key and approved certificate fingerprint, build signed AAB and APK from checked-in resolved locks, verify bundletool-generated splits and 4/16 KiB alignment, run installed upgrade and device tests, independently rebuild and compare payloads. No release key or signing secret belongs in the repository or CI logs. Do not upload to store or deploy from this candidate workflow. I1 independent.
