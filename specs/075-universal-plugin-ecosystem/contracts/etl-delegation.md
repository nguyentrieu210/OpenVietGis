# ETL delegation — internal policy contract (not an active API)

The existing TransferScope is human-only. The job-scoped policy in ovg-storage
transfers/delegation.rs is a necessary component, not an authorization provider
or background worker. Never accept authority snapshots from a request.

## Immutable binding and eligibility

Each grant binds exactly one organization, project, job, operation, inspected
asset and SHA256, request and inspection fingerprints, granting user, service
principal and credential. All identifiers must be non-nil. Only deferred
imports with the exact scheduled time qualify. No export, arbitrary SQL,
external source refresh, or plugin mutation authority is included.

The due time is at most 30 days after issuance, the execution window is at
most 24 hours from due time, and the absolute attempt ceiling is 1–5.
Expiry is exclusive; no grace or implicit renewal. The live grant identity,
grantor's delegation permission, principal edit permission, credential status,
project writability, and asset digest must all still match. A revoked or
expired grant cannot claim or publish. Publication additionally binds the
durably claimed attempt number, grant, job, principal and credential.

## Required integration before enabling execution

- Human-only grant creation with current project management authority, explicit
  reviewed job/asset consent, immutable records and revocation audit.
- Canonical service authentication, fresh credential/permission ceiling checks,
  RLS enforcement, and locked authoritative grant/attempt reads.
- Existing organization/project/job lock order; atomic attempt claim and
  durable service actor identity, no reuse of a human cookie or session.
- Recheck exact grant, inspection, source and claimed attempt in the same
  publication transaction. Cancel/revoke/expire deny publication.
- No fallback to human identity or general runtime role escalation. Fail closed
  until all integration gates pass.
- Qualify concurrent claims, cancellation/revocation races, expiry, crash/restart,
  mixed-version compatibility, and cross-tenant isolation against a real
  authenticated disposable database.

The initial policy deliberately limits grants to a single scheduled snapshot
import and a named credential. A rotated credential requires a fresh grant.
Migration 0062 and human manager prepare/list/revoke endpoints persist staged consent.
The API explicitly returns execution_supported=false; RLS denies service access.
There is no autonomous scheduling or delegated TransferScope.
