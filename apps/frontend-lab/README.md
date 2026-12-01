# OpenVietGIS Frontend Lab — SPEC 084

Local-only React/Vite experiment for one shared Web + Desktop frontend. It does not replace the current apps/web-next application or packaged Studio.

## Run

From the repository root:

```sh
pnpm --filter @openvietgis/frontend-lab dev
```

- http://localhost:8080/ — new public landing page.
- http://localhost:8080/app — existing experimental map workspace.

Vite binds to loopback and uses strict port 8080. The separate API proxy points to 127.0.0.1:8000 and is not used by the landing page. There is no production account, live project or native Tauri integration in this lab.

## Shared foundations

Use the pinned official Arco React components, icons and theme through packages/ui-react and generated Arco tokens from packages/design-tokens. Do not add a competing component or design-token library. The landing page reuses the existing public capability/release registry, brand, approved VietQR and real product screenshots in apps/web-next. Actual sign-in, downloads, documentation and plugin marketplace remain linked to the official product; the local Workbench is explicitly labeled Preview.

## Verify

With the dev server running:

```sh
pnpm --filter @openvietgis/frontend-lab build
node apps/frontend-lab/tests/landing-smoke.mjs
```

The browser smoke uses an installed Playwright Chromium, or Chrome selected by CHROME_PATH (the standard Windows Chrome path is detected). It checks the responsive layout from 320–1920px, actual assets, theme, VI/EN, modal interactions and local workspace navigation. Screenshots go to the ignored test-results directory.

## Public navigation and identity

The local landing header follows the owner's Arco reference: app switcher, Ctrl/Cmd+K public navigation search, grouped mega menus, real capability content, and upstream palette/motion tokens. Search shares the existing accent-insensitive discovery helper; it does not register or execute GIS commands. The local brand mark is an independently authored folded-map SVG using Arco Blue 6/5 and Cyan 7. Header, footer, local workspace and browser favicon share the new identity. Existing verified product screenshots and the live application's branding are not modified.

Regenerate the local SVG/PNG/ICO and web manifest assets from the single editable mark:

```sh
node apps/frontend-lab/scripts/generate-brand.mjs
node apps/frontend-lab/tests/header-smoke.mjs
```

This is a browser-tested local candidate. The Windows executable icon, native mobile app icons, production identity and authentication migration remain outside this change.
