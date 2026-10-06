# Firebase revocation-latency and adult-evidence privacy gate

**Feature**: `001-language-profile-onboarding`
**Task**: T329
**Date**: 2026-10-06
**Status**: **`pending` — production security/privacy sign-off absent — gate `closed`**

This file records the Phase 26 rollout-gate **acceptance evaluation** for Firebase
revocation latency and adult-evidence / active-account operation-integrity privacy
(research.md §14, ADR-0004, FR-SEC-008).

It is a gate record, not a production security sign-off, not a privacy/legal review
approval, not an ADR amendment, and not an open production rollout.

T067 implemented the bounded Firebase certificate cache and fail-closed unavailable
behavior; local RS256 verification does not look up provider revocation on every
request. T092 proved fail-closed access/consent and guided-without-assignment adult
states. T324 archived autonomous acceptance evidence and left explicit approval of the
Firebase token-expiry revocation window, timing-anchor threat model, and operation
tombstone privacy classification **not** approved. T329 does **not** add a Firebase
session-revocation checker, collect date of birth, evaluate known-child status, or
implement registration/consent/age administration.

## Gate status

| Field | Value |
|-------|--------|
| Handoff / gate-record status | `pending` |
| Production security/privacy sign-off | **absent** |
| Production Firebase-privacy gate | **`closed`** |
| Provider revocation lookup on every request | **absent** (ADR-0004 first-release semantics) |
| Immediate-revocation port (`ExternalSessionStateChecker`) | **not approved** for this feature |
| Adult-evidence fields retained internally | minimized `kind` + `version` metadata; **no** date of birth; **no** known-child status |
| Active-account operation-integrity record | minimized `operation_nonreuse_tombstones` (`operation_id`, `product_user_id`, `expired_at`) |
| Allowed close-as-passed condition | A later authorized security owner explicitly accepts provider revocation delay no longer than ID-token expiry, and a later authorized privacy/legal review accepts the minimized internal adult-evidence and active-account operation-integrity records, without requiring an ADR-0004 or ADR-0002 amendment |

Status remains `pending` and this production gate remains `closed` until that close
condition is met. This record itself is not a pass. Architecture ADRs and autonomous
suites are **not** a substitute for production security/privacy sign-off.

```json
{
  "schema_version": "firebase-privacy-gate/1",
  "task": "T329",
  "handoff_status": "pending",
  "production_gate": "closed",
  "production_security_privacy_signoff": false,
  "revocation_latency_acceptance": "not_accepted",
  "adult_evidence_privacy_acceptance": "not_accepted",
  "operation_integrity_privacy_acceptance": "not_accepted",
  "timing_anchor_threat_model_acceptance": "not_accepted",
  "revocation_delay_bound": "id_token_expiry_approximately_one_hour",
  "per_request_provider_revocation_lookup": false,
  "external_session_state_checker": "not_approved_this_feature",
  "known_child_status_evaluated": false,
  "product_adult_only": true,
  "adult_evidence_stores_date_of_birth": false,
  "adult_evidence_fields": ["adult_experiment_eligibility", "adult_evidence_kind", "adult_evidence_version"],
  "operation_tombstone_fields": ["operation_id", "product_user_id", "expired_at"],
  "adr_0004_amended": false,
  "adr_0002_amended": false,
  "acceptance_record_ref": "artifacts/acceptance/record.md",
  "certificate_cache_ref": "backend/crates/identity_access/src/infrastructure/firebase/certificate_cache.rs",
  "jwt_verifier_ref": "backend/crates/identity_access/src/infrastructure/firebase/jwt_verifier.rs",
  "eligibility_suite_ref": "backend/crates/lewo_tests/tests/eligibility_decision_cross_product.rs",
  "privacy_report_ref": "artifacts/privacy/report.txt",
  "rc_image_digest_ref": "artifacts/security/image-digest.txt",
  "rc_image_digest": "sha256:10a35ca109ef0e93514c0d5780e1204f3417afd14c4e96252defbabc8daf58e3"
}
```

## Research §14 / ADR-0004 / FR-SEC-008 exit criterion

Research.md §14 closes this item **before production security/privacy sign-off**:

1. Security **MUST** explicitly accept provider-side revocation or disablement delay no
   longer than the already-issued ID token's expiry (normally about one hour).
2. Privacy/legal review **MUST** accept the minimized internal adult-evidence records and
   the minimized active-account operation-integrity records.
3. If either acceptance is refused, ADR-0004 and/or ADR-0002 **MUST** be amended before
   rollout. T329 does **not** invent that amendment.

FR-SEC-008 (context for the adult-evidence half): the product is adult-only; known-child
status is not evaluated; all users are treated as adults for onboarding; experiment
eligibility still requires confirmed adult age via IdP claims or internal age data per
CL-004; missing or unknown adult eligibility disables assignment and returns guided
onboarding.

No named production security owner, privacy officer, or legal review artifact exists in
this repository for this RC. Therefore items 1–2 cannot be accepted for production.
ADR-0004 / ADR-0002 / ADR-0005 remain the **architecture** decisions that a later
sign-off would accept or force to be amended; they are **not** that sign-off.

## Acceptance evaluation

Each row is the T329 evaluation. In-repo architecture and autonomous suites are **not**
production security/privacy/legal acceptance.

| Axis | Required | In-repo evidence (not a production pass) | Production sign-off evidence | Verdict |
|------|----------|------------------------------------------|------------------------------|---------|
| Firebase revocation latency | Security explicitly accepts provider revocation/disablement delay bounded by ID-token expiry (~1 hour). No per-request Firebase account lookup. Local disabled/deleted enforcement remains immediate (ADR-0004, research.md §4 and §14). | T066/T067 local RS256 verification + bounded certificate cache (`jwt_verifier.rs`, `certificate_cache.rs`). Certificate fetch is the fixed Google x509 endpoint only; there is no `ExternalSessionStateChecker` and no per-request revocation API. Internal `identity_access` lifecycle still evaluates on every authenticated request. T324 left this approval unclaimed. | No named security-owner production sign-off for this RC | **`not_accepted`** |
| Adult-evidence privacy | Privacy/legal review accepts minimized internal adult evidence. FR-SEC-008: adult-only product; known-child status is not evaluated; experiment eligibility still needs confirmed adult evidence; missing/unknown adult eligibility disables assignment and returns guided onboarding. Ordinary Firebase claims are not adulthood proof (ADR-0004). | `account_policy_states` stores four-state `adult_experiment_eligibility` plus optional `adult_evidence_kind` / `adult_evidence_version` (`AdultPolicyEvidence`). No date-of-birth column, no known-child column, no Firebase UID as age proof. T092 `eligibility_adult_states_route_guided_without_assignment` keeps onboarding available for ineligible/unknown/unavailable adult states and assigns only `Confirmed`. T314 `owner_export_` / `retention_` / `deletion_contribution_` archived under `artifacts/privacy/`. | No privacy/legal review artifact for this RC | **`not_accepted`** |
| Active-account operation-integrity records | Privacy/legal review accepts the minimized tombstone retained while the account is active (research.md §14, ADR-0002). | After 90 days, full operations compact to `operation_nonreuse_tombstones` with only `operation_id`, `product_user_id`, and `expired_at`. Compaction drops copied `AccountBindingId`, digest, key ID, choices, result payload, and session/document/correlation identifiers (data-model Retention, T107). Tombstones participate in owner export and are removed or irreversibly de-identified on account deletion. | No privacy/legal classification sign-off for this RC | **`not_accepted`** |
| Timing-anchor threat model (quickstart archive item mapped here by T324) | Explicit approval of the ADR-0005 threat model: timing evidence is low-stakes experiment telemetry; a malicious browser can misreport monotonic elapsed time; the token carries no bearer, external subject, selected language, or date of birth. | ADR-0005 is Accepted architecture. T153/T156 implement and test the purpose-separated HS256 anchor. T324 did **not** approve this item. | No production security sign-off for this RC | **`not_accepted`** |

T314 privacy-suite PASS and T310 `eligibility_` PASS remain autonomous evidence that the
minimized records behave as specified. They are **not** privacy/legal review.

## Bound architecture that a later sign-off would accept or force to amend

Do not treat this section as approval. It is the residual-risk surface named by the
cited ADRs.

### Revocation window (ADR-0004)

Local signature verification does not immediately observe Firebase refresh-token
revocation or provider-side user disablement. The first-release residual risk is bounded
by ID-token expiry (normally about one hour). The adapter **MUST NOT** call Firebase on
every product request. Every authenticated request still evaluates internal lifecycle,
product-access, and required-consent state, so local disabled or deleted status is
immediate.

Immediate provider-side revocation is **not** an approved requirement for this feature.
A later threat assessment that requires it **MUST** add a provider-neutral
`ExternalSessionStateChecker` under a separate ADR; it **MUST NOT** change
`ProductUserId` or public contracts.

### Adult evidence (FR-SEC-008, CL-004, ADR-0004)

- The product is adult-only. Known-child status is **not** evaluated.
- All users are treated as adults for onboarding.
- Firebase UID and ordinary Firebase identity claims are **not** proof of adulthood.
- Initial experiment eligibility uses confirmed internal persisted age evidence collected
  by the out-of-scope registration/policy flow (`kind` + `version` only in this feature).
- Missing, unknown, ineligible, conflicting, or unavailable adult evidence disables
  assignment and returns guided onboarding. It **MUST NOT** block ordinary guided
  onboarding for an otherwise authorized user.
- Product access and required consent always come from internal persisted policy and fail
  closed independently of adult evidence.

### Active-account operation-integrity tombstones (ADR-0002)

The compact tombstone is retained while the account remains active because FR-OFF-011
forbids later resurrection. It is personal-data inventory, owner-export, and
deletion-scoped. Only the minimum fields survive the 90-day full-record period. A later
review that rejects this classification **MUST** amend ADR-0002 before rollout rather
than silently deleting resurrection protection.

Related identity non-rebinding digests (`deleted_identity_tombstones`) are a separate
pseudonymous integrity record whose privacy classification the data-model already
defers to security review. They are not a substitute for the operation-tombstone
acceptance named by research.md §14.

### Timing-anchor threat model (ADR-0005; T324 mapping)

“Verifiable server-anchored timing evidence” means the server proves the anchor and
experiment/session bindings and bounds the client monotonic delta. It does **not** prove
that a malicious browser reported the true render instant. That limitation is accepted
in ADR-0005 because the value is used only for aggregate low-stakes experiment analysis,
never for authentication, consent, age, authorization, payment, or profile validity.

## Bound prior evidence

| Binding | Path / identity |
|---------|-----------------|
| T067 certificate cache | `backend/crates/identity_access/src/infrastructure/firebase/certificate_cache.rs` |
| T066 local RS256 verifier | `backend/crates/identity_access/src/infrastructure/firebase/jwt_verifier.rs` |
| T092 eligibility cross-product | `backend/crates/lewo_tests/tests/eligibility_decision_cross_product.rs` (`eligibility_access_and_consent_cross_product_is_fail_closed`, `eligibility_adult_states_route_guided_without_assignment`) |
| T107 / ADR-0002 operation tombstones | `language_profile.operation_nonreuse_tombstones`; `backend/crates/language_profile/src/application/compact_operations.rs` |
| T314 privacy suites | `artifacts/privacy/report.txt` (`owner_export_`, `retention_`, `deletion_contribution_`; overall PASS) |
| T310 eligibility archive | `artifacts/integration/` (`eligibility_` filter) |
| T324 acceptance record | `artifacts/acceptance/record.md` (Firebase revocation window / timing-anchor / tombstone privacy **not** approved there) |
| T297 RC image digest | `artifacts/security/image-digest.txt` (`sha256:10a35ca109ef0e93514c0d5780e1204f3417afd14c4e96252defbabc8daf58e3`) |
| ADR-0004 | `specs/001-language-profile-onboarding/adrs/0004-firebase-authentication-trust-boundary.md` |
| ADR-0002 | `specs/001-language-profile-onboarding/adrs/0002-postgresql-identity-profile-and-idempotency.md` |
| ADR-0005 | `specs/001-language-profile-onboarding/adrs/0005-bounded-offline-and-experiment-timing.md` |
| Research §14 | `specs/001-language-profile-onboarding/research.md` |
| FR-SEC-008 / CL-004 | `specs/001-language-profile-onboarding/spec.md` |

T325 independently keeps production guided onboarding blocked until access/consent
evidence is reliable. Closing or leaving this Firebase-privacy gate pending does **not**
enable public onboarding. Failed adult evaluation alone **MUST NOT** block ordinary
guided onboarding (FR-SEC-008 / FR-AUTH-007); confirmed-adult plus experiment activation
belongs to T330.

## Close conditions (external; not claimed by T329)

This gate MAY move from `closed` to closed-as-passed only when **all** of the following
are true, recorded by a later authorized security and privacy/legal owner — not by this
task:

1. A named security owner accepts the ADR-0004 residual risk: provider revocation or
   disablement may lag until ID-token expiry (approximately one hour), with no
   per-request Firebase revocation lookup, while local lifecycle disable/delete remains
   immediate.
2. A named privacy/legal review accepts storing only `adult_experiment_eligibility` plus
   optional `adult_evidence_kind` / `adult_evidence_version`, with no date of birth, no
   known-child evaluation, and no ordinary Firebase claim used as adulthood proof.
3. That same privacy/legal review accepts retaining minimized
   `operation_nonreuse_tombstones` (`operation_id`, `product_user_id`, `expired_at`) for
   the active-account lifetime, with owner export and deletion as specified.
4. The same production security/privacy sign-off accepts the ADR-0005 timing-anchor
   threat model (low-stakes telemetry; dishonest-browser residual risk), or records a
   required amendment.
5. If any of items 1–4 is refused, ADR-0004 and/or ADR-0002 (and ADR-0005 if the
   timing-anchor model is refused) are amended **before** rollout.

Do not invent reviewer names, sign-off tickets, Firebase project IDs, credentials, or
revocation-API endpoints here.

## Non-claims

- T329 did **not** implement immediate Firebase revocation checking or a session-state
  port.
- T329 did **not** collect age, date of birth, known-child status, registration, or
  consent.
- This file is **not** passing production security/privacy/legal acceptance evidence.
- Architecture ADR “Accepted” status and T314/T310 suite PASS are **not** the research
  §14 sign-off.
- Neighboring T325 policy-principal, T326 catalogue, T327 Ansible sinks, T328 browser
  matrix, T330 experiment activation, T331 early-dependency index, and T332 RC summary
  are out of scope.
- Secrets, tokens, credentials, issuer/subject values, dates of birth, and environment
  dumps are not recorded here.
