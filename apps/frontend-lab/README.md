# OpenVietGIS Frontend Lab — SPEC 084

The Web and Tauri Desktop source builds use the React router in `src/main.tsx`. The existing GIS, CAD and native project modules are shared through `apps/web-next/src`. Tauri embeds the output of the compatibility build at `apps/web-next/dist`.

## Run

From the repository root:

```sh
pnpm --filter @openvietgis/frontend-lab dev
```

- http://localhost:8080/ — new public landing page.
- http://localhost:8080/preview — compatibility redirect to the authenticated Workbench.
- http://localhost:8080/app — authenticated Workbench. The project catalog is at `/app/projects`.
- Public routes: `/features`, `/download`, `/download/archive`, `/docs`, `/plugins`, `/community`, `/changelog`.
- Identity routes: `/login`, `/register`, `/forgot-password`, `/auth/callback`.
- Protected routes: `/app/projects`, `/app/organizations/:org/projects/:project`, `/app/projects/:id?organization=...`, `/app/account`, `/app/settings`, `/app/admin`.

Vite binds to loopback and uses strict port 8080. The API proxy points to 127.0.0.1:8000 (override the local port with `OPENVIETGIS_API_PROXY_PORT`). The public site remains usable if the API is unavailable. The packaged Studio origin selects its typed native adapter.

## Shared foundations

Use the pinned official Arco React components, icons and theme through packages/ui-react and generated Arco tokens from packages/design-tokens. Do not add a competing component or design-token library. The landing page reuses the existing public capability/release registry, brand, approved VietQR and real product screenshots in apps/web-next. Public pages are routed locally and reuse the shared release manifest and documentation guide index. The marketplace reads official source manifests and published API catalogs, with an explicit warning when the server is unavailable.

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

The shared React router uses the client SDK and the existing Rauthy-backed application session. The server confirms the actor through `/me`. Login accepts scoped local return paths. Logout and sign-out from all devices use the server CSRF contract. For an end-to-end login on an isolated PostgreSQL/PostGIS database, follow the [Rust and Rauthy quickstart](../../docs/QUICKSTART.md).

The project catalog, organization list, account and administration screens use the SDK. Opening a project enters its existing scoped Workbench. Native consent, offline field packages, invitation acceptance, QGIS pairing and plugin publishing enter through this router. The browser smoke uses controlled HTTP responses to verify session transitions and navigation. Provider qualification requires the real issuer and database.

## VPS realtime development (SPEC 084)

The owner-designated DEV endpoint is `https://dev.openvietgis.cloud/`. On VPS1, the active checkout is `/opt/ovg-084-public-40e7188b` on `experiment/084-product-architecture`. Inspect `systemctl show openvietgis-084-dev.service -p WorkingDirectory -p MainPID` and Git status before editing. The service uses `apps/web-next/vite.vps-dev.config.ts`, the existing full Workbench, and the Arco public shell. All DEV application documents use the single SPEC 084 Router. Existing full Workbench and native feature components mount as lazy children instead of selecting the former web entry or router. React Fast Refresh uses `wss://dev.openvietgis.cloud/__ovg_hmr`. The DEV API remains on loopback 18097 through the existing ingress. The shared canonical Keycloak realm is exposed to the browser through the DEV-only front-channel proxy; the login form, browser realm resources, session cookies and application callback stay on DEV. Backend issuer and token verification remain unchanged. External social providers retain their own consent and broker requirements.

For source changes, edit the active VPS checkout and inspect the browser/HMR result. **Do not run the production build or copy dist on every frontend edit.** New source files must be readable by the unprivileged systemd service (use a public-source umask such as 022). Keep secrets, private data and credentials outside this isolated public-code checkout. Only a dependency/configuration change requires a restart or dependency installation. The local frontend lab on 8080 remains a separate optional development entry.

Initial provisioning (or a pinned Cesium dependency change) uses the existing dependency installation and asset preparation:

```sh
export PATH=/opt/node-v26.13.1/bin:$PATH
pnpm install --frozen-lockfile --filter @openvietgis/web-next... --filter @openvietgis/frontend-lab...
OPENVIETGIS_API_PROXY_PORT=18097 node --input-type=module -e 'await import("./apps/web-next/vite.config.ts")'
```

Prepare permissions for the public-code service, then use the existing systemd unit with `DynamicUser=yes`, a dedicated writable cache, read-only source, and `OVG_VPS_DEV_ASSETS_READY=1`. Its dev-only flags are `VITE_OVG_VPS_DEV=1`, `VITE_OVG_PUBLIC_CUTOVER=0`, and `VITE_OVG_AUTH_TOP_LEVEL=0`. The former public-only cutover is no longer the active DEV runtime. The Nginx DEV ingress proxies HTTP and HMR to 127.0.0.1:18584, retaining the API and canonical identity routes. Keep old hashed assets and offline shell available for already-open tabs. The previous DEV ingress is preserved at `/etc/nginx/sites-available/openvietgis-dev.conf.pre-realtime-084` for a deliberate rollback. The protected Workbench is not replaced by the anonymous preview. The DEV auth ingress includes /etc/nginx/snippets/openvietgis-084-dev-auth.conf; preserve the narrow Location/HTML browser URL rewrites, never rewrite token payloads or issuer claims. Previous config: /etc/nginx/sites-available/openvietgis-dev.conf.pre-dev-auth-084.

The source-dev config is not a production hosting configuration. It intentionally serves public repository source and denies sensitive files/outside paths; LIVE remains on the release-image deployment. HMR, actual DEV same-origin credential form navigation, and a read-only browser session fixture through the single Router are distinct evidence; do not claim actual account login, external social-provider qualification or complete feature parity from a fixture.

## Adaptive Workbench

The approved workbench layout uses a compact left activity rail (Home, GIS, CAD, Flycam, 3D, Data, Layout, Plugin, AI), contextual menus and tools, Browser above Layers, and the existing map/drawing/scene canvas and Dockview workspace. The real account menu sits at the bottom of the rail. ProjectWorkbenchFrame supplies the shared rail. LiveStudio and DesktopEntry bind its actions to their project commands. ModeCoordinator continues to enforce renderer transitions and editing/capability guards; GIS-based work areas filter the existing command catalog and remember the area within the existing user/project scope. Data-source browser entries open the existing source manager or integrations. The GIS command palette uses the existing CoreCommand host execution path and Arco controls.

Focused browser regression on the active DEV source server:

```sh
OVG_TEST_LOOPBACK=1 node apps/frontend-lab/tests/adaptive-workbench-smoke.mjs
node --test apps/web-next/command-search.test.mjs apps/web-next/dock-sizing.test.mjs
pnpm --filter @openvietgis/frontend-lab typecheck
```

The browser test uses read-only intercepted API fixtures and the real workbench components. It checks contextual GIS work areas, preserved map DOM across CAD/GIS, the account menu, source manager, command palette and responsive widths. External map resources are blocked; this is not a real-data GIS, 3D renderer, identity, offline or native packaged-host acceptance test. CAD/3D retain their existing specialist tools; Flycam currently exposes existing raster tools rather than a new photogrammetry engine. Separate automatic layout profiles for every work area, universal CAD/3D palette, full dedicated editors and the integrated browser remain subsequent work. The DEV flag does not qualify a production or Desktop release. Authentication, backend and LIVE deployment remain unchanged.
