# Account policy data model

Domain types remain independent from SQL rows and HTTP DTOs.

- PrincipalKey: versioned keyed digest, no reversible UID/email.
- BetaRevision: monotonic revision, end instant, actor/reason/DB timestamp. Initial end
  2026-12-30T21:00:00Z; latest uniquely ordered valid revision is active.
- DocumentVersion: purpose/version/digest/effective_at/locale/source/classification/
  applicability/approval. Required Terms and Privacy; no approved production seed.
- EvidenceEvent: principal, stable client operation UUID, exact canonical request,
  accepted/withdrawn purpose/version/digest, adult representation/optional choices, DB time.
- EntitlementRevision: grant/revoke, starts_at, nullable ends_at, explicit indefinite,
  actor/reason/DB timestamp. Half-open active interval. Later grant is a new revision.
- DecisionRevision: unique bounded version, access/consent, source/rule, decided_at,
  valid_until. Active lifecycle and Unknown adult eligibility without evidence.
- Attempt: applied/retry/superseded status and timestamp, bounded outcome.

Same inputs + rule v1 + DB reference time → same decisions. Changed decisions strictly
increase decided_at. Nonadvancing clock fails closed. Runtime appends evidence/revisions;
admin appends beta/documents/entitlements; migration owns privileges. Missing/invalid
required registry invalidates access and consent. Optional choices never gate access.
