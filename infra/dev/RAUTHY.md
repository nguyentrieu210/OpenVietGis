# Rauthy identity runtime

`pnpm dev:identity` and `pnpm dev:identity:rauthy` start the pinned Rauthy 0.38.0
development service, local PostGIS and the local mail inbox.

1. Copy `infra/dev/rauthy/.env.example` to `infra/dev/rauthy/.env` and fill in
   the private encryption and cluster values.
2. Set `OVG_RAUTHY_TLS_DIR` to the absolute directory containing `tls.crt`
   and `tls.key` for `localhost`. Keep the key private and make the TLS
   files readable by UID 10001.
3. Set `OVG_RAUTHY_038_DATA_DIR` to an empty private directory writable by
   UID 10001 and run `pnpm dev:identity`.
4. Wait for `https://localhost:18443/auth/v1/.well-known/openid-configuration`
   to respond with the expected issuer. Retrieve the generated client secret
   during the first hour and keep it in your local secret configuration.

```sh
docker compose -f infra/dev/compose.yaml -f infra/dev/compose.rauthy.yaml exec rauthy \
  /app/rauthy bootstrap get --kind client --id openvietgis --field secret --format raw
```

Registration and recovery messages are visible at `http://127.0.0.1:18025`.
For a custom development profile, set `OVG_RAUTHY_CONFIG_FILE` and
`OVG_RAUTHY_BOOTSTRAP_DIR` to operator-owned files. The pinned image listens
on container port 8443 and the default issuer uses HTTPS on loopback port 18443.

For a fresh setup, point `OVG_RAUTHY_038_DATA_DIR` at an empty private
directory. To rehearse a 0.37 upgrade, stop every Rauthy node, back up the
configuration, TLS and key material, and keep an untouched copy of the old
data. Point `OVG_RAUTHY_038_DATA_DIR` at a separate writable copy of the
stopped data. Rauthy 0.38 upgrades the storage on startup and requires a
cold restart. To roll back, stop 0.38 and start the previous image with the
old configuration and a fresh copy of the untouched 0.37 backup.

The supplied bootstrap registers `openvietgis` as a confidential client using
authorization code, PKCE S256 and RS256 ID tokens. Its callbacks cover the
Quickstart Vite server at `http://127.0.0.1:5173` and direct API access on
ports 8000 and 8010. Set the existing server secret
configuration `OPENVIETGIS_OIDC_PROVIDERS` to an object with key `rauthy`,
its exact discovery issuer (including the final slash), display_name, client_id,
and client_secret from the local secret store. For a separate hostname, register
the exact callback `https://<api-host>/api/v1/auth/callback/rauthy` in that
profile. Register any upstream Google or Microsoft provider in Rauthy's
administration UI.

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
