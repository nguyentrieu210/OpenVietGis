# OpenVietGIS MCP (experimental)

## Read-only local stdio

Use a dedicated expiring project-read service credential issued by the GIS administrator.
Set OVG_ORG_ID, OVG_PROJECT_ID, OVG_SERVICE_TOKEN in a protected local environment,
optionally OVG_API_BASE (HTTPS /api/v1). Never commit or paste credentials into a prompt.
The server cannot choose another organization/project; the GIS API authorizes every call.

Run the native binary built from `apps/mcp-rust`: `cargo run --release --manifest-path apps/mcp-rust/Cargo.toml --bin ovg-mcp-readonly` (or the built `ovg-mcp-readonly`).
Configure a compatible local MCP host to launch that command with protected variables.
Use a separate credential for each project and revoke it when no longer needed.

AI provider login is managed by the MCP host. This adapter does not supply a model
or convert model subscriptions into API keys. A separate remote OAuth candidate is available below; production deployment remains gated.

## Live workspace candidate (OpenCAD-style)
The separate live MCP server needs no GIS service credential. The user opens the approved
AI Copilot external plugin and presses Kết nối AI. It shows a 15-minute pairing capability,
bound only to that iframe session. Configure a local MCP host to launch:

`ovg-mcp-live` (`cargo run --release --manifest-path apps/mcp-rust/Cargo.toml --bin ovg-mcp-live`)

Inject the three variables displayed in the plugin as protected MCP host environment variables:
OVG_BRIDGE_BASE, OVG_BRIDGE_SESSION, OVG_BRIDGE_TOKEN. No browser GIS session or provider
token is transferred. The model host handles its own account/model. The AI can request
gis_live_view, gis_live_selection, and gis_live_navigate. Each invokes the existing GIS host's
trusted consent and fresh permission checks. Successful navigation is a camera command only;
the next viewport read verifies it without refresh. Selection returns bounded WGS84 geometry
without IDs or attributes. Disconnect explicitly revokes the pairing; closing the iframe
stops heartbeats, and the capability expires within 15 seconds. Pairs and results reside only
in memory; no log of payloads; single worker only.

## Isolated browser test
Run the bridge on loopback only with OVG_HOST_ORIGIN set to the test WebGIS origin and
OVG_PARTNER_SDK_PATH set to the approved partner SDK 1.0 from the source checkout.
`OVG_BRIDGE_PLUGIN_DIR=apps/mcp/plugin ovg-mcp-relay` (listens on loopback 127.0.0.1:9186 by default; OVG_RELAY_LISTEN overrides, loopback only)
Run the web-next Vite fixture on 4198 with base /rewrite/, then
`node apps/mcp/live-browser-smoke.mjs` (OVG_SOURCE_ROOT defaults to /opt/openvietgis; OVG_MCP_BIN_DIR points at the built `ovg-mcp-*` binaries, default apps/mcp-rust/target/release).
The smoke routes the example HTTPS partner host to the loopback relay and mocks GIS data;
it runs the native `ovg-mcp-probe` (a real local stdio MCP client against `ovg-mcp-live`) and real MapLibre host consent/navigation.
OVG_BRIDGE_DEV=1 permits loopback HTTP only for this fixture.

## Remote OAuth candidate
The first-party panel removes manual pairing keys. It validates the logged-in GIS account,
linked Rauthy subject and unrestricted project.read via the existing Core API before
creating a tab session or acknowledging an operation. The remote Streamable HTTP server
validates Rauthy access tokens signed with EdDSA (Ed25519) or RS256, with the configured
issuer, dedicated audience, approved client and `gis:live` scope.
The token subject can only address its own connected tab. No web session token is exposed to AI.
Each approved operation rechecks current Core authorization and command expiry. The previous
local/partner plugin mode remains independent.

The native suite (`cargo test --locked --manifest-path apps/mcp-rust/Cargo.toml`) and a first-party browser fixture cover this path. A real Claude OAuth login still requires separate acceptance.
See the [Rauthy client and service settings](../mcp-rust/deploy/native.env.example),
[systemd service](../mcp-rust/deploy/openvietgis-mcp.service.example) and
[Nginx locations](../mcp-rust/deploy/nginx.mcp.locations.example.conf).
## Public release requirements

The Rust HTTP service implements `/mcp`, and the Nginx example defines candidate ingress.
Public routing and tenant plugin registration require separate rollout evidence on the target HTTPS host.

The sample manifest is illustrative: the catalog requires a separately approved external
HTTPS hostname, not openvietgis.cloud or its subdomains. Pin and review the SDK artifact,
manifest and hosted assets. A public release additionally needs authenticated session
issuance, gateway rate limits, per-user quotas, expiry/abuse monitoring, TLS, OAuth for
compatible remote MCP clients, and secure multi-process storage or an expressly provisioned
single process. A sandbox Origin:null header is NOT proof of GIS identity.

## Native runtime (SPEC 085, UNVERIFIED)
The Python adapter was retired from this tree; the reference source remains in Git at
`backup/085-before-python-retirement-20261202`. `apps/mcp-rust` provides every entry point:
`openvietgis-mcp-rust` (Streamable HTTP + browser workspace routes, `notifications/cancelled`, SSE progress),
`ovg-mcp-readonly` (stdio, fixed project), `ovg-mcp-live` (stdio, paired live tab), `ovg-mcp-relay`
(partner plugin host and loopback relay, port 9186), and the operator tools `ovg-mcp-probe` (one tool call
through `ovg-mcp-live`), `ovg-mcp-verify` (`live-contract --rauthy-issuer URL`, `token`) and `ovg-mcp-parity`
(frozen-contract drift report). This directory contains the partner plugin and browser smoke
fixtures. The HTTP service exposes only the three live tools unless `OVG_MCP_FULL_TOOLS=1` (exactly).
