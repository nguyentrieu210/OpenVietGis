# SPEC 092 — Data rules and editing power for land, cadastre and planning

**Status:** Server side integrated on `main` (migration 0074, `.github/workflows/spec092-data-rules.yml`). Since PR #248 the client is OpenViet-Framework `packages/workbench/src/gis`: field calculation and the topology error list are there; the rules editor, violation list, domain-aware forms and trace digitizing are not. Open work: [tasks.md](tasks.md).
**Parent roadmap:** R006 editing (data quality). Closes gaps versus ArcGIS (domains, subtypes, attribute rules, topology rules) and QGIS (field calculator, trace).

## Goal
A project manager defines what valid data looks like once, on the server. Every edit from Web, Desktop, Mobile, branches and reverts passes the same check at commit, so a land-use code such as `ONT`, `ODT`, `LUC`, `CLN` or `RSX` cannot be mistyped and computed fields such as `dien_tich` stay correct.

## Workflows
1. Manager opens Layer → Data rules, creates a coded-value domain "Loại đất" (ONT, ODT, LUC, CLN, RSX…) and a range domain, assigns them to fields, saves.
2. Editor creates a parcel: the form shows a dropdown for coded fields and min/max for range fields; picking a subtype fills its default values.
3. Editor saves a value outside the domain through any client: the server rejects the whole changeset with the field, feature and rule; the draft is kept.
4. Manager adds `dien_tich = round($area, 2)` as a calculation rule: every create/update stores the computed value.
5. Manager lists existing violations of a layer before tightening rules.
6. Editor runs the field calculator with geometry, date, string and conditional functions; large layers run on the server.
7. Manager saves topology rules per layer, validates on demand and optionally at commit, and fixes listed errors.

## Requirements
- **FR-001** Domains are stored per project: `coded` (code + label, typed like the field) or `range` (min/max for integer, decimal, timestamp). Codes are unique, at most 500 per domain, 200 domains per project.
- **FR-002** A domain is assigned to a field of a source only when the types match. Saving rules validates fields, types, domain references and expressions; invalid definitions are refused (422) and nothing is stored. Sections of deleted (retired) sources are dropped on save so the document stays editable; unknown sources are refused.
- **FR-003** Rules are one versioned document per project (`editing.project_rules`, migration 0074) with optimistic revision; only `project.manage` may change it, with CSRF, audit event and tenant/project RLS.
- **FR-004** Commit (`commit_inner`, every entry point) enforces, in order: subtype defaults on create for absent or null fields, schema typing, calculation rules, domain and subtype membership, constraint rules. Any violation rejects the whole changeset with 422 `DATA_RULE_VIOLATION`, listing at most 50 violations, `draft_preserved: true`.
- **FR-005** Rules that refer to a field no longer in the source schema, or a topology rule whose reference layer was deleted, fail closed (409 `DATA_RULES_STALE`) until a manager updates them.
- **FR-006** Subtypes: one text or integer field selects a subtype; each subtype has a label, default values and per-field domain overrides. A value that is not a subtype code is a violation.
- **FR-007** Attribute rules: `constraint` (expression must evaluate to true; NULL or false is a violation) and `calculation` (expression result is converted to the target field type and stored). At most 50 rules per source; evaluation order is the saved order.
- **FR-008** One expression language, implemented in TypeScript (browser) and Rust (server), checked by shared test vectors in `contracts/expressions/cases.json`. It adds `$area $length $perimeter $x $y $centroid_x $centroid_y` (layer CRS; ellipsoidal for EPSG:4326) and `$area_ellipsoid $length_ellipsoid $perimeter_ellipsoid`; date/time `now year month day hour minute second format_date add_days days_between`; string `substr left right replace strpos format`; math `floor ceil sqrt power min max`; conditionals `CASE WHEN … THEN … ELSE … END`, `IN (…)`, `nullif`. Existing functions and limits are unchanged.
- **FR-009** Rules use decimal fields as numbers; geometry metrics are computed by PostGIS on the stored geometry in one batch per commit.
- **FR-010** Violation listing: a read endpoint evaluates domains, subtypes and constraint rules on existing features of a source (up to 50 000 scanned, 500 listed) without changing data.
- **FR-011** The attribute form renders coded domains as a select (out-of-domain current values stay visible and flagged), range domains with min/max hints and client-side errors, and applies subtype defaults when the subtype changes. The server remains the authority.
- **FR-012** Server field calculation: a project editor calculates one field from an expression over all features of a source (or those matching a filter expression) on the server, with a dry run preview, up to 20 000 features, committed as changesets of at most 2000 operations in one transaction. A field stored by a calculation rule is refused (422 `FIELD_CALCULATED_BY_RULE`), since the rule would overwrite the result.
- **FR-013** Saved topology rules per source: `must_not_overlap`, `must_not_have_gaps` (against a reference polygon source), `must_be_covered_by` (reference source), `endpoints_must_be_snapped`; each validates on demand and optionally at commit; errors are listed with geometry.
- **FR-014** Trace digitizing follows edges of existing features between two picked vertices while drawing.

## Success criteria
- **SC-001** A PostGIS integration test commits a valid parcel, then shows that an out-of-domain code, an out-of-range value, a wrong subtype and a false constraint are each rejected with `DATA_RULE_VIOLATION`, and that a calculation rule stores the PostGIS area.
- **SC-002** The same `cases.json` vectors pass in Rust and TypeScript unit tests.
- **SC-003** A rules document with an unknown field, a type mismatch, a duplicate code or an unparsable expression is refused.
- **SC-004** Focused CI (`targeted-development.yml`) is green and the new PostGIS suite runs in CI.

## Out of scope
Domain split/merge policies, attribute rules that read other layers, rule triggers per field, contingent values, batch-calculation rules, automatic schema migration of rules, offline rule evaluation on Mobile before sync (the server still enforces at sync).
