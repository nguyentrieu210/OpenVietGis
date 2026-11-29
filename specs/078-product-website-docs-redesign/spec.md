# SPEC 078 Revision 3 — Actual Product Photography

**Scope:** public website, product communication, developer entry points and README. Supersedes the visual direction of Revision 1; retains its release truth, routing, accessibility, security and documentation contracts.
**Parent:** R015-WEB. **Baseline:** main 3dbbc1cbdfa9bc89ef7c02e0028656723859af9a.
**Reference:** https://www.mapbox.com/ and https://www.mapbox.com/maps. Adopt map-led storytelling, product grouping, use-case demonstrations and developer navigation. Use original OpenVietGIS branding and independently authored assets; no copied Mapbox code, artwork, logos, services or unsupported comparisons.

## Product identity

OpenVietGIS — an open-source geospatial platform. Vietnamese-first, globally approachable.
Hero: “Một nền tảng. Mọi chiều không gian.” / “One platform. Every spatial dimension.”
Primary action: Open WebGIS. Secondary: Download. Source, preview status and documentation remain visible without clutter.

## Visual language

Deep ink/navy hero, high-contrast cyan/teal accent, generous but purposeful spacing, strong responsive typography using the existing design system, actual product screenshots, neutral editorial sections and selected dark technical sections. Actual product captures dominate the first viewport. No stock city photography, fake client logos, invented usage counts, unnecessary gradients or decorative animation. Header, footer, buttons, spacing and text hierarchy must be coherent on all public pages.

## Product showcase

The public site uses only real software captures of authorized public geographic data or explicitly approved projects. No synthetic cartographic illustration, simulated software, or interactive synthetic city showcase. The gallery retains the workflow anchor and offers full-size screenshots, source attribution and truthful environment labels. Where verified public screenshots are unavailable, omit images and retain accurate capability text. Do not imply screenshots certify backend or native release acceptance. Retain the official module and release registries, including house numbering. Conceptual architecture diagrams may remain clearly labeled.

## Donations

Keep a compact Donate action in the single-row desktop header and display the existing owner-approved VietQR in a small hero support card. No separate full-width donation banner. The Donate action opens the existing full-size donation modal, with voluntary support messaging and existing recipient details unchanged. Do not generate or replace the payment code or account details. The header action and hero card remain usable at mobile widths.

## Navigation and interaction

Preserve the shared SPA shell across /, /features, /download, /download/archive, /docs, /plugins, /community and /changelog. Product navigation groups capabilities; developer navigation links existing documentation and SDK. Mobile menu works by keyboard and touch. Browser Back/Forward, legacy marketplace URL and deep links remain functional. All normal login and registration CTAs open the existing embedded same-origin Keycloak modal; external identity providers retain their required top-level consent behavior. Entering the workspace still requires the current session and existing permissions.

## Platforms, downloads and developer experience

Present Web, Desktop and Mobile together with their actual availability. The existing release manifest is the only source of downloadable packages; do not promote unsigned candidates to stable or invent OS builds. Keep platform, CPU, channel, digest, signature and expiry information. Developers get clear entry points for Rust-native quickstart, API/MCP, SDK, architecture and contribution. README English and Vietnamese use the same positioning, capability data and visual assets; preserve actual screenshots and legal links.

## Performance, accessibility and boundaries

Initial public hero must not load the spatial workbench, MapLibre or 3D runtime until explicitly requested. Target compressed initial JS ≤250 KiB, mobile hero asset ≤250 KiB, LCP ≤2.5s, CLS ≤0.1 and INP ≤200ms under documented conditions. Provide meaningful text alternatives, semantic structure, visible focus, reduced motion, touch-friendly controls and WCAG 2.2 AA target. Avoid horizontal scrolling at 320–1920px. Report measurement limits honestly. No backend, database, auth protocol, plugin permissions, licensing or native release changes. No second frontend.
