# SPEC 080 — Universal Dockview Workbench & Window Management Platform

Parent roadmap: R004 Map Workspace; R014 Module Framework. Related: R006, R007, R008, R009, R012, R013, R015. Extends SPEC 072, 074, 075 and 077; does not replace existing engine, permissions or plugin runtime.

## Purpose
OpenVietGIS provides a single professional, keyboard-first Workbench for GIS, CAD, 3D, data, processing, printing, AI and installed modules on Web and Desktop. Dockview is the layout adapter, not a data or authorization engine. Mobile shares semantic contributions and commands but presents touch-first navigation rather than desktop docking.

## Workbench and panels
A typed, versioned host registry supports core, document-instance and declarative plugin panels with stable namespaced IDs, localized titles, placement, size constraints, lifecycle, capability requirements and persistence policy. Hosts can add, remove, activate and move panels without remounting unrelated renderers. Plugin install, upgrade, permission revocation, disable and uninstall reconcile registry and saved layouts safely. Unknown or unauthorized components cannot be instantiated. Third-party contributions use the existing SPEC 075 declarative allowlist; no arbitrary executable UI or privileged IPC.

Tabs, splits, edge docking, floating groups, maximize/restore, auto-hide, keyboard movement, contextual menu, open/close/reopen, reset and focus are available through the unified command registry. Persistent documents cannot silently close. Unsaved work requires a save/discard/cancel decision; presentation state never substitutes for business state. A blocked operation prevents incompatible layout actions and mode switching. Localized compact controls, focus management, light/dark/system tokens and accessible touch targets follow SPEC 077.

## Documents and spatial engines
Independent GIS maps, CAD drawings, Cesium scenes, point clouds, attribute tables, reports and print layouts have stable document and viewport identities, scoped selections, CRS, camera, undo/redo and editing sessions. Users can view multiple documents simultaneously and optionally link compatible camera or selection groups with explicit CRS conversion and no unintended write propagation. Dragging, splitting, hiding or restoring a panel preserves engine identity and unsaved edits; inactive rendering is throttled and resources are disposed when safe. CAD and GIS retain their existing source/version, entity fidelity, change history and permissions.

## Module integration
Core exposes a stable panel contribution contract through the existing SDK and command registry. Domain modules such as house numbering can contribute independent panels, toolbars and commands without Core importing domain code or maintaining a rival docking system. Existing business dialogs and human confirmation remain authoritative. Processing toolbox/jobs, AI/MCP, catalog, layers, symbology, inspector, printing, history, collaboration and data exploration use the same host contract; tools retain their own capability and authorization checks.

## Workspace and windows
Users can create, rename, duplicate, switch, reset, import and export named GIS/CAD/3D/AI/analysis/custom presets. Layout metadata is isolated by account, organization, project and workspace, versioned, bounded and validated. Persistence is resilient to corrupted layouts, removed plugins, viewport changes and unavailable engines; local fallback works offline and server synchronization resolves revisions without exposing other tenants. Layout export excludes credentials, data payloads and executable code.

Browser popouts and Desktop native windows require explicitly negotiated host capabilities and isolated trusted origins, scoped messages, close/rejoin behavior and safe recovery across displays. Unsupported platforms show an explicit unavailable reason; same-window floating remains available. Window geometry is clamped to available monitors. Detached documents preserve one authoritative editing session and do not duplicate writes.

## Compatibility and performance
Existing GIS, CAD, 3D, editing, authentication, offline, collaboration and plugin workflows remain functional. Legacy DockLayout, splitters and CSS are retired only after their consumers migrate with functional parity; classic recovery remains until the new shell is qualified. Web and Desktop reuse the same React frontend. Lazy engine loading, bounded renderer counts, resize scheduling and resource cleanup preserve interactive performance. Layout operations never change tenant, source CRS, permissions or data. No cross-tenant layout restore, arbitrary window URLs, hidden authorization bypass or automatic activation of unqualified capabilities.
