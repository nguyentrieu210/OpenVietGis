# Rust-native local development (development candidate)

This guide runs the Rust API, React frontend, PostGIS and Rauthy against a local development database. Install Rust 1.89 or later, Node 26, pnpm 12.21.0 and Docker Compose. Native host builds have separate requirements.

```bash
git clone https://github.com/nguyentrieu210/OpenVietGis.git
cd OpenVietGis
npm install --global pnpm@12.21.0
pnpm install --frozen-lockfile
```

Prepare the isolated Rauthy configuration and TLS, then start the identity stack and retrieve the generated client secret. Use the Vite callback at `http://127.0.0.1:5173/api/v1/auth/callback/rauthy`. [Local Rauthy setup](../infra/dev/RAUTHY.md)

Wait for the local PostGIS service before applying migrations.

```bash
docker compose -f infra/dev/compose.yaml -f infra/dev/compose.rauthy.yaml up -d --wait postgres
```

Use these database credentials and secrets only in the local fixtures. The commands below use Bash environment assignments.

```bash
export OPENVIETGIS_ENVIRONMENT=development
export OPENVIETGIS_MIGRATION_DATABASE_URL=postgresql://openvietgis:openvietgis@127.0.0.1:54329/openvietgis
export OPENVIETGIS_RUNTIME_DATABASE_URL=postgresql://openvietgis_runtime:openvietgis-runtime-dev@127.0.0.1:54329/openvietgis
export OPENVIETGIS_APPLICATION_SESSION_SECRET=openvietgis-local-session-example-only
export OPENVIETGIS_CSRF_SECRET=openvietgis-local-csrf-example-only
export OPENVIETGIS_BOOTSTRAP_SECRET=openvietgis-local-bootstrap-example-only
pnpm db:migrate
```

Set `OPENVIETGIS_OIDC_PROVIDERS` using the local Rauthy guide. Start the Rust API in the same shell. The launcher uses the restricted runtime role.

```bash
export OPENVIETGIS_WEB_BASE_URL=http://127.0.0.1:5173
export OPENVIETGIS_API_PUBLIC_BASE_URL=http://127.0.0.1:5173
pnpm dev:api
```

In a second terminal (`pnpm dev:web` defaults to port `8080`, so pass `-- --port 5173` when using the stock Rauthy bootstrap callback `http://127.0.0.1:5173/api/v1/auth/callback/rauthy`):

```bash
pnpm --filter @openvietgis/frontend dev -- --port 5173
curl -fsS http://127.0.0.1:8000/api/v1/health/ready
```

Open `http://127.0.0.1:5173` with the same literal host used in the callback. The development server proxies `/api` to port 8000. Sign-in opens the hosted Rauthy page and returns through the Vite proxy.

`pnpm db:migrate` applies the native SQL history with `ovg-migrate`. The development reset command requires `OVG_ALLOW_DESTRUCTIVE_RESET=<database>@<port>`. [Architecture](architecture.md) · [Release policy](community/RELEASE_POLICY.md)

Account migration and production cutover have their own acceptance requirements. [SPEC 085](../specs/085-native-identity-kanidm/spec.md)
