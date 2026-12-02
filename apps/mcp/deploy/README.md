# Candidate release procedure — do not apply automatically
1. Merge the approved frontend/API checkpoint and this branch, then run all tests against the merged release.
2. Register the dedicated public OAuth client and optional client scope in existing Keycloak using
   the administrator workflow. The JSON files are individual examples, not a replacement realm.
   Use exact Claude callback and PKCE S256, authorization code only, consent enabled, short access
   tokens, no implicit/direct/service grants. Never expose the existing GIS web client secret.
3. Verify (`ovg-mcp-verify keycloak-token < token`, after `ovg-mcp-verify live-contract --expect-mcp`) the actual signed Keycloak access token has issuer, resource audience, allowed azp,
   gis:live scope, subject and expiry; test a wrong client/audience and logged-out user.
   Confirm MCP resource discovery, client discovery and a real Claude authorization-code exchange.
4. Run a single non-root process of the native `openvietgis-mcp-rust` binary on loopback port 9188
   (unit example: `apps/mcp-rust/deploy/openvietgis-mcp.service.example`). Set the variables of
   `remote.env.example` (OVG_OIDC_ISSUER, OVG_MCP_RESOURCE, OVG_MCP_OAUTH_CLIENTS, OVG_OIDC_JWKS_URL) through
   the service environment, no provider secrets are required by the resource server. The default is the restricted
   live-only tool profile, OVG_MCP_FULL_TOOLS=1 (exactly) enables every native tool, as the retired Python server did; OVG_MCP_LISTEN must stay loopback. Verify loopback Core API 8019 is the trusted service.
5. Add reviewed Nginx locations (`apps/mcp-rust/deploy/nginx.mcp.locations.example.conf`) in canonical openvietgis.cloud HTTPS configuration; define
   appropriate per-source request zones and monitor quotas. Test configuration and rollback before
   reload. Do not add /mcp to the legacy host. TLS and DNS already exist; not enabled by this branch.
6. Integrate the first-party panel using the section below; deploy frontend through the normal
   GIS release. Do not change the external plugin iframe permissions or expose its pairing secret.
7. With a real authorized test project, add a Claude custom connector using the exact MCP endpoint
   and registered client ID; authorize as the same user. Test navigation and refusal, project
   switch, revocation/logout, expiry, second tab, user isolation. Record evidence before promotion.
8. For release rollback remove the new Nginx locations and widget, stop sidecar and disable the
   dedicated Keycloak client. Existing GIS login and API stay untouched.

## Frontend integration for web-next

The canonical panel is already integrated in `apps/web-next/src/AiCopilotPanel.tsx`.
Its implementation lives in `apps/web-next/src/ai-copilot/`; use this source for
changes and smoke tests rather than creating a second copy under `apps/mcp/web/`.
The legacy scoped hotfix utility and browser checks remain for controlled recovery
and verification. Normal releases build the canonical frontend.
