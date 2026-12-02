# Native accelerator qualification workspace (SPEC 084/085, Part C)

Independent candidate implementations owned by the existing native provider
boundary. These are **not** enabled product capabilities, a second application
backend, or a replacement for the authoritative GIS/CAD/ACL/CRS contracts.

Run the combined qualification on Rust 1.100.1 (Windows local qualification):

```sh
cargo +stable test --locked --manifest-path crates/ovg-native-providers/advanced/Cargo.toml --all-features -- --nocapture
```

- DataFusion 55.3.0 + GeoDataFusion 0.6.0: reuse the point-summary contract
  and 100,000-point cap; fixed SQL and bounded Arrow batches. No user-supplied
  SQL or external data source. On the synthetic 100,000-point input the
  isolated debug test took 59.1565 ms (no DuckDB speedup claim).
- MLT 0.22.2: direct encoding from the authorized, clipped and quantized
  Project Store tile records, with stable IDs and bounded output. Historical
  MVT conversion benchmark is not evidence for this new direct path or
  complete browser-render compatibility.
- wgpu 30.0.2 + Vello 0.12.0: bounded, non-authoritative screen-space preview.
  Hardware preview is separately ignored by the portable test suite; the
  attempted local hardware test did not finish successfully. Do not enable it.
- Wasmtime 51.0.0: import-free numeric ABI test only, memory and fuel limits.
  No marketplace, signed plugin, tenant, host, or UI access. Fuel bounds
  execution, not compilation time.

The four candidates pass eight portable tests together; GPU hardware remains
unqualified. The parent native provider retains its existing dependency set,
with only the shared analytics contract factored out.

Desktop, Mobile Engine and Project Store now use geo 0.33.1 and the
resolved graph uses i_overlay 4.5.2. Native toolchain is Rust 1.100.1.
Desktop links DataFusion through the default `native-analytics` feature and
`native-mlt-candidate`, using the existing authorized point-summary and
tile commands. The draft Desktop candidate selects direct MLT when linked;
`VITE_OVG_MLT_CANDIDATE=0` explicitly selects MVT for rollback. Mobile,
server and MVT exchange compatibility remain unchanged. MLT 0.25 still
conflicts with the current GeoDataFusion earcut constraints. Desktop source
compilation with both candidate features and managed-candidate passed on
Windows; full packaged renderer and cross-platform qualification remain open.
GPU and signed plugin integration remain disabled pending qualification.

For Arrow HTTP benchmark reproduction see
`tests/rust-parity/e05_arrow_benchmark.py` and its required isolated
synthetic database harness. Raw and gzip sizes are distinct; the measured
20-concurrent-request debug result does not establish production throughput.
