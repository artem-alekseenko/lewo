# Policy Principal Provisioning Boundary gate

**Feature**: `001-language-profile-onboarding`
**Task**: T325
**Date**: 2026-10-06
**Status**: **`pending` — production guided-onboarding gate `closed`**

This file records the Phase 26 rollout-gate status for the external **Policy Principal
Provisioning Boundary**. It is a gate record, not a producer implementation, not
production access/consent evidence, and not an open production onboarding approval.

T324 archived autonomous acceptance evidence and explicitly left this gate unapproved
(`artifacts/acceptance/record.md`). T081 documented that the production producer remains
outside this feature. T325 does **not** implement registration, consent collection, age
collection, account-policy administration, or a production producer.

## Gate status

| Field | Value |
|-------|--------|
| Handoff / gate-record status | `pending` |
| Production guided onboarding | **`closed`** |
| Production Policy Principal Provisioning Boundary producer | **absent** (out of scope for this feature) |
| Allowed close condition | A future registration/account-policy producer, owned outside this feature, provisions exact verified issuer-subject policy input **only** through the provider-neutral `identity_access` application port, and product-access plus required-consent evidence is reliable for public onboarding |

Status remains `pending` and production guided onboarding remains `closed` until that
close condition is met. This record itself is not a pass.

```json
{
  "schema_version": "policy-principal-gate/1",
  "task": "T325",
  "handoff_status": "pending",
  "production_gate": "closed",
  "production_guided_onboarding": "blocked",
  "production_producer": "absent",
  "producer_write_path": "identity_access_application_port_only",
  "direct_private_table_writes": false,
  "synthetic_fixtures_production": false,
  "synthetic_fixtures_non_prod": true,
  "port_ref": "backend/crates/identity_access/src/application/ports/provision_policy_principal.rs",
  "port_trait": "ProvisionPolicyPrincipal",
  "acceptance_record_ref": "artifacts/acceptance/record.md",
  "autonomous_producer_implementation": false
}
```

## Required producer boundary

The future registration/account-policy capability **MUST**:

1. Authenticate and authorize its own producer (production authz/ops interface deferred
   to that owning feature).
2. Call **only** the provider-neutral `identity_access` application port
   `ProvisionPolicyPrincipal` (`provision` command) in
   `backend/crates/identity_access/src/application/ports/provision_policy_principal.rs`.
3. Provision exact verified issuer-subject policy input **before** first onboarding
   access.
4. **MUST NOT** write `identity_access` or any other module's private PostgreSQL tables
   directly (`policy_principals`, `account_policy_states`, or otherwise).

Plan External Dependencies, research.md §14, data-model ownership, and ADR-0002 require
this port-only write path. `api_runtime` HTTP composition is not a substitute producer.

## Synthetic fixtures (non-production only)

Bounded synthetic fixtures remain the **only** approved policy-principal input for
local, contract, integration, staging, and other explicitly non-production environments
until a real producer is operational.

| Surface | Path / hook | Production use |
|---------|-------------|----------------|
| Policy-principal fixture family | `backend/crates/lewo_tests/fixtures/policy_principals/` | **forbidden** |
| Identity port suite | `backend/crates/lewo_tests/tests/identity_policy_principal_port.rs` (`identity_` filter) | **not** production evidence |
| k6 non-prod provision hook | `deploy/k6-fixture/provision-policy-principals.sh` via `LEWO_K6_POLICY_PROVISION_COMMAND` | **forbidden** in production |

Synthetic fixtures **MUST** call the same `identity_access` application port. They MUST
NOT be wired into the production composition feature set. A bare verified Firebase
identity (`identity_only/bare_verified_firebase_identity.json`) is not product-access,
consent, lifecycle, or adult-policy evidence.

## Production guided onboarding remains blocked (FR-AUTH-007)

Public onboarding requires a **reliable** product-access decision and a **reliable**
required-consent decision (FR-AUTH-007 / CL-004). Missing, stale, ambiguous, conflicting,
unknown, or unavailable access or consent **MUST** fail closed. No valid Firebase token
alone creates allowed access or satisfied consent.

Until the real producer and its access/consent evidence are operational:

- production guided onboarding stays **blocked**;
- this gate stays **closed**;
- T332 MUST NOT treat this file as a passing producer or open-onboarding claim.

Adult experiment-eligibility reliability is **not** a close condition for this gate.
Failure of adult evaluation alone MUST disable assignment and return guided onboarding
for an otherwise authorized user (FR-AUTH-007). Confirmed-adult plus experiment
activation evidence belongs to T330 and MUST NOT block ordinary guided onboarding once
this access/consent gate is actually closed.

## Bound prior evidence

| Binding | Path / identity |
|---------|-----------------|
| T081 producer-out-of-scope documentation | `backend/crates/identity_access/src/application/ports/provision_policy_principal.rs` |
| T078 application service | `backend/crates/identity_access/src/application/provision_policy_principal.rs` (writes only through `PolicyRepository`) |
| T324 acceptance record | `artifacts/acceptance/record.md` (Policy Principal gate **not** approved; guided onboarding not production-ready) |
| Plan External Dependencies | `specs/001-language-profile-onboarding/plan.md` |
| Research §14 exit criterion | `specs/001-language-profile-onboarding/research.md` |
| FR-AUTH-007 | `specs/001-language-profile-onboarding/spec.md` |

T275 readiness does not treat producer availability as a network health dependency.
Absence of a producer is therefore compatible with process readiness and still **blocks
production guided onboarding** here.

## Close conditions (external; not claimed by T325)

This gate MAY move from `closed` to closed-as-passed only when **all** of the following
are true, recorded by the owning registration/account-policy feature or a later authorized
rollout operator — not by this task:

1. A production producer exists outside this feature and calls `ProvisionPolicyPrincipal`
   only.
2. Direct private-table writes by that producer are absent.
3. Product-access and required-consent evidence for public onboarding is reliable
   (allowed + satisfied where onboarding is permitted; otherwise explicit fail-closed
   deny/unavailable outcomes).
4. Missing/stale/ambiguous/unreliable provisioning continues to fail closed.
5. Synthetic fixtures remain confined to non-production environments.

Do not invent producer URLs, credentials, or operational interfaces here.

## Non-claims

- T325 did **not** implement a production Policy Principal Provisioning Boundary
  producer.
- This file is **not** passing acceptance evidence that public access/consent is
  operational.
- Neighboring T326 catalogue, T327 Ansible sinks, T328 browser matrix, T329 Firebase
  privacy, T330 experiment activation, T331 early-dependency index, and T332 RC summary
  are out of scope.
- Secrets, tokens, credentials, issuer/subject values, and environment dumps are not
  recorded here.
