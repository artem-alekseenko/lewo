# ADR 0008: Owned policy and durable provisioning

Old path: `specs/004-registration-account-policy/adrs/0001-account-policy-boundary.md` (ADR 0001 of feature 004).
Status: Accepted for implementation, not production approval. Date: 2026-10-08.
Requirements: FR-002..012 of feature 004; Constitution II/V/IX/XIV.

Use separate account_policy capability/schema/roles. api_runtime composes verified
principals and public application ports only. Additive TypeSpec precedes consumers.
Persist decision before ProvisionPolicyPrincipal, serialize via session advisory locks,
close connection on cancellation, retry exact valid revision and supersede after expiry.
Refresh policy on every protected product request so required withdrawal fails closed
during port failure. TTL ≤240s clamped to earliest policy/entitlement/document boundary.
No synthetic background producer; expiry uses Active + Denied, never Disabled.
Adult experiment eligibility remains Unknown. Initial beta is audited migration business
data; legal registry starts empty. No production legal approval is invented.

Evidence: handoff, identity validate_command (stale rejection precedes exact replay),
role/middleware research. Rejected: cross-schema transactions, process-only mutex,
deployment-configured beta, raw UID/email keys and client-only authorization gate.
Consequence: extra local policy evaluation per protected request; outage fails closed.
Reversal requires migrating evidence/audit and preserving v1 clients, never data deletion.
