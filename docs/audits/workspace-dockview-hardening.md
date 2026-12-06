# Workspace Dockview — layout and design-system hardening

Base: `4fa9aff` (main, merge PR #142). Separate from the six local interaction/transaction commits on `fix/workspace-selection-lifecycle`; they are not silently overwritten or integrated here.

## Current architecture

Main already defaults to Dockview and contains 13 core panel registrations (map, layers, inspector, attributes, three comparison maps, temporal, processing, modeler, AI, scene, overview), validated dynamic plugin panel contributions, per-scope persisted layouts, workspace catalogs, reset, Vietnamese controls and optional read-only popout. Keep these rather than replacing them. The shared `@openvietgis/ui-react/workbench` is the layout owner; its React registry manages visibility and revocation. Existing `design-system.css` loads prefixed Tailwind theme/utilities without Preflight plus shared design tokens and compatibility styles; do not add a second Tailwind reset.

## Changes

- Switching, creating, copying, importing or loading a saved workspace updates the catalog and remounts only the scoped Workbench, not the browser page. The old API is cleared before the new scope mounts. GIS host state is not reset by document navigation; map/panel components may remount. Existing layout save/validation and asynchronous epoch guards remain. No claim of preserving unsaved panel-local state across a scope change.
- Require visible groups and no detached windows before explicitly saving/switching/exporting/syncing layouts; don't persist transient hidden/popout state. Remove stale hidden-group IDs on registry revocation so persistence can resume. Existing panel movement remains local and does not remount map in the same scope.
- Lock layout editing while map focus is active or an edit operation or polygon selection is in progress. Preserve GIS/3D mode policy. Remove the classic-layout button from the normal Dockview shell. (Superseded: the `?dockview=0` compatibility route and the classic layout were removed on 2026-12-04, see below.)
- Use shared Button/Input/Select primitives, design tokens, accessible toolbar name/focus indication, bounded mobile toolbar and responsive presets content. Do not remove existing domain-specific CSS or add global preflight.

## Verification

- `packages/ui-react`: TypeScript noEmit passed; 10/10 Chromium Playwright workbench tests passed (tab/split/float, canvas identity, resize, reset, scopes, invalid layout, plugin revocation, persistence, lock, hide/reveal, workspace switch without page navigation, revoked hidden group persistence). Two new tests cover Workbench scope remount and registry cleanup; they do not mount authenticated LiveApp or StudioDockview end-to-end.
- `apps/web-next`: full TypeScript noEmit passed with reused cached dependency links pointing to the current checkout's workspace packages. No release build/deploy or authenticated browser qualification. No CI run.
- Remaining: ~~remove compatibility shell after real GIS/CAD/3D/plugin parity~~ (done on 2026-12-04, see below); audit old DockLayout preference consumers, all legacy CSS selectors, keyboard/tool interactions, tablet/mobile and authenticated workspace switching, then integrate the six local interaction fixes on current main with conflict resolution and full regression.

## Classic layout removed, 2026-12-04

Commit `2cf9370e` removed the classic layout and the `?dockview=0` compatibility route. The owner confirmed this was intentional. Dockview is now the only Workbench. An old `?dockview=0` link still opens the Dockview Workbench; `apps/frontend/spec077-baseline-smoke.mjs` checks this ("legacy dockview=0 link opens the Dockview Workbench"). The `apps/web-next` paths named in this audit now live under `apps/frontend`.

## Integrated candidate, 2026-11-30

All seven original commits were cherry-picked on main `1bb9d7b`; the LiveApp conflict preserves main's `setReady(false)` on map recreation. Additional fix: observe actual Workbench body size and explicitly call Dockview layout on resize, with cleanup and positive dimensions. The smoke contract now checks the canvas reaches the viewport right edge in the tested two-panel fixture, not merely that canvas and its stale parent agree. The plugin test uses Dockview panel controls in hosted mode and retains the classic assertion only on the compatibility route. Added real LiveApp fixture for selection-box release inside/outside, Escape and subsequent gesture.

Evidence on this isolated candidate: frontend TypeScript and UI React TypeScript passed; 406/406 Vitest, 87/87 Node tests, 9 renderer scenarios, 10/10 Workbench browser tests (repeated after resize fix), Vite build and offline shell passed. Loopback synthetic API browser smoke passed for GIS shell/CAD switching, plugin Số nhà, and actual LiveApp selection gesture. Final shell exit 0, viewport/canvas widths 1280/1030, 1440/1159, 1920/1545, 768/618, 390/270, return 1280/1030. Earlier smoke timed out after printing pass; rerun succeeded. Earlier build dependency resolution fixed by wiring existing cache into isolated checkout, not bypassing source checks. Node runtime used v22.23.5 rather than manifest Node 26; reused cached dependencies, not a clean locked install. No real multi-user DB test, authenticated production data, native device, comprehensive 3D/CRS qualification, or release CI. Legacy compatibility remains pending those gates. No push/merge/deploy.
