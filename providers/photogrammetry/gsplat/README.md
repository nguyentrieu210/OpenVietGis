# Gaussian GPU provider (W15)

Disabled. Python and gsplat sources were removed to meet the repository Rust-native requirement. The placeholder container entrypoint fails closed with exit 78 and contains no GPU runtime. Rust currently has a bounded CPU reference renderer and a host-side ABI, but it does not provide differentiable CUDA training or full-SH inference. Do not build or advertise this pack as functional. Re-enable only after Rust-native parity, tests, a qualified provider pack, and GPU acceptance evidence.
