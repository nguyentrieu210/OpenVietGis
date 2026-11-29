# Native CAD protocol and physical GPU qualification

Scope: pinned OpenVietCAD 3e738a2447d0cccf196f3b0f81823cd6a3e1d62d, SPEC 074 candidate; no claim of full renderer or platform acceptance.

- Validate headless protocol 1 state, session ID, positive document identity and revision on open and mutation. Completion must echo request ID, same session/document and a non-regressing revision. Query is explicitly document/revision/session scoped and response document checked; audit and record reads also checked.
- Validate offscreen capture response document, explicit renderer and fallback semantics. GPU capture must report adapter and software boolean. CPU fallback cannot be reported as GPU; auto CPU must explicitly report fallback. These are response consistency checks, not an OS sandbox or a cryptographic GPU attestation.
- Exact-source Rust adapter/store harness on VPS: 8 tests passed, 5 ignored (four preexisting packaged-engine tests and one new physical GPU qualification); no failed tests. Native CAD binary not available in this isolated test environment. No GUI/Tauri or hardware test was executed.
- Opt-in physical GPU check: with the actual packaged editor path in OVG_CAD_ENGINE_BINARY, run:
  cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --features native-cad cad_bridge::engine::tests::gpu_hardware_qualification -- --ignored --test-threads=1
  This requires the two native GPU captures to report GPU, no fallback, a nonempty adapter and software=false. It must not be counted as passed when ignored. This is a two-frame offscreen smoke, not a continuous viewport performance benchmark.
- Worktree for Wave 3 was not modified by this isolated change. The preceding PR candidate dad7cc01 contains the separate mutable-LAS-borrow compilation fix; its new CI remains the acceptance authority.
