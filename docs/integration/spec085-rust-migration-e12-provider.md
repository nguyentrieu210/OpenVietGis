# SPEC 064/083/085 — E12 external provider native migration checkpoint

Baseline: ee955bbfbb27a710352db88c835d57fbd09e72c2 (branch `085-e12-provider`). Governing SPEC 085 §02/§09A, SPEC 064 R010/E12 provider contract and the existing tenant/CSRF/authorization obligations of `external_sources.rs`. Development candidate, not a release certificate.

## Native paths

- `provider_worker::prove` (the only production caller, from `external_sources.rs` preview/viewport) now runs `provider_native::prove_with` in a blocking task first. The external JSON contract is unchanged: success body with `availability: "available"`; errors only 403/422/502 with `{code,message,details?}`. Floats are passed through the same Python-`repr` → serde_json boundary the child output crossed, so final values are identical, including integers beyond u64 (serde f64).
- Ported from the retained Python reference (`domain.py`, `provider.py`, `tile_provider.py`, `geotiff_provider.py`, `cog_provider.py`, `external_provider_transport.py`) with the same limits, error codes and messages (including Python `repr` in SSRF/allowlist messages, via the existing `legacy_json::quoted`): worker `record()` field/UUID/datetime checks, `load_profiles` fail-closed policy, `approved_profile`, endpoint/allowlist and SSRF hostname validation (CPython 3.13 `ipaddress` tables), WMS 1.1.1 and WFS 1.0.0 capabilities, GetMap PNG chunk policy + decode + metadata-free RGBA re-encode, bounded GeoJSON FeatureCollection, XYZ TileJSON and WMTS KVP single tile, bounded tiled GeoTIFF, COG pyramid/overview/viewport over pinned ranges.
- Untrusted JSON uses a small CPython-`json` equivalent parser (duplicate keys and NaN/Infinity rejected, Python int identity, lone-surrogate escapes); XML uses the existing `roxmltree` with the reference's explicit `<!`/NUL rejection and depth/element/attribute bounds. PNG/zlib reuse `renderer::{zlib, push_png_chunk}` (made `pub(crate)`) and `miniz_oxide`; COG range ETag/Content-Range validation reuses `connectors::provider_policy::{strong_etag, CogRange}`. No new dependency, schema, gateway or permission change.
- Transport (`provider_native::transport`): HTTPS GET only; URL policy as the reference; every DNS answer must be public (IPv4 and IPv6 records checked; IPv4-mapped rejected) and the lexicographically first IPv4 is pinned with reqwest `resolve` and verified against `remote_addr`; no proxy, no redirects (any 3xx or non-empty `Location` refused), HTTP/1.1, `Accept-Encoding: identity`, exact media types, single-valued headers, bounded body with per-call absolute deadline, `Content-Length`/`Content-Range`/strong `If-Match` ETag semantics. Concurrency: 4 proof slots (held by the blocking task until it ends, even after the 30 s deadline), 8 request slots, 4 DNS slots held until the resolver returns.

## No interpreter fallback (UNVERIFIED, not compiled or run)

The provider child and `Fail::Unsupported` are gone. PNG chunks between and after IDAT follow Pillow `load_end`, bracketed IPv6 authorities follow CPython 3.13, and request targets that reqwest would re-encode (`"<>`{}^` in the path or query) are sent verbatim by `provider_native::raw_target`: HTTP/1.1 over rustls (webpki roots), the same pinned IPv4 socket and absolute deadline, `check_headers` policy, chunked or Content-Length bodies bounded by the limit. The Python modules stay in the tree only because the legacy Python API and its tests import them.


16-bit colour, 1/2/4/16-bit gray, Adam7 interlace, tRNS keys and short palettes are now decoded natively with Pillow 13 `convert("RGBA")` semantics. The rules, all confirmed by the oracle below:
- 16-bit colour channels keep the high byte.
- Mode `I;16` gray clips to 255.
- 2/4-bit gray is scaled by 85/17.
- 1-bit gray maps to 0/255; a 1-bit key of 1 matches white.
- Other tRNS keys compare their low byte with the converted pixel.
- An index beyond a short palette is opaque black unless tRNS gives it alpha.

Pixel oracle: `tests/rust-parity/e12_png_oracle.py` generates 102 variants: every legal depth and colour type, plain and real Adam7, all five filters, random samples, exhaustive sub-byte keys, 16-bit keys at and above 255, short palettes with and without tRNS. `provider_native::png::tests::pillow_png_oracle` (ignored, `OVG_PNG_ORACLE=<json>`) compares the native decoder: 102/102 pixel-identical, 0 unsupported (baseline before this change: 14 identical, 46 unsupported). After it, the end-to-end differential replay is 272/273 identical with 0 delegated; the remaining case is the 1500-deep TileJSON, where native is stricter.

## Deliberate or known differences

- JSON nesting deeper than 1000 is rejected. CPython recursion limits differ by interpreter: the Debian 3.11 production child stops near 1000, the 3.13 oracle at 2998 (measured). The only observable case is an ignored TileJSON member nested 1001–2998 deep (fixture `xyz_extra_member_deep_1500`).
- TLS trust: rustls with the compiled Mozilla roots instead of the image's OpenSSL system store. Non-ASCII header bytes and repeated security headers are rejected outright (the reference would join or Latin-1 decode them and then reject in all observable cases).
- The native path does not require the non-root check (that check guards the interpreter sandbox) and has no rlimit; memory is bounded by the existing input limits (≤2 MiB images/TIFF, ≤4 MiB COG transfer, ≤16 decoded tiles, 512 KiB JSON/XML). Native output stays far below the 4 MiB child stdout cap.
- DNS slots are now process-wide instead of per child; a stuck resolver can make concurrent provider proofs fail closed (502) until it returns.
- Context UUID/datetime parsing accepts canonical PostgreSQL `to_jsonb` forms (RFC 3339), not every `uuid.UUID`/`fromisoformat` spelling; the caller only supplies database values.

## Evidence

Windows 10, Rust 1.85.1 MSVC, locked offline dependencies, `CARGO_TARGET_DIR` shared cache:

- `cargo check --locked --offline -p openvietgis-api-rust -j 2`: passed; no new warnings (remaining warnings pre-existing).
- `cargo clippy --locked --offline -p openvietgis-api-rust --lib --tests -j 2`: no warnings in the new/changed files.
- `cargo test --locked --offline -p openvietgis-api-rust --lib provider_ -j 2`: 28 passed, 0 failed, 1 ignored (19 `provider_native`, 1 `provider_worker`, 6 existing `provider_policy`, 2 unrelated name matches). Covers DTD/CDATA/comment/NUL/unbound-prefix/oversized/deep XML, wrong CRS/bbox/layer/version, PNG signature/CRC/dimension/metadata/trailing/filter/zlib violations and deferred variants, duplicate JSON keys, NaN/Infinity/1e400, ints above 2^53, geometry outside the bbox, contradictory/invalid counts, lone surrogates, private/CGNAT/link-local/multicast/IPv4-mapped/ULA DNS answers, redirect and `Location` refusal, encoding/media/length/range violations, ETag mismatch and weak ETags, COG overview selection, version pinning and deflate bombs, reference error codes/messages, and a `prove` run that answers natively without the interpreter.
- `cargo test --locked --offline -p openvietgis-api-rust --lib -j 2`: 211 passed, 0 failed, 1 ignored (the differential harness).

Differential parity against the unmodified reference: Python 3.13.18 + Pillow 13.0.0 in an isolated `uv` environment outside the repo (`UV_PROJECT_ENVIRONMENT=<scratch>/venv uv sync --project apps/api --frozen --python 3.13`). The generator extracts the embedded `DRIVER` verbatim from `provider_worker.rs`, stubs only `resource.setrlimit` (absent on Windows), injects fetch/range functions (no network), and records exact URLs, served bytes and results; it models the serde stdout boundary (lone surrogate → 502, integers beyond u64 → f64). The ignored Rust test `provider_native::tests::differential_replay_of_python_reference_fixtures` replays the same bytes through `prove_with` (`OVG_E12_CASES`, `OVG_E12_NATIVE`), and the comparator checks status, every JSON field type-strictly, the full fetch/range call sequence, and images by Pillow-decoded RGBA pixels/size/mode. Fixtures reuse the reference unit-test builders (`png()`, `WMS_XML`, `WFS_XML`, `TILE_JSON`, `WMTS_XML`, `fixture_tiff`, `manual_cog`) plus generated variants. Scripts (not production code) were kept outside the repo: `gen_cases.py`, `compare.py`, `summary.py` in the session scratch directory.

| Family | Cases | Reference successes | Identical | Delegated | Mismatch |
| --- | ---: | ---: | ---: | ---: | ---: |
| approval/domain policy | 44 | 2 | 44 | 0 | 0 |
| operator profile policy | 36 | 2 | 36 | 0 | 0 |
| WMS capabilities XML | 26 | 9 | 26 | 0 | 0 |
| WMS GetMap PNG variants | 42 | 32 | 38 | 4 | 0 |
| WFS capabilities XML | 8 | 2 | 8 | 0 | 0 |
| WFS GeoJSON | 55 | 16 | 55 | 0 | 0 |
| XYZ TileJSON | 22 | 8 | 21 | 0 | 1 |
| WMTS | 16 | 4 | 16 | 0 | 0 |
| GeoTIFF | 8 | 1 | 8 | 0 | 0 |
| COG preview/viewport | 15 | 4 | 15 | 0 | 0 |
| viewport on non-COG | 1 | 0 | 1 | 0 | 0 |
| **Total** | **273** | **80** | **268** | **4** | **1** |

76 native successes and 192 error results were identical (58 images pixel-identical), each with an identical fetch/range call sequence (337 calls recorded across all cases). Delegated: `gray16`, `bilevel`, `palette_short_index` (reference success) and a hand-built `interlaced` PNG (reference 502). Mismatch: `xyz_extra_member_deep_1500` (interpreter recursion limit, above). PNG zlib framing follows Pillow exactly (extra rows, truncated trailer, bytes after stream end accepted; Adler mismatch at the last row and corrupt streams rejected); COG/GeoTIFF Deflate keeps the reference's exact `decompressobj` checks.

## Reproducible synthetic provider replay (2026-12-02)

The tracked [E12 fixture replay](../../tests/rust-parity/e12_provider_replay.py) extracts the unmodified embedded Python driver and reuses the three provider unit-test fixture modules from Git `3d10cf34087548e6461a20d6cef02722c733d0be`. The synthetic matrix covers approval and operator policy, WMS XML and PNG, WFS XML and GeoJSON, XYZ, WMTS, GeoTIFF, and COG preview and viewport. It uses recorded local bodies and range responses. The harness blocks live DNS and connections during fixture generation. On Windows it supplies the missing `resource.setrlimit` stub.

The [replay provenance](../../fixtures/064-e12/provider-replay-v1.json) pins the archived driver, 136 cases, reference capture and Pillow's decoded image witnesses. Each witness includes mode, dimensions and SHA-256 of the decoded RGBA bytes. The capture was generated twice with identical bytes on Windows. Regenerate the files from the pinned archive if the captured copies are unavailable.

```sh
export UV_PROJECT_ENVIRONMENT="$OUT/oracle-venv"
uv run --project apps/api --frozen --python 3.13.18 python -I -B tests/rust-parity/e12_provider_replay.py generate --repo . --out "$OUT"
```

Set `API_TEST_EXE` to the API library test executable for the candidate SHA. The Rust replay verifies the captured inputs and compares every case, including the fetch and range call sequence. The JSON report is printed even when cases differ.

```sh
export OVG_E12_CASES="$OUT/cases.json"
export OVG_E12_REFERENCE="$OUT/reference.json"
export OVG_E12_NATIVE="$OUT/native.json"
"$API_TEST_EXE" provider_native::tests::differential_replay_of_python_reference_fixtures --ignored --exact --nocapture
```

`OVG_E12_NATIVE` is optional during replay. With an existing captured output, use `provider_native::replay_compare::compare_captured_results` with `--ignored --exact --nocapture` and set `OVG_E12_REFERENCE` and `OVG_E12_NATIVE`. The Python compare command remains available for independent evidence.

Windows replay on candidate `c3a5ec2f4bf588c4e89e1683dea4c4ca50cd30ab` matched all 136 cases against CPython 3.13.18 and Pillow 13.0.0. This includes 36 successes, 100 errors, 22 pixel-identical PNGs and 184 identical fetch and range calls. The comparison checks every JSON field by type and value and compares PNG mode, dimensions and decoded RGBA. Two independent generations produced the same fixture and reference output hashes. This matrix is a new reproducible sample. Real HTTPS transport, HTTP/PostGIS authorization and production host qualification remain separate.

## Security review fixes (after independent review)

An independent read-only security review of 9e4b29e6 found the transport's SSRF policy matched the reference. It also found:

- **HIGH:** WMS capability validation copied the inherited SRS token list into every child layer. A ~500 KiB hostile document (about 230 k tokens, 4,990 child layers) would allocate tens of GB inside the API process. The old Python child was bounded by a set and `RLIMIT_AS`. The reference only asks whether the expected code is inherited, so a boolean is now propagated instead; semantics are unchanged.
- **MEDIUM:** duplicate-key detection in the JSON parser was quadratic. It now uses a per-object hash set, and lone-surrogate keys stay distinct.
- **LOW:** transport now refuses before sending unless the URL parser sees the vetted DNS name (case-insensitive).
- **LOW:** body decoding is explicitly disabled (`no_gzip/no_brotli/no_deflate`), whatever crate features are enabled.

Regression tests: `hostile_wms_capabilities_stay_linear` (0.08 s) and `json_duplicate_detection_is_linear_and_exact`.

After the fixes, on the merged branch `085-backend-native`:
- `cargo test --locked --offline -p openvietgis-api-rust --lib`: 214 passed, 0 failed, 1 ignored.
- The differential was regenerated from the unmodified Python reference and replayed by the coordinator: 268 identical, 4 delegated, 1 divergence (the 1500-deep TileJSON, where native is stricter).

Build note: verify from a single worktree. Two worktrees sharing one `CARGO_TARGET_DIR` can make cargo reuse the other tree's test binary as fresh.

## Remaining / unverified

Not verified: Linux build/runtime and the production image; real HTTPS providers, DNS, TLS certificate validation and pinned-connection behaviour (only the URL/header/address policies and pre-network failures are unit-tested; the reqwest glue has not contacted a server); the actual HTTP/PostGIS preview and viewport workflow with authorization, CSRF and revalidation; performance (the 273-case debug replay took about 3 s but no benchmark or comparison with the child); concurrency/timeout behaviour under load; Python 3.11 (production child) differential. The retained interpreter path for the delegated variants is still required, and its known image Python 3.11 compatibility risk remains. E12 is not complete and Python is not retired; no Python file was removed. No CI, merge, release or deployment.

## PNG header, ancillary-chunk and tRNS rules (Sonnet pass, 2026-12-02) — UNVERIFIED

Source edit only; Rust not compiled or run in this pass. Expected outputs were measured with Pillow 13 in an existing local venv (read-only probes), then written into `provider_native/png.rs`:

- IHDR compression byte (`[10]`) is ignored; `[11] != 0` is an error (`UnidentifiedImageError`, an `OSError`, so 502); any nonzero interlace byte (`[12]`) selects Adam7. These three used to defer to the Python child.
- `gAMA`/`cHRM`/`sRGB`/`pHYs` before IDAT shorter than 4/32/1/9 bytes raise `ValueError` in Pillow (502). The native decoder used to accept them. This corrects a latent divergence, not only a deferral.
- Gray and RGB tRNS: the first 2 or 6 bytes are used and a shorter chunk is a 502; the 1-bit gray key is white for any nonzero 16-bit value (the native code only handled `00 01`). tRNS on gray+alpha and RGBA is ignored. These variants used to defer.
- Palette images: a missing, empty or partial PLTE leaves the missing entries black (only whole 3-byte entries count). These used to defer.
- PLTE and tRNS before IDAT are applied in any order with the last one winning (probed); every gray/RGB tRNS is length-checked. Chunks after or between IDAT chunks, bracketed IPv6 endpoint authorities and re-encoded request targets are now native too (UNVERIFIED).
- Evidence prepared, not executed: `png::tests::{rejects_or_defers_unverified_png, pillow_ancillary_chunk_rules}` and 48 new cases in `tests/rust-parity/e12_png_oracle.py` (`header_and_chunk_cases`, 150 cases total, 17 rejected by Pillow). Running the ignored `pillow_png_oracle` test with that JSON is the required check before any claim.

## Review follow-up (UNVERIFIED, not compiled or run)

- Raw-target client head limits: a status or header line over 65 536 bytes (terminator included) is refused like `http.client`'s `_MAXLINE`; the whole head is capped at 1 MiB (`http.client` has no total limit; 100 maximal lines would be 6.5 MiB). More than 100 headers are refused.
- Intentional, stricter than `http.client` (httparse): obsolete line folding and whitespace before the header colon are not accepted; both end as the usual 502. A provider that sends them cannot be read natively and there is no interpreter to ask.
- A TLS peer that drops TCP without close_notify (`UnexpectedEof`) ends a body that is read to close, like `ssl.SSLSocket` with `suppress_ragged_eofs` under `http.client`. A declared Content-Length, chunked bodies and the head still fail on short data.
- IPvFuture: the 3.13.18 reference probes `[V1.x]` and `[v1.x]` as valid (`startswith(('v', 'V'))` in `_check_bracketed_host`) and `[v1.]`, `[V1.]` as invalid. A review note claimed a lowercase-only prefix; that was not reproducible on 3.13.18, so the native check keeps both. An older 3.13 patch release may differ.
- The raw-target exchange is generic over the byte stream and tested over `tokio::io::duplex` (Content-Length, chunked, read-to-close, ragged EOF, split head, 100 Continue, header count, long lines); only the TCP and TLS handshake lines of `fetch` are untested.
