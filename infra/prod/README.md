# Proposed small-team self-host container fixture

**Status: proposed self-host fixture.** The isolated build, startup and HTTPS
smoke results apply to the candidate pinned in the archived [verification
checkpoint](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/018-full-product-audit/remediation/v1-preflight-20261123.md).
The current fixture requires fresh exact-candidate checks and independent
release approval before production use.

## Configuration contract

- The fixture builds the Rust API and `ovg-migrate` with the Rust Dockerfile,
  uses PostGIS 18 / 3.7, and builds the web bundle with Node 26 and the pinned
  pnpm version. Release acceptance requires independent digest selection,
  OS dependency and SBOM review, vulnerability review and deployment approval.
- Create a fresh dedicated Compose project/volumes for verification. PostgreSQL
  18's volume is mounted at `/var/lib/postgresql`. The initialization script
  provisions a restricted `openvietgis_runtime` role only on a fresh volume.
  Do not apply the fixture to an existing database or reset a volume.
- Set all secrets from an external protected secret store. The proposed
  fixture uses Compose interpolation; do not print rendered configuration with
  real secrets, commit secret environment files, or copy them into backups.
  Use distinct unpredictable session, CSRF, bootstrap and database credentials.
- Required variables: `POSTGRES_PASSWORD`, `RUNTIME_DB_PASSWORD`,
  `RUST_RUNTIME_DATABASE_URL`, `MIGRATION_DATABASE_URL`, `SESSION_SECRET`,
  `CSRF_SECRET`, `BOOTSTRAP_SECRET`, `PUBLIC_HTTPS_ORIGIN`,
  `OIDC_PROVIDERS_JSON`. Optional: `POSTGRES_USER`, `POSTGRES_DB`,
  `HTTP_PORT`, `OVG_RUST_FEATURES` (build candidates; see the comment in
  `docker-compose.prod.yml`). The runtime URL is a SQLx `postgresql://` URI to the restricted
  role at host `postgres`; the migration URL is the owner URI for the same
  database. Use correctly URL-encoded passwords and no query overrides.
  The only application service is the Rust API (SPEC 085); the FastAPI stack
  is recoverable from `backup/085-before-python-retirement-20261202`.
  The separate migration service receives the owner URL, runs `ovg-migrate` for Core
  and official module migrations, and must finish successfully before the API
  starts. Runtime role verification remains active. The API image runs as UID
  10001; writable artifact storage is separate from source.
- The frontend is bound only to loopback; a separately configured TLS reverse
  proxy must serve the public HTTPS origin and forward requests to that
  listener. Production Settings require HTTPS origins, secure cookies, and
  distinct application secrets of at least 32 characters. The production API
  CORS policy admits only the configured web origin. Production Settings also
  reject missing or non-HTTPS OIDC issuers. The web image serves current
  Studio at / and /app with SPA fallback for legacy invitation URLs. Hashed
  asset paths return 404 when absent; Vite .mjs workers have a JavaScript MIME
  type; SSE buffering is disabled and WebSocket upgrade is forwarded. The
  separate CAD relay and remote MCP service are not provisioned or enabled
  by this fixture.
- Configure Rauthy separately with approved HTTPS issuer/client settings,
  including the exact application redirect and trusted TLS chain.
  Authentication, bootstrap and tenant workflows with the selected provider,
  TLS termination, network restrictions, monitoring, rotation, backup
  retention, and operator approval remain acceptance gates.

## Verification boundaries

Validate configuration with dummy inputs only, e.g. using
`docker compose --env-file /dev/null -f infra/prod/docker-compose.prod.yml config --quiet`
after supplying a complete **synthetic** environment. Do not run this against
production secrets or a deployed Compose project. Configuration parse and Settings validation alone do not demonstrate that
images build, services start, migrations finish, external identity works, or
a production RPO/RTO is met.

For an already-running **synthetic** loopback HTTPS fixture with a locally
trusted test certificate, run the read-only packaging smoke. It deliberately
rejects public origins and refuses unverified fixture readiness masquerading
as release certification:

```sh
cargo run --locked -q -p ovg-ops -- check-self-host-fixture \
  --origin https://localhost:43291 --ca-cert /path/to/synthetic-localhost.crt
```

Use a fresh Compose project and volumes, unique port and synthetic data only.
The successful drill used a separate temporary TLS terminator and synthetic
session fixtures; it did not contact an external identity provider. It verified
real HTTP and WebSocket/SSE traffic, native GIS changes, CAD bytes, and Studio
browser modes. Stop the isolated project after verification and retain evidence
without retaining active sessions or publishing test credentials.

The recovery procedure uses signed v4 manifests with externally held keys; see
[recovery authentication](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/018-full-product-audit/remediation/G010-recoverable-backup/authenticated-recovery.md).
No release certification is granted by this profile.
