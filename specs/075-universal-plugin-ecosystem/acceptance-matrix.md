# Acceptance matrix
Status: Wave 1 component checks PARTIAL; remaining release gates NOT RUN. See wave1-consolidated-acceptance.md. Record commit SHA, runner, fixture checksum, expected/actual, tolerance, profile, output/log artifact and reviewer. Unsupported profiles cannot be marked passed. Each plugin must additionally pass authorized/denied invocation, upgrade/disable/export, malformed input, cancellation where applicable, tenant isolation, accessibility and regressions.
| ID | Domain oracle | Proposed profile | Evidence |
|---|---|---|---|
| PLG-001 | compare polygon overlay area and attributes with independent fixtures | W/D; M field subset | PARTIAL — consolidated review |
| PLG-002 | find seeded overlap/gap and repair only approved features | W/D; M field subset | PARTIAL — consolidated review |
| PLG-003 | bow-tie fixture repaired with audit and original retained | W/D; M field subset | PARTIAL — consolidated review |
| PLG-004 | known graph shortest path and unreachable node | W/D; M field subset | PARTIAL — consolidated review |
| PLG-005 | reference statistic and reproducible seed | W/D; M field subset | PARTIAL — consolidated review |
| PLG-006 | holdout error and variogram parameters recorded | W/D; M field subset | PARTIAL — consolidated review |
| PLG-007 | independent control points and reject missing CRS | W/D; M field subset | PARTIAL — consolidated review |
| PLG-008 | known affine control points and residual report | W/D; M field subset | PARTIAL — consolidated review |
| PLG-009 | known geometry tolerance and undo/redo | W/D; M field subset | PARTIAL — consolidated review |
| PLG-010 | round-trip schema, restart and idempotent rerun | W/D; M field subset | PARTIAL — consolidated review |
| PLG-011 | propose then confirm a mutation; deny cross-project tool | W/D; M capability-gated | NOT RUN |
| PLG-012 | publish bounded agent and replay logged tool trace | W/D; M capability-gated | NOT RUN |
| PLG-013 | parallel tasks converge and cancel without orphan jobs | W/D; M capability-gated | NOT RUN |
| PLG-014 | labeled fixture precision/recall and review before commit | W/D; M capability-gated | NOT RUN |
| PLG-015 | holdout precision/recall and pixel-to-world control | W/D; M capability-gated | NOT RUN |
| PLG-016 | confusion matrix and reproducible model version | W/D; M capability-gated | NOT RUN |
| PLG-017 | known changed/unchanged regions with uncertainty | W/D; M capability-gated | NOT RUN |
| PLG-018 | seeded anomalous rows and false-positive report | W/D; M capability-gated | NOT RUN |
| PLG-019 | spatial holdout baseline and no leakage | W/D; M capability-gated | NOT RUN |
| PLG-020 | every numerical assertion traces to reproducible query | W/D; M capability-gated | NOT RUN |
| PLG-021 | submit valid form and reject invalid server-side | W/D; M field subset | NOT RUN |
| PLG-022 | cross-filter consistent aggregates and permissions | W/D; M field subset | NOT RUN |
| PLG-023 | execute buffer-to-overlay graph with saved outputs | W/D; M field subset | NOT RUN |
| PLG-024 | duplicate event yields one business effect | W/D; M field subset | NOT RUN |
| PLG-025 | publish and open a scoped application on supported hosts | W/D; M field subset | NOT RUN |
| PLG-026 | render paginated PDF with correct totals and scale | W/D; M field subset | NOT RUN |
| PLG-027 | same input yields same decisions and audit | W/D; M field subset | NOT RUN |
| PLG-028 | reject self-approval and stale transitions | W/D; M field subset | NOT RUN |
| PLG-029 | map sandbox payload, handle rate limit and retries | W/D; M field subset | NOT RUN |
| PLG-030 | build, sign, install generated sample | W/D; M field subset | NOT RUN |
| PLG-031 | known STAC fixture, attribution and cloud filter | W/D; M capability-gated | NOT RUN |
| PLG-032 | known scene metadata and georegistration | W/D; M capability-gated | NOT RUN |
| PLG-033 | pixel reference formulas with nodata and denominator guards | W/D; M capability-gated | NOT RUN |
| PLG-034 | reference raster values and masks | W/D; M capability-gated | NOT RUN |
| PLG-035 | labeled reference area totals and class mapping | W/D; M capability-gated | NOT RUN |
| PLG-036 | known seasonal series and missing-date handling | W/D; M capability-gated | NOT RUN |
| PLG-037 | pixel oracle and explicit resampling | W/D; M capability-gated | NOT RUN |
| PLG-038 | reference calibration and units with QA masks | W/D; M capability-gated | NOT RUN |
| PLG-039 | reference calibrated raster and provenance | W/D; M capability-gated | NOT RUN |
| PLG-040 | known spectral library and similarity reference | W/D; M capability-gated | NOT RUN |
| PLG-041 | round-trip handles, layers, units and supported entities | W/D; M capability-gated | NOT RUN |
| PLG-042 | known IFC object GUID and coordinates | W/D; M capability-gated | NOT RUN |
| PLG-043 | known transform control and ID mapping | W/D; M capability-gated | NOT RUN |
| PLG-044 | reference geometry and dimensional checks | W/D; M capability-gated | NOT RUN |
| PLG-045 | known chainage and curves | W/D; M capability-gated | NOT RUN |
| PLG-046 | known pipe connectivity and hydraulic reference case | W/D; M capability-gated | NOT RUN |
| PLG-047 | analytic surface elevation and station oracle | W/D; M capability-gated | NOT RUN |
| PLG-048 | analytic prism volume with units | W/D; M capability-gated | NOT RUN |
| PLG-049 | known bill of quantities reconciles to source | W/D; M capability-gated | NOT RUN |
| PLG-050 | approved revision diff and rollback history | W/D; M capability-gated | NOT RUN |
| PLG-051 | known event updates correct asset with stale-state warning | W/D; M capability-gated | NOT RUN |
| PLG-052 | bounded LOD memory and known distance | W/D; M capability-gated | NOT RUN |
| PLG-053 | labeled holdout metrics and class export | W/D; M capability-gated | NOT RUN |
| PLG-054 | control-point error and licensed output | W/D; M capability-gated | NOT RUN |
| PLG-055 | known GCP residual and reconstruction coverage | W/D; M capability-gated | NOT RUN |
| PLG-056 | known heights and coordinates across LOD | W/D; M capability-gated | NOT RUN |
| PLG-057 | analytic DEM reference values | W/D; M capability-gated | NOT RUN |
| PLG-058 | known obstruction and curvature assumptions | W/D; M capability-gated | NOT RUN |
| PLG-059 | reference time/location and unit benchmark | W/D; M capability-gated | NOT RUN |
| PLG-060 | known crossing, depth and clearance test | W/D; M capability-gated | NOT RUN |
| PLG-061 | farm season rollup reconciles to field records | W/D; M field subset | NOT RUN |
| PLG-062 | known stand counts and replacement history | W/D; M field subset | NOT RUN |
| PLG-063 | time series linked to correct lot and season | W/D; M field subset | NOT RUN |
| PLG-064 | seeded outbreak map and role-restricted updates | W/D; M field subset | NOT RUN |
| PLG-065 | water allocation and schedule conflict validation | W/D; M field subset | NOT RUN |
| PLG-066 | unit-balanced nutrient plan and approval | W/D; M field subset | NOT RUN |
| PLG-067 | forecast reconciles to cohorts and actuals | W/D; M field subset | NOT RUN |
| PLG-068 | sample units and interpolation provenance | W/D; M field subset | NOT RUN |
| PLG-069 | track-to-lot overlap and maintenance record | W/D; M field subset | NOT RUN |
| PLG-070 | trace synthetic carton back to harvest lot | W/D; M field subset | NOT RUN |
| PLG-071 | known connected network and isolated segment | W/D; M field subset | NOT RUN |
| PLG-072 | known feeder connectivity, no live switching | W/D; M field subset | NOT RUN |
| PLG-073 | trace known fiber path and spare capacity | W/D; M field subset | NOT RUN |
| PLG-074 | known flow connectivity and outlet | W/D; M field subset | NOT RUN |
| PLG-075 | known segment trace; no live control | W/D; M field subset | NOT RUN |
| PLG-076 | fixture inventory and fault work order | W/D; M field subset | NOT RUN |
| PLG-077 | asset history and authorized transfer | W/D; M field subset | NOT RUN |
| PLG-078 | complete job and preserve maintenance audit | W/D; M field subset | NOT RUN |
| PLG-079 | duplicate/out-of-order telemetry and stale indicator | W/D; M field subset | NOT RUN |
| PLG-080 | simulator alarms and zero write commands | W/D; M field subset | NOT RUN |
| PLG-081 | parcel query/export with PII role enforcement | W/D; M field subset | NOT RUN |
| PLG-082 | reference parcel topology, scale and legend | W/D; M field subset | NOT RUN |
| PLG-083 | area conservation within tolerance and revision audit | W/D; M field subset | NOT RUN |
| PLG-084 | restricted document access and approved record history | W/D; M field subset | NOT RUN |
| PLG-085 | known parcel-zone overlay and effective dates | W/D; M field subset | NOT RUN |
| PLG-086 | reproducible calculation and uncertainty disclosure | W/D; M field subset | NOT RUN |
| PLG-087 | affected area reconciliation and restricted records | W/D; M field subset | NOT RUN |
| PLG-088 | known class totals reconcile to area | W/D; M field subset | NOT RUN |
| PLG-089 | known changed parcel and date provenance | W/D; M field subset | NOT RUN |
| PLG-090 | versioned rule fixture and nonbinding result | W/D; M field subset | NOT RUN |
| PLG-091 | existing approved reference workflow without duplicate IDs | W/D; M field subset | NOT RUN |
| PLG-092 | deduplicate known addresses and enforce publication scope | W/D; M field subset | NOT RUN |
| PLG-093 | historical boundary fixture and valid parent relationships | W/D; M field subset | NOT RUN |
| PLG-094 | small-cell suppression and totals reconciliation | W/D; M field subset | NOT RUN |
| PLG-095 | known indicator totals with timestamps | W/D; M field subset | NOT RUN |
| PLG-096 | inventory reconciliation and access controls | W/D; M field subset | NOT RUN |
| PLG-097 | submit synthetic issue and track redacted status | W/D; M field subset | NOT RUN |
| PLG-098 | known service catchment and routing assumptions | W/D; M field subset | NOT RUN |
| PLG-099 | known height envelope and georeferencing | W/D; M field subset | NOT RUN |
| PLG-100 | known service route and missed stop report | W/D; M field subset | NOT RUN |
| PLG-101 | known forest area and change reconciliation | W/D; M capability-gated | NOT RUN |
| PLG-102 | reference arithmetic and uncertainty range | W/D; M capability-gated | NOT RUN |
| PLG-103 | sensitive coordinates hidden by role | W/D; M capability-gated | NOT RUN |
| PLG-104 | known units, timestamps and missing data | W/D; M capability-gated | NOT RUN |
| PLG-105 | reference units and threshold configuration | W/D; M capability-gated | NOT RUN |
| PLG-106 | independent benchmark extent/depth and model limits | W/D; M capability-gated | NOT RUN |
| PLG-107 | holdout benchmark and non-deterministic risk disclaimer | W/D; M capability-gated | NOT RUN |
| PLG-108 | historical fixture and freshness/provenance | W/D; M capability-gated | NOT RUN |
| PLG-109 | known boundary overlap and area calculation | W/D; M capability-gated | NOT RUN |
| PLG-110 | documented scenario, period and uncertainty | W/D; M capability-gated | NOT RUN |
| PLG-111 | synthetic shipment status and scoped map | W/D; M field subset | NOT RUN |
| PLG-112 | out-of-order GPS and retention enforcement | W/D; M field subset | NOT RUN |
| PLG-113 | known feasible benchmark and objective value | W/D; M field subset | NOT RUN |
| PLG-114 | known temporal aggregates and units | W/D; M field subset | NOT RUN |
| PLG-115 | GTFS fixture valid trips and stop sequence | W/D; M field subset | NOT RUN |
| PLG-116 | synthetic delivery completion and access rules | W/D; M field subset | NOT RUN |
| PLG-117 | known catchment and transparent weights | W/D; M field subset | NOT RUN |
| PLG-118 | filter/compare with source dates and private fields | W/D; M field subset | NOT RUN |
| PLG-119 | reproducible aggregates with privacy threshold | W/D; M field subset | NOT RUN |
| PLG-120 | known route and licensed POI attribution | W/D; M field subset | NOT RUN |
| PLG-121 | offline capture, sync and conflict resolution | M; W/D management | NOT RUN |
| PLG-122 | real device fix metadata and independent control points | M; W/D management | NOT RUN |
| PLG-123 | airplane-mode edit and replay without duplicate | M; W/D management | NOT RUN |
| PLG-124 | task state and permission across devices | M; W/D management | NOT RUN |
| PLG-125 | duplicate/unknown QR handling and no token disclosure | M; W/D management | NOT RUN |
| PLG-126 | capture and sync with configurable metadata stripping | M; W/D management | NOT RUN |
| PLG-127 | signed-off inspection history and export | M; W/D management | NOT RUN |
| PLG-128 | stop/revoke collection and retention verified | M; W/D management | NOT RUN |
| PLG-129 | valid submission and conflict replay after restart | M; W/D management | NOT RUN |
| PLG-130 | real device calibration, uncertainty and fallback | M; W/D management | NOT RUN |
| PLG-131 | revision conflict and round-trip geometry | W/D; M capability-gated | NOT RUN |
| PLG-132 | supported fixture import and explicit capability | W/D; M capability-gated | NOT RUN |
| PLG-133 | schema/CRS/geometry round-trip for supported subset | W/D; M capability-gated | NOT RUN |
| PLG-134 | DXF entity mapping and loss report | W/D; M capability-gated | NOT RUN |
| PLG-135 | sandbox idempotent sync and scoped credentials | W/D; M capability-gated | NOT RUN |
| PLG-136 | deny arbitrary SQL and cross-tenant reads | W/D; M capability-gated | NOT RUN |
| PLG-137 | scoped signed URLs and expiry test | W/D; M capability-gated | NOT RUN |
| PLG-138 | protocol fixture and authorization enforcement | W/D; M capability-gated | NOT RUN |
| PLG-139 | duplicate/out-of-order and backpressure | W/D; M capability-gated | NOT RUN |
| PLG-140 | license grant, provenance and download permission | W/D; M capability-gated | NOT RUN |
| PLG-141 | independent control points per enabled region | W/D; M field subset | NOT RUN |
| PLG-142 | invoke existing commands without duplicate algorithms | W/D; M field subset | NOT RUN |
| PLG-143 | known scale, legend, font and export | W/D; M field subset | NOT RUN |
| PLG-144 | required fields, review and PII policy | W/D; M field subset | NOT RUN |
| PLG-145 | effective-date overlay and source provenance | W/D; M field subset | NOT RUN |
| PLG-146 | labeled historic/current address fixture | W/D; M field subset | NOT RUN |
| PLG-147 | known split/merge fixture with historical query | W/D; M field subset | NOT RUN |
| PLG-148 | control-point report and interoperable output | W/D; M field subset | NOT RUN |
| PLG-149 | render known legend and preserve attribution | W/D; M field subset | NOT RUN |
| PLG-150 | redaction, review and revoked publication | W/D; M field subset | NOT RUN |
## Foundation gates
| Gate | Evidence |
|---|---|
| A0 | SC-001,003,004,005,006,008; v1 manifest golden compatibility; existing two reference modules |
| A1 | SC-002,007; all 150 domain fixtures and platform matrix |
| A2 | SC-009; checkout sandbox, webhook signatures, refunds, payout and ledger reconciliation; legal/store gates |
| A3 | SC-010; exact merged SHA full CI, review, staging restore/rollback, explicit production authorization |
