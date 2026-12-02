# Rauthy identity runtime

`pnpm dev:identity:rauthy` starts the Rauthy 0.38.0 evaluation service.
The Quickstart uses `pnpm dev:identity` for its Keycloak fixture.
The Rauthy compose file requires an operator-generated private configuration, TLS
material and a new private data directory writable by UID 10001. It never reads
or rewrites Kanidm or Keycloak data. The existing services are not removed or
stopped automatically. Use the upstream Rauthy configuration generator for the
pinned image; configure HTTPS on port 8443, a canonical public origin, SMTP,
and any upstream Google/Microsoft providers in that configuration/administration
UI. Do not use LOCAL_TEST for remote or shared deployment.

For a fresh setup, point `OVG_RAUTHY_038_DATA_DIR` at an empty private
directory. To rehearse a 0.37 upgrade, stop every Rauthy node, back up the
configuration, TLS and key material, and keep an untouched copy of the old
data. Point `OVG_RAUTHY_038_DATA_DIR` at a separate writable copy of the
stopped data. Rauthy 0.38 upgrades the storage on startup and requires a
cold restart. To roll back, stop 0.38 and start the previous image with the
old configuration and a fresh copy of the untouched 0.37 backup.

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

For a private CA in a local HTTPS rehearsal, add
`development_loopback_ca_file` to the `rauthy` entry, pointing to the CA's
PEM bundle. The Rust API uses it only in development or test when its bind
address is loopback, and only for HTTPS requests to that issuer's exact
loopback host and port. Browser access needs the test CA in the browser's
own trust store.

For a rehearsal with copied OpenVietGIS users, set `require_existing_link: true`
on the `rauthy` provider before accepting sign-ins. Dry-run the reviewed
issuer/subject mapping with the [identity migration tool](../../docs/integration/spec085-identity-migration.md)
and verify an unmapped subject is denied. Confirm that a mapped account retains
its OpenVietGIS user ID and project access. Use a separate disposable database
when testing first-time registration.

Registration and recovery take place at Rauthy's hosted page. Verify those flows
along with MFA, provider and application session revocation, and migration
rollback before switching an existing deployment.

[Upstream documentation](https://sebadob.github.io/rauthy/) and
[0.38.0 release and upgrade notes](https://github.com/sebadob/rauthy/releases/tag/v0.38.0).
