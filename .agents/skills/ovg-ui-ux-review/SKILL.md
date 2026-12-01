---
name: ovg-ui-ux-review
description: "Review and improve shared OpenVietGIS React Web/Desktop UI and Flutter usability using selected UI UX Pro Max reference data."
---

# OpenVietGIS UI/UX review

Read AGENTS.md and SPEC 084. Canonical component, token, style, command and workbench owners must be reused. Never introduce a second UI or competing design system.

Use the checked-in curated UI UX Pro Max data only as guidance; these are static reference datasets, not a complete plugin runtime:
- references/quick-reference.md and references/pro-rules.md for principles and interactions.
- data/ux-guidelines.csv for usability risks; data/stacks/react.csv for React; data/stacks/flutter.csv for Flutter; data/stacks/threejs.csv when relevant to 3D viewers.

Audit a real screen/interaction, not screenshots alone: resizing, dragging, keyboard/focus, pointer capture, panel state, GIS map camera/selection, responsive width, screen reader labels, colors/contrast, loading/error/offline flows and internationalization.
Produce precise affected component paths, expected behavior and host parity risks. Use codebase-design to prefer deep modules. Run focused browser/manual checks where possible. Never claim design parity without real Web/Desktop/Mobile evidence.

Do not execute remote installation scripts. Design changes are not authority to alter identity or backend contracts.
