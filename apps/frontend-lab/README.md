# OpenVietGIS Frontend Lab — SPEC 084

Local-only React/Vite experiment for one shared Web + Desktop frontend. It does not replace the current apps/web-next application or packaged Studio.

## Run

From the repository root:

```sh
pnpm --filter @openvietgis/frontend-lab dev
```

- http://localhost:8080/ — new public landing page.
- http://localhost:8080/preview — anonymous, isolated experimental map workspace.
- http://localhost:8080/app — authenticated project dashboard; never falls back to the preview.
- Public routes: `/features`, `/download`, `/download/archive`, `/docs`, `/plugins`, `/community`, `/changelog`.
- Identity routes: `/login`, `/register`, `/forgot-password`, `/auth/callback`.
- Protected routes: `/app/projects`, `/app/organizations/:org/projects/:project`, `/app/projects/:id?organization=...`, `/app/account`, `/app/settings`, `/app/admin`.

Vite binds to loopback and uses strict port 8080. The API proxy points to 127.0.0.1:8000 (override the local port with `OPENVIETGIS_API_PROXY_PORT`). The public site remains usable if the API is unavailable. No production API, production credentials, or native Tauri integration are configured here.

## Shared foundations

Use the pinned official Arco React components, icons and theme through packages/ui-react and generated Arco tokens from packages/design-tokens. Do not add a competing component or design-token library. The landing page reuses the existing public capability/release registry, brand, approved VietQR and real product screenshots in apps/web-next. Public pages are routed locally and reuse the shared release manifest and documentation guide index. The marketplace reads official source manifests and published API catalogs, with an explicit warning when the server is unavailable. The local map Workbench is explicitly labeled Preview.

## Verify

With the dev server running:

```sh
pnpm --filter @openvietgis/frontend-lab build
node apps/frontend-lab/tests/landing-smoke.mjs
node apps/frontend-lab/tests/header-smoke.mjs
node apps/frontend-lab/tests/router-smoke.mjs
```

The browser smoke uses an installed Playwright Chromium, or Chrome selected by CHROME_PATH (the standard Windows Chrome path is detected). It checks the responsive layout from 320–1920px, actual assets, theme, VI/EN, modal interactions and local workspace navigation. Screenshots go to the ignored test-results directory.

## Public navigation and identity

The local landing header follows the owner's Arco reference: app switcher, Ctrl/Cmd+K public navigation search, grouped mega menus, real capability content, and upstream palette/motion tokens. Search shares the existing accent-insensitive discovery helper; it does not register or execute GIS commands. The local brand mark is an independently authored folded-map SVG using Arco Blue 6/5 and Cyan 7. Header, footer, local workspace and browser favicon share the new identity. Existing verified product screenshots and the live application's branding are not modified.

Regenerate the local SVG/PNG/ICO and web manifest assets from the single editable mark:

```sh
node apps/frontend-lab/scripts/generate-brand.mjs
node apps/frontend-lab/tests/header-smoke.mjs
```

This is a browser-tested local candidate. The Windows executable icon, native mobile app icons and production rollout remain outside this change.

## Authentication and project dashboard

The React Router candidate uses the existing client SDK and backend OIDC contract. Credentials, password recovery and registration remain owned by Keycloak or the configured provider. The same-origin Keycloak frame follows the provider's own registration/recovery links; other identity providers use top-level navigation. Callback messages are checked against origin and source window, and the server's `/me` response must confirm the active session. Return destinations are restricted to local protected paths. Logout uses the existing CSRF contract. A missing API or denied project never opens the anonymous map under a real project identity.

For actual end-to-end login, start an isolated local PostgreSQL/PostGIS, Keycloak and Rust API according to [Rust quickstart](../../docs/QUICKSTART.md) and [identity validation guide](../../specs/002-identity-organization-tenancy/quickstart.md). Configure the backend `OPENVIETGIS_WEB_BASE_URL` and `OPENVIETGIS_API_PUBLIC_BASE_URL` to the same local frontend origin (e.g. `http://127.0.0.1:8080`), and register the matching backend OIDC callback with the test provider. If using a same-origin local Keycloak reverse proxy, set `OPENVIETGIS_KEYCLOAK_PROXY_PORT` to its loopback port (e.g. 18080), and configure the provider's public issuer and redirect URLs consistently. Do not use production credentials or a production proxy.

The protected dashboard reads real organizations/projects, identity links, and permitted organization members using the SDK. Project detail and read-only admin are a migration slice: the new Workbench is not yet connected to real project data, and create/edit organization/project, permission administration and native host consent are not implemented in this candidate. Existing native/QGIS/offline entrypoints remain on the legacy application; the HTTP lab explicitly rejects those entrypoints rather than bypassing their requirements.

The router smoke uses the actual local server for public routes and the unavailable-API path; separate Playwright request interception fixtures exercise the SDK/session and navigation contracts. Passing those fixtures is **not** evidence of actual Keycloak, database, native-device or production authentication. No fixture authentication or simulated account is shipped in runtime code.

## Transitional VPS public-site deployment

For an owner-authorized dev migration, build with `VITE_OVG_PUBLIC_CUTOVER=1` and, if the identity issuer uses a different origin (such as dev.openvietgis.cloud), `VITE_OVG_AUTH_TOP_LEVEL=1`. The asset base is /ovg084/. Serve the new HTML only on the public routes, identity dialog routes, /auth/callback and /preview; preserve the existing /app, scoped project, native consent/callback, offline, QGIS, invitation and developer entrypoints. The authentication callback confirms /me, then hands the protected URL back to the existing complete application via a real browser navigation. The new read-only dashboard remains local until its replacement workbench meets parity. Do not rewrite the shared Keycloak issuer, API or cookie configuration. Do not activate the public cutover on live until its release gates pass.
