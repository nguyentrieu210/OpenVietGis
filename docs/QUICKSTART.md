# Rust-native local development (development candidate)

This guide uses the current Rust server and React frontend. Use only a local development database, never production. Requirements: Rust 1.85.1, Node 26, pnpm 12.21.0, Python 3.13 via uv, Docker Compose, GDAL/Python worker dependencies where required. Native host builds have separate requirements.

```bash
git clone https://github.com/nguyentrieu210/OpenVietGis.git
cd OpenVietGis
npm install --global pnpm@12.21.0
pnpm install --frozen-lockfile
uv python install 3.13
uv sync --locked --project apps/api
pnpm dev:identity
docker compose -f infra/dev/compose.yaml up -d --wait postgres
```

Local migration setup, Bash syntax (on Windows use PowerShell environment assignments). These credentials and secrets are development fixtures only. For real deployments, generate distinct secrets and restrict the database/network.

```bash
export OPENVIETGIS_ENVIRONMENT=development
export OPENVIETGIS_DATABASE_URL=postgresql+psycopg://openvietgis:openvietgis@127.0.0.1:54329/openvietgis
export OPENVIETGIS_MIGRATION_DATABASE_URL="$OPENVIETGIS_DATABASE_URL"
export OPENVIETGIS_RUNTIME_DATABASE_URL=postgresql+psycopg://openvietgis_runtime:openvietgis-runtime-dev@127.0.0.1:54329/openvietgis
export OPENVIETGIS_APPLICATION_SESSION_SECRET=openvietgis-local-session-example-only
export OPENVIETGIS_CSRF_SECRET=openvietgis-local-csrf-example-only
export OPENVIETGIS_BOOTSTRAP_SECRET=openvietgis-local-bootstrap-example-only
pnpm db:migrate
```

Start Rust using the restricted runtime role, not the migration owner. Keep the variables above in the same local shell.

```bash
export OPENVIETGIS_DATABASE_URL=postgresql://openvietgis_runtime:openvietgis-runtime-dev@127.0.0.1:54329/openvietgis
export OPENVIETGIS_BIND_ADDR=127.0.0.1:8000
export OPENVIETGIS_WEB_BASE_URL=http://127.0.0.1:5173
export OPENVIETGIS_API_PUBLIC_BASE_URL=http://127.0.0.1:5173
cargo build --locked -p openvietgis-api-rust
cargo run --locked -p openvietgis-api-rust
```

In a second terminal:

```bash
pnpm dev:web
curl -fsS http://127.0.0.1:8000/api/v1/health/ready
```

Open http://127.0.0.1:5173. Read [local identity setup](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/002-identity-organization-tenancy/quickstart.md) and configure OPENVIETGIS_OIDC_PROVIDERS with the actual local issuer/client, redirect URI, and test credentials before sign-in. Do not reuse real secrets. The development Keycloak realm is a fixture. The public site is independent of authenticated workspace operations.

`pnpm dev:api` starts the Rust API (`tools/native-dev-runtime.mjs api`, restricted runtime role, database only on the dev compose port 54329) and `pnpm db:migrate` applies the native SQL history with `ovg-migrate`; `pnpm dev:reset` needs `OVG_ALLOW_DESTRUCTIVE_RESET=<database>@<port>`. FastAPI and Alembic remain only as the non-default rollback/reference profile (`pnpm db:migrate:alembic`, the hybrid compose) and for compatibility/qualification workflows. See [hybrid qualification](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/064-rust-platform/quickstart.md), [architecture](architecture.md), and [release policy](community/RELEASE_POLICY.md).

This proposed quickstart is source-checked; clean-host execution and complete identity qualification are still required for SPEC 078 acceptance.

Active identity migration requirements: [SPEC 085](../specs/085-native-identity-kanidm/spec.md). Legacy setup instructions are historical and do not prove current provider readiness.
