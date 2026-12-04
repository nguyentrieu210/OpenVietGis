# Shared React UI and Workbench — SPEC 084

The root pnpm workspace is the dependency authority. Use official Arco React
2.66.18, Dockview 8.10.0 and TanStack Table/Virtual; the retired Base UI
candidate and its isolated npm lockfile are no longer used.
Use `pnpm install --frozen-lockfile` at the repository root, then
`pnpm --filter @openvietgis/ui-react typecheck`, `build` and `test`.
React and ReactDOM are shared with the canonical application. Preserve native
control semantics where required and use the shared HostedDialog focus owner.

Web and Desktop use the shared Workbench frame, command menu, dockable toolbar,
panel registry and semantic tokens. The following historical milestones are
retained as implementation notes, not current release qualification.

## W3 workbench candidate
Import Workbench from the package or dedicated source boundary. Dockview React 8.10.0 (MIT) wraps registered trusted host panels. Same-window floating only; no browser or native popout capability. Layout is local, account/project/workspace scoped, versioned and bounded. Unknown renderers and malformed/popout layouts fall back to a preset. Renderer `always` preserves tested synthetic canvas state across moves. Explicit reset may remount panels; host must provide canReset and veto with unsaved edits. Scope change intentionally remounts. No real map integration yet. Production host should lazy-load the workbench; isolated combined demo bundle is not a production benchmark.

## W4 GIS/CAD UI
Import from `@openvietgis/ui-react/gis`. Includes LayerTree, Legend, CrsSelector, SymbolPreview, SymbolEditor, ColorRamp, CoordinateInput, SnapToolbar and PropertyEditor. Controlled host inputs and explicit callback intents; no direct API calls, projection, geometry writes, snapping math or renderer replacement. Scope styles to component classes. CRS catalog/axis policy, permission flags, data and revisions come from trusted host. ColorRamp is a linear sRGB preview, not the classification engine. Host handles conflict checks, permission enforcement and existing style/snap services. Demo is isolated; production adapters and parity remain pending.

## W5–W11
Exports `./data`, `./commands`, `./plugin`, `./preferences` and `./preferences.css`. TanStack grid consumes host-provided data/query, virtualizes rows and emits revision-bound edits. VirtualTree consumes flattened visible host nodes. SPEC075 presentation adapter accepts trusted parsed session only (host owns authority and revocation); does not implement signed envelope parsing. Commands expose CoreCommand-compatible views; do not activate a second global listener next to legacy CoreCommandBar. Preferences are opt-in host-owned. Demo supports `?platform`, `?gis`, `?workbench` with lazy imports. Native components are in packages/ui-flutter; no Flutter SDK qualification yet.
Use the root frozen pnpm install for integrated qualification. No separate npm lockfile. Do not claim full migration or release from isolated demo gates.
