# SPEC 081 — OpenVietGIS Professional Desktop Workbench & UAV Photogrammetry

**Product name:** OpenVietGIS Studio. Use the official OpenVietGIS mark in the window, welcome screen and installer. Retain application identifier and data paths.
**Parent roadmap:** R004, R014, R015.
**Status:** Proposed product requirements  
**Platforms:** Windows, Linux, macOS (existing Tauri + React + Rust Desktop).  
**Related:** SPEC 072, 074 (Native Desktop), 075 (plugins), 076 (tile-native photogrammetry), 077 (design system), 080 (Dockview).

## 1. Product intent

OpenVietGIS Desktop shall be a professional spatial production application rather than a collection of developer test controls. It shall provide complete, coherent user workflows for GIS, CAD, 3D, surveying, data management, UAV photogrammetry, analysis and publishing. QGIS, ArcGIS Pro, AutoCAD, Blender, VS Code and Agisoft Metashape provide interaction references, not branding, proprietary assets or a requirement to duplicate their internals.

The existing DesktopEntry presents raw project-ID buttons, Wave labels, experimental storage controls, a sparse File menu, a diagnostic CRS command and an empty initial canvas. These are not appropriate as the primary product UI. Preserve working native functionality but move diagnostics into an explicitly opened diagnostic area. User-facing features use meaningful names, localized messages and actual capability states.

Standalone offline operation without an account is first-class. Connected and hybrid workflows are optional. The application must never represent an unavailable capability, partial photogrammetry pipeline or unverified output as production-ready.

## 2. Shared architecture and boundaries

Reuse the existing Tauri host, Rust engine, typed native transport, React frontend, shared design tokens and semantic command registry. The Desktop shell uses the shared component library and SPEC 080 Dockview contract with a native host adapter; no second frontend application, renderer, docking framework, plugin runtime, database or permission model is introduced. SPEC 074 owns local storage and native capabilities, SPEC 075 owns plugin lifecycle, SPEC 076 owns photogrammetry computation and provider contracts, SPEC 077 owns design language, and SPEC 080 owns panel/document/window lifecycle. SPEC 081 defines the product-facing shell and interaction behavior across them.

The current DesktopProject and UnifiedWorkbench features remain accessible wherever supported. Storage selection and migration are deliberate, never silently triggered by appearance changes. Standalone projects remain on local storage; cloud identity, upload, worker sharing and synchronization require explicit authorization. Native file operations remain within approved IPC capabilities. Web-only authentication and remote map services must not be required to start a local project.

## 3. First launch, project home and document lifecycle

The initial screen is a polished product home inside the normal application frame. It offers New Project, Open Project, recent projects, templates and recovery. Templates include GIS, CAD, 3D, UAV Photogrammetry and blank workspace. A user can name a project, choose a supported storage location and select its CRS without an account. If a property is unsupported by the underlying project format, the UI must explain the limitation or use supported metadata instead of pretending it was persisted.

Recent projects show readable names, paths, last-opened dates, format and optional thumbnails. Legacy ID-only projects receive a readable fallback; internal IDs remain in details rather than primary buttons. Open, rename, close, backup, restore, import and export use appropriate native dialogs and clear progress. Missing files, read-only directories and incompatible versions offer actionable recovery. No automatic deletion or overwrite. Unsaved changes present Save / Discard / Cancel on closing or switching a document or project. Crash recovery distinguishes recoverable session state from durable saved data.

A project may hold maps, drawings, scenes, imagery surveys, processing jobs, layouts and reports. Each document has a stable identity and independent selection, editing and view state. Documents are shown as tabs and may be split or detached when host capabilities permit. The project home is not a permanent sidebar occupying production screen space.

## 4. Desktop shell and information architecture

The normal production layout comprises:

- Title bar: application mark, project/document name, unsaved indicator and platform-native window controls.
- Menu bar: File, Edit, View, Project, Layer, GIS, CAD, 3D, Photogrammetry, Processing, Plugins, Window, Help, with appropriate Vietnamese localization. Menu entries and shortcuts invoke shared semantic commands rather than duplicate implementations.
- Workspace selector: GIS, CAD, 3D, Photogrammetry, Analysis, Layout, and custom presets. Switching changes tools and panels without losing the current project or unsaved work.
- Compact contextual toolbar: common open/save/undo/redo, navigation, selection and editing actions; domain-specific toolbar groups show only relevant commands. Ribbon-style grouping is collapsible and does not consume an excessive viewport.
- Left dock: project browser, layers, local data sources and workspace-specific resources. Center: map, drawing, scene, survey image or document viewport. Right dock: properties, inspector, symbology, measurements, tool options or AI. Bottom dock: attribute tables, CAD command line, processing jobs, messages or photogrammetry photo strip.
- Status bar: current mode, CRS, coordinates, scale/zoom, selection count, snapping, local/connected state, background jobs and resource warnings where applicable.

Dockview supports tabbing, edge docking, resizing, floating, maximize/restore, panel reopening, named layouts and reset via SPEC 080. Native multi-window and multi-monitor operation preserve document and editing identity when supported. Unsupported detachment remains visibly unavailable with a reason; no simulated second window. Resizing must preserve usable canvas and scroll regions without overlapping controls. At 1366×768 and higher common desktop resolutions the default shell remains usable; narrower windows collapse secondary groups, retain reachable commands and never require whole-window horizontal scrolling. OS display scaling, multiple monitors, keyboard focus and platform conventions are respected.

Ctrl+K (Cmd+K where appropriate) opens a centered command palette with localized names, aliases, recent commands and capability-aware results. Keyboard shortcuts, tooltips, search, context menus and toolbar actions are consistent. Escape cancels the active interaction where safe. Space-pan must work in applicable map/CAD views without intercepting text input. Commands that cannot run explain the missing prerequisite rather than silently doing nothing.

## 5. GIS workbench

The GIS workspace provides the existing supported map renderer, layer tree with groups and visibility, ordering, legends, source and edit state, data browser, attribute table, layer properties, symbology, labels, filters, selection, snapping, feature creation and geometry/attribute editing. Menus and toolbars surface existing supported spatial operations, measurement, CRS transformation and import/export. Map scale, coordinates and current CRS remain visible. Existing offline raster/vector sources remain usable without network basemaps. Unavailable source types and algorithms are identified before execution.

The attribute table supports virtualized large datasets where supported, sorting, filtering, selection synchronization, editing and clear validation. Right-click layer and feature actions respect permissions and editing state. Map rendering and edits remain connected to native project data, not mock browser objects.

## 6. CAD and 3D workbenches

CAD provides drawing tabs, layer controls, contextual editing, object properties, command palette/command line, coordinate entry, object snaps, precision measurement, zoom/pan, supported primitive creation and entity modification. Preserve existing DXF entity identity, handles, layer, color, lineweight and native engine fidelity. Unsupported entities are visible as such and must not be silently corrupted on save.

3D provides scene navigation, scene tree, model/point-cloud/terrain properties, camera tools, clipping and measurement where supported. GIS layers, CAD drawings and UAV-generated products may be linked through explicit coordinate and source contracts. Independent view state is preserved. No unnecessary duplicate GPU renderers.

## 7. UAV Photogrammetry workspace — first-class product module

Photogrammetry is a top-level workspace and menu, not merely an import dialog or external website link. Its user-facing workflow should be comparable in organization to Agisoft Metashape: one project containing image sets, reconstruction blocks/chunks, control points, cameras, processing stages and derived geospatial products. It reuses SPEC 076 providers and processing engine through typed native job and artifact contracts. Unsupported stages remain clearly unavailable until their real computation exists; a demo, fabricated output or fake progress is prohibited.

### 7.1 Survey project and imagery

Create or open a UAV survey project; add image files or directories through native file pickers, drag-and-drop and supported batch import. The photo list and thumbnail strip display capture time, dimensions, camera, location, coordinate accuracy, orientation and status when available. Users can inspect full-resolution images, zoom, compare, filter, disable/re-enable images, inspect missing or duplicate files and group photos by flight or reconstruction block. Original files are not modified. EXIF/GNSS/EO metadata and supported flight logs are parsed via existing capabilities. Flight positions and trajectories appear on a map where coordinate data exists; absent or invalid positions are explicitly identified.

The survey tree groups source photos, cameras/calibration, reference data, masks, alignment, sparse/dense points, surfaces, terrain/elevation, orthomosaics, meshes, reports and exported products. Multiple chunks retain independent parameters, CRS, job status and products. Users may duplicate supported configuration without duplicating all source imagery.

### 7.2 Reference, calibration and ground control

Provide a reference panel for image positions, orientations, camera calibration, CRS and accuracy. GCP/checkpoint import accepts supported coordinate formats with explicit field mapping, axis order, horizontal/vertical CRS, units and uncertainties. Users can create, name, inspect and mark control points on multiple photos with zoomed views, review residuals and distinguish control from independent checkpoints. Reference weighting, camera optimization and exclusion decisions are recorded where supported. RTK/PPK and GNSS observations are exposed only when the underlying solver supports them. VN-2000 zone/central meridian, vertical datum and geoid selection require explicit parameters and available transformation resources. No invented elevation or accuracy claim.

### 7.3 Processing workflow

The processing panel presents a dependency-aware workflow with human-readable names and parameter descriptions: inspect images and calibration; align photos (feature detection, matching and camera pose/sparse reconstruction); optimize/georeference; build dense point cloud or supported depth products; generate mesh/textures; classify ground and build DSM/DTM; generate orthomosaic; export deliverables and report. Each operation uses the real provider and exposes only supported options. Users may run one stage or a supported ordered batch, choose input chunk and output path, inspect estimated storage/resource requirements where measurable, select CPU/GPU or quality/resolution when provider support is available, and explicitly start processing.

The job queue shows stage, elapsed time, meaningful real progress when available, worker/device, messages, cancellation and terminal outcome. Indeterminate stages are labeled as such. Failed stages preserve usable previous products, provide actionable errors and can be retried. Pause/resume or recovery is offered only if the provider supports it. Parameter changes identify stale downstream artifacts and do not silently overwrite valid results. Local worker resource use is bounded; memory/disk/VRAM shortage leads to a clear warning or safe failure. Optional distributed processing uses authenticated approved workers and explicit data-transfer scope, not automatic uploads.

### 7.4 Visual reconstruction and quality review

The central area switches between photo viewer, flight/reference map, sparse point cloud, dense cloud, mesh/textured model, orthomosaic and elevation/terrain views when actual artifacts exist. Panels include camera coverage, selected image position, reprojection residuals, point counts, reference errors and processing metadata. Users can inspect cameras and control points, compare products, toggle overlays and use supported clipping, distance/area/volume/profile tools. Quality reports distinguish internal reprojection residuals, GCP fitting residuals and independent checkpoint accuracy, and show missing ground truth or invalid georeferencing explicitly. Units, CRS, vertical datum and resolution are visible. No accuracy guarantee from a successful reconstruction alone.

### 7.5 Product delivery and GIS integration

Expose available exports for GeoTIFF/COG orthomosaics, DSM/DTM, LAS/LAZ/COPC point clouds, supported mesh formats and 3D Tiles, plus processing/quality reports. Only formats implemented by the native provider may be selected. Users choose destination, CRS, extent, resolution and compression where supported, review output size, and explicitly confirm replacement. Published artifacts retain provenance, input references and parameters. Orthomosaics and elevation surfaces may be added directly as GIS layers; point clouds and meshes may open in the 3D workspace without arbitrary format conversion or loss of CRS. Large imagery and point cloud products use existing tiled/streamed readers rather than loading an entire flight into browser memory.

## 8. Processing, plugins and AI

A searchable processing toolbox groups available native spatial algorithms and UAV operations. Parameter forms expose units, source scope, validation and output destination. Background jobs are accessible globally without blocking unrelated document navigation; actions conflicting with active writes remain guarded.

The plugin manager uses the existing marketplace and permission model. Installed modules can contribute commands, tools, panels and workspace presets through the SPEC 075/080 contracts. First-party and third-party modules are clearly distinguished. House numbering and other domain modules integrate as tools rather than hardcoded, permanent shell sections. No arbitrary executable UI or new privileged IPC access.

AI Copilot occupies an optional dock. Local and cloud capabilities are distinguished; unsupported native AI remains unavailable without a fake chat. Cloud handoff describes destination and data scope; local project contents are not uploaded automatically. AI-proposed edits or operations require existing authorization and appropriate human confirmation.

## 9. Design system, localization and product behavior

Reuse SPEC 077 tokens and shared UI primitives for consistent typography, compact spacing, colors, buttons, icons, dialogs, inputs, tables and overlays. Vietnamese is the default UI language with English support; internal technical terminology is confined to contextual details or diagnostics. Light, dark and system themes and density preferences persist locally. Icon-only controls include accessible names and tooltips. Avoid oversized cards, decorative gradients, arbitrary nested borders, excessive whitespace and repeated toolbars. Native menu items, shortcuts and dialogs work on each supported OS.

Show useful empty, loading, offline, read-only, error and permission states. A disabled command has a visible explanation where appropriate. Errors translate engine codes into localized actionable messages; technical details can be expanded/copied. Job logs and provider diagnostics belong in the processing/log panel or Help > Diagnostics rather than the home screen. Destructive operations require clear scope and appropriate confirmation. Project-specific layout preferences and local data remain isolated from other accounts/projects.

## 10. Product behavior and compatibility

All visible actions must be connected to the existing real native or shared engine contracts, or visibly marked unavailable with the specific missing capability. The redesigned shell preserves existing local create/open/close, backup/restore, map editing, job cancellation, export, storage selection and any enabled connected workflows. No regression in offline startup, file ownership, native permissions, undo/redo, unsaved edits or data integrity is acceptable. Shell changes never modify data solely by changing layout.

The frontend uses bounded thumbnail caches, lazy loading of expensive renderers, virtualized collections and scheduled viewport resizing. Dock changes must not restart an active reconstruction or destroy editing sessions. Long CPU/GPU tasks remain outside the UI thread; controls remain responsive and cancellation is accessible. Layout and project state recover safely after abnormal shutdown according to underlying persistence support.

The default Desktop experience exposes the professional shell on all supported desktop builds rather than requiring a developer flag. Existing classic recovery remains reachable until functional parity is established; legacy presentation is retired after its workflows are preserved. Distribution must not advertise unsupported processing modes, native authentication or survey-grade accuracy. The SPEC defines desired behavior, not claims that SPEC 074/076/080 already implement every capability.

## 11. Scope exclusions

This specification does not replace the existing native engine, photogrammetry algorithms, provider licensing/security boundaries, SDK, plugin architecture, or SPEC 080 docking implementation. Missing engine capabilities are addressed through their owning contracts and surfaced honestly in the UI. No new CI, implementation plan, task list or acceptance matrix is part of this specification.
