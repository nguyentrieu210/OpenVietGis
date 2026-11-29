# SPEC 078 — Product Website, Download Center & Developer Documentation

**Status:** Proposed (specification only; implementation and qualification pending).
**Parent:** R015 — Production & Commercial Readiness, public product communication slice R015-WEB.
**Baseline:** main fe25e00c700f724009dfb71592a31da353436ab8, 29/11/2026.
**Dependencies:** SPEC 072/077 design system; 064 Rust platform; 073 Mobile; 074 Desktop; 075 Plugins; 076 Photogrammetry; existing release policy, public demo and identity routes. ADR-003, ADR-012, ADR-015. No change to R001–R015 semantics.

## 1. Purpose

Redesign the public website and repository entry point as a coherent international open-source geospatial platform. Visitors must understand the product, see genuine software, choose a platform, install an available version or start the web app, and find developer documentation without navigating internal CI/spec terminology.

Positioning (VI): **Nền tảng GIS mã nguồn mở đa nền tảng.**
Positioning (EN): **Open-source geospatial platform.**
Supporting line: One core. Multiple platforms. Open ecosystem.
Keep OpenVietGIS identity, existing logo and Vietnam-first origin; never imply certified parity with other products, universal CRS accuracy, or official government status.

## 2. Reference — Godot Engine

Single reference project chosen for cross-platform open-source engine, extensibility and community.
- https://godotengine.org/ — concise product-first hero, download CTA, capability overview, releases and contribution.
- https://godotengine.org/features/ — capability taxonomy with explanatory content.
- https://godotengine.org/download/archive/ — separate stable, preview and previous versions.
- https://github.com/godotengine/godot — focused README, binary/source entry paths, docs and community.
- https://docs.godotengine.org/en/stable/ and https://docs.godotengine.org/en/latest/ — versioned documentation with explicit release boundaries.
Adopt information architecture and product communication principles, NOT Godot logos, copy, visual assets, CSS, license or claims.

## 3. Baseline findings

Live review: 1440px and 390px, no JS errors or horizontal overflow. Hero allocates prominent space to founder portrait and donate QR rather than software. Mobile main navigation hidden. Downloads begin around y=2139 desktop / 2659 mobile. Existing platform cards have hardcoded CI links and Windows/Linux candidate SHA a52ff34c, no official GitHub Release. Android retry failed, macOS/iOS cancelled at review. README repeats warnings and PR history; dev:api runs legacy FastAPI despite Rust live.
Do not promote the current candidate installers as stable.

## 4. Personas and user journeys

P1 GIS operator: homepage -> real UI screenshot -> open web app -> existing sign-in/workspace.
P2 desktop/field user: homepage -> Download -> choose OS/architecture/channel -> actual available artifact -> install guide/checksum.
P3 integrator: Features -> API/SDK/plugin docs -> minimal documented example -> repository.
P4 contributor: GitHub README -> build instructions -> contribution/security guidance.
P5 administrator: Docs -> self-host configuration -> release and backup/upgrade requirements.

## 5. Information architecture and visual brief

Routes (preserve old public anchors and all existing login, callback, marketplace, deep links):
- /: product landing, direct Open Web App, Downloads, Docs, Source.
- /features: grouped capabilities with real visuals and support status.
- /download: OS, CPU, channel, version, release date, architecture, size, SHA-256, installation and release notes.
- /download/archive: previous releases; keep unavailable versions clearly marked.
- /docs: user, administrator, developer paths; links to actual versioned documentation.
- /community: contributors, support, donate, issues, license. Reuse existing approved team and donate content, never invent endorsements.
- /changelog: versioned release notes or verified links to existing release entries.

Landing hierarchy:
1. Header: Logo, Features, Download, Docs, Plugins, Community, EN/VI, Open Web App.
2. Hero: one clear headline, two-line description, primary Open Web App and secondary Download; genuine GIS workspace screenshot showing map, layer tree and properties. Source link and truthful release/channel indicator.
3. Platform strip: Web, Desktop, Mobile; distinguish verified availability from planned support.
4. Feature narrative: GIS Core; CAD/precision; 3D/terrain/point cloud; UAV photogrammetry; AI/MCP; field/offline; plugins/SDK. Each section explains a user outcome, includes real imagery when available and links to support matrix.
5. Download summary and release notes; direct navigation to Download Center.
6. Developer ecosystem and community contributions; founder and donate below the product content, not hero.
7. Footer: docs, licenses, security, privacy, roadmap, source, community.

Art direction: technical editorial, white/light neutral canvas with dark teal/navy and controlled brand-green accents; restrained map/grid motifs; genuine map images over decorative illustrations; clear typography, 12-column desktop grid, compact responsive hierarchy. Use existing SPEC077 tokens/components; avoid new competing CSS framework, excessive card nesting, gratuitous motion, fake badges and excessive gradients. Public site can have comfortable density independently of GIS workbench. Dark mode may reuse existing tokens if supported; do not expand scope into a new theme framework.

## 6. Functional requirements

FR01 Product-first hero and navigation with an accessible mobile menu; all core CTAs accessible without deep scrolling.
FR02 Real screenshots from current verified build using synthetic or authorized public datasets with attribution. Each asset records build SHA, feature, dataset/license and alternative text. No simulated feature screenshots presented as real; no sensitive project data.
FR03 Capability registry, shared between landing and docs: id, VI/EN title and summary, platform support, maturity, evidence reference and limitations. States: planned, implemented, preview, verified, stable. Stable requires applicable release acceptance. Backend permission controls unchanged.
FR04 Dedicated Download Center, with manual OS/architecture selection even if browser suggests OS. No assumptions based on user-agent alone. Support Windows x64/ARM64, Linux x64/ARM64, macOS Intel/Apple Silicon, Android and iOS only when matching artifacts exist.
FR05 Versioned release manifest as single source for website and docs. Fields: schema_version, release_version, source_sha, channel, published_at, release_notes_url, platform, arch, format, size_bytes, sha256, signature_status, verification_status, download_url, expires_at (for temporary artifact), requirements_url. Use GitHub Releases verified metadata or maintainer-reviewed manifest; no secrets or runtime write privileges. Reject invalid/missing metadata, expired or unavailable links. Distinguish artifact archive digest from installer digest; do not substitute one for the other.
FR06 Stable channel only for accepted, distributable packages. Preview is explicit opt-in, unsigned notices and source SHA visible. GitHub Actions candidate ZIPs are labeled as requiring GitHub login and not official installers. No CTA to empty Releases masquerading as download. iOS use real authorized distribution path only; simulator builds must not be marketed as installable mobile apps.
FR07 Archive and release notes link the exact release, supported OS, known limitations, upgrade and rollback docs. No invented benchmarks, dates, star counts or availability. On unavailable manifest show a clear fallback and last verified status; never silently switch to older unsafe binaries.
FR08 README.md concise bilingual entry point (English-first with Vietnamese README link); logo, product summary, screenshots, features, Download, Quick Start, Docs, SDK, contribution and AGPL license. Move long legal, QA, governance and operational content to linked existing docs or dedicated files; preserve original obligations. No list of internal PRs in the introduction. README and About description use same positioning.
FR09 Docs structure: Getting Started, User Guide, Installation, Supported Formats & CRS, Desktop, Mobile, Plugins/SDK, API/MCP, Self-host, Architecture, Contributing, Security, Release Policy. Link only to existing/implemented documentation; clearly mark missing material. Stable docs tied to accepted release; latest docs explicitly development. Rust-native quickstart must match actual manifests and commands, include DB migration, Keycloak and environment setup; retain FastAPI as migration/parity reference, not default live backend.
FR10 VI/EN localization via one content registry with language persistence, appropriate lang attribute, canonical and hreflang only for actual routes; no broken deep links.
FR11 SEO and sharing: real unique title/description, OG image, robots and sitemap for public routes only. No indexing private workspaces or exposing tokens. SoftwareApplication structured metadata only when true; do not fabricate reviews or ratings.
FR12 Accessibility: semantic landmarks, headings, visible focus, keyboard menu and escape behavior, labels, alt text, WCAG 2.2 AA target, 44px primary mobile targets, reduced motion. Contrast and keyboard tested; no compliance claim without audit.
FR13 Performance: do not load workbench/MapLibre/3D runtime to render marketing hero; optimized responsive AVIF/WebP images, explicit dimensions, lazy below fold, no autoplay heavy videos. Proposed budget: initial compressed JS <=250 KiB excluding deferred modules; hero image <=250 KiB on mobile; LCP <=2.5s, CLS <=0.1, INP <=200ms in documented mobile profile, field metrics only if collected; otherwise report lab results and limits.
FR14 Preserve authentication flow, API URL, guest permissions, tenant isolation, offline/service-worker cache invalidation, existing route semantics and rollback. No new backend, database migration or replacement application frontend for this scope. Public content must not query private resources.
FR15 Source of truth: maintain capability and release metadata in reviewed repo files with deterministic derived output; no duplicate hardcoded version lists across landing, download and README. Validate external links and internal docs. A feature status change requires evidence; a web deployment does not certify native builds.

## 7. Delivery sequence

A — Consolidate brand copy, VI/EN content, capability registry and release manifest; preserve existing legal and safety text in docs.
B — Implement product-first landing and mobile navigation using shared UI; capture real assets; verify public routes.
C — Implement Download Center and archive with empty/preview/stable states; consume verified release entries, do not produce fake binaries.
D — Rewrite README and docs navigation; correct Rust-native startup; add versioned guides and architecture overview.
E — Integrated review, focused accessibility/route/performance checks and repository-required release qualification; release web separately from native packages where necessary.

Implement the full agreed redesign scope before integrated CI; use existing workflows, no new CI framework, no redundant per-task full runs. Do not mark release verified or deploy unqualified changes. Native build fixes, signing, store approvals and complete engine qualification are separate dependencies, not hidden work or automatically resolved by this spec.

## 8. Acceptance outcomes (single compact matrix)

- A1: In five seconds a visitor can identify product category and primary actions; on 390px, Open Web App and Download accessible above fold or through visible menu. 320/390/768/1440/1920px no horizontal overflow.
- A2: Each public section maps to true capability and evidence, screenshot provenance complete; no false claims or private data.
- A3: Download selections for all OS/arch/channel combinations resolve to correct verified artifact or explicit unavailable state; checksum, signature and version accurate; expired candidate links disabled.
- A4: README and website use same positioning and release truth; internal docs links resolve; a clean environment follows documented Rust quickstart; legacy instructions labeled.
- A5: VI/EN routes, keyboard, focus, contrast, reduced motion, screen-reader semantics and mobile target sizes tested; real browser results recorded.
- A6: Public performance budgets measured, API/auth/workspace/marketplace/callback and cache invalidation regressions checked; no new data exposure.
- A7: Existing release/rollback requirements honored, reviewed diff and exact-SHA evidence; landing and README published together, independent native package status preserved.

## 9. Out of scope

Rewriting GIS/CAD/3D/AI engines, replacing app workspace, implementing missing native features, changing authentication, licensing terms, database schema or commercial terms; building unrelated marketing CMS; promising production readiness or native installers where no qualified release exists.

## 10. Constitution alignment

Public communication must reflect actual capability contracts (VI), interoperability and user data ownership (II), tenant isolation (III), explicit CRS (IV), traceable evidence (V), and workflow value (VIII). This spec changes presentation/distribution metadata, not engine behavior or release policy. Any new operational decision follows relevant ADR and owner approval.
