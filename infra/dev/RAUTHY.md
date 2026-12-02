# Rauthy identity runtime

`pnpm dev:identity:rauthy` starts the Rauthy 0.37.2 evaluation service.
The Quickstart uses `pnpm dev:identity` for its Keycloak fixture.
The Rauthy compose file requires an operator-generated private configuration, TLS
material and a new private data directory writable by UID 10001. It never reads
or rewrites Kanidm or Keycloak data. The existing services are not removed or
stopped automatically. Use the upstream Rauthy configuration generator for the
pinned image; configure HTTPS on port 8443, a canonical public origin, SMTP,
and any upstream Google/Microsoft providers in that configuration/administration
UI. Do not use LOCAL_TEST for remote or shared deployment.

Register an OIDC confidential client with authorization code + PKCE, an exact
callback URL `https://<api-host>/api/v1/auth/callback/rauthy`, and signed ID
tokens using a supported asymmetric algorithm (for example RS256). Enable the
openid, profile and email scopes as required. Set the existing server secret
configuration `OPENVIETGIS_OIDC_PROVIDERS` to an object with key `rauthy`,
its exact discovery issuer (including the final slash), display_name, client_id,
and client_secret from the operator's secret store. Do not commit credentials.
Disable OPENVIETGIS_KANIDM_HEADLESS_ENABLED when switching the configured
identity provider. The same OIDC login/callback, state, nonce, PKCE and
issuer+subject authorization path is used for Rauthy.

This is source-level provider selection, not a live account migration. Preserve
stable internal user IDs through an explicitly verified issuer/subject mapping;
never link accounts solely by matching email. Registration and recovery take
place at Rauthy's hosted page. Existing provider credentials, MFA and session
revocation must be reconciled before removing an existing provider.

Upstream: https://sebadob.github.io/rauthy/ and
https://github.com/sebadob/rauthy/releases/tag/v0.37.2
