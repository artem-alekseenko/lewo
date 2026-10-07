# Release-candidate summary

**Feature**: `001-language-profile-onboarding`
**Task**: T332
**Date**: 2026-10-07
**Status**: **superseded by post-T332 source changes — new RC required — production rollout `closed`**

> Amendment 2026-10-07: the reviewed catalogue gained French and Italian and the
> implementation received browser-RC defect fixes after T332. The T297 image and this
> historical T332 summary no longer describe a releasable build. Build and validate a
> new immutable RC before any production gate can pass.

This file is the Phase 26 release-candidate summary. It states that in-scope
application implementation is complete, records each bound Phase 26 gate as
**open** or **closed**, and confirms that this feature did **not** implement
registration, consent collection, age collection, account-policy administration,
catalogue administration, or a production Policy Principal Provisioning Boundary
producer.

It is **not** a production rollout approval, **not** an open guided-onboarding
claim, and **not** a pass of the quickstart Acceptance Record rollout sentence.
T325 MUST NOT be treated as a passing producer or open-onboarding claim.

## Verdict

| Field | Value |
|-------|--------|
| In-scope implementation | **complete** (code-complete for this feature's assigned tasks) |
| Production rollout | **`closed`** |
| Production guided onboarding | **`closed`** (T325 access/consent producer absent) |
| Production experiment activation | **`closed`** (T330; this closed/failed gate MUST NOT block ordinary guided onboarding) |
| Out-of-scope producers implemented | **none** |
| Allowed later amendment | Only a later authorized rollout operator may move a named production gate from `closed` to closed-as-passed using that gate's own close conditions. This summary MUST NOT invent those passes |

```json
{
  "schema_version": "rc-summary/1",
  "task": "T332",
  "implementation_complete": true,
  "superseded_by_post_t332_source_changes": true,
  "new_rc_required": true,
  "production_rollout": "closed",
  "production_guided_onboarding": "closed",
  "production_experiment_activation": "closed",
  "ordinary_guided_onboarding_blocked_by_experiment_gate": false,
  "registration_implemented": false,
  "consent_collection_implemented": false,
  "age_collection_implemented": false,
  "account_policy_admin_implemented": false,
  "catalogue_admin_implemented": false,
  "production_policy_principal_producer_implemented": false,
  "out_of_scope_producers_implemented": false,
  "acceptance_record_ref": "artifacts/acceptance/record.md",
  "policy_principal_gate_ref": "artifacts/rollout/policy-principal-gate.md",
  "rc_image_digest_ref": "artifacts/security/image-digest.txt",
  "rc_image_digest": "sha256:10a35ca109ef0e93514c0d5780e1204f3417afd14c4e96252defbabc8daf58e3",
  "scope_controls_refs": [
    "specs/001-language-profile-onboarding/spec.md#scope",
    "specs/001-language-profile-onboarding/tasks/overview.md",
    "specs/001-language-profile-onboarding/tasks/traceability.md",
    "artifacts/rollout/firebase-web-sdk-gate.md"
  ],
  "quickstart_acceptance_record_ref": "specs/001-language-profile-onboarding/quickstart.md"
}
```

## Implementation complete versus gates open/closed

In-scope implementation for this feature is **complete**. T324 archived autonomous
acceptance evidence under `artifacts/acceptance/record.md`. Code-complete is not
production-ready. Quickstart Acceptance Record: the feature is ready for rollout
only when the Policy Principal Provisioning Boundary producer is operational and
public access/consent decisions are reliable. That producer remains absent.

Phase 26 production gates below stay **closed** unless a later authorized operator
records that gate's own close-as-passed condition. T331 is an index of already
accepted Phase 2 dependency decisions; it does not open production onboarding.

| Gate | Record | Handoff / record status | Production gate | Notes |
|------|--------|-------------------------|-----------------|-------|
| Policy Principal Provisioning Boundary (T325) | `artifacts/rollout/policy-principal-gate.md` | `pending` | **`closed`** | Production producer **absent**. Public access/consent not reliable. Guided onboarding blocked. |
| Approved active catalogue (T326) | `artifacts/rollout/catalogue-gate.md` | `matched` (reviewed RC source) | **`closed`** | Match is not live production enablement. Catalogue-admin absent. Mismatch keeps the gate closed. T325 still blocks onboarding. |
| Production TLS proxy and telemetry sinks (T327) | `artifacts/rollout/ansible-sinks-gate.md` | `pending` | **`closed`** | Ansible inventory not approved. Proxy and sink products unselected. |
| Browser matrix (T328) | `artifacts/rollout/browser-matrix-gate.md` | `pending` | **`closed`** | Chrome/Edge/Firefox records exist and fail required cells. Safari.app and AT genuine execution records **absent**. Playwright WebKit is supporting-only. |
| Firebase revocation latency and adult-evidence privacy (T329) | `artifacts/rollout/firebase-privacy-gate.md` | `pending` | **`closed`** | Production security/privacy sign-off absent. |
| Experiment activation (T330) | `artifacts/rollout/experiment-activation-gate.md` | `pending` | **`closed`** | Confirmed-adult reliability absent. A closed or failed experiment gate MUST NOT block ordinary guided onboarding for an otherwise authorized user. |
| Early dependency gates index (T331) | `artifacts/rollout/early-dependency-gates-index.md` | `indexed` | **not a production onboarding switch** | Phase 2 SQLx, jsonwebtoken, schema-validator, and Firebase web SDK decisions remain **accepted** and are **not reopened**. |

Supporting Safari and assistive-technology **handoffs** remain pending and
**closed** (`artifacts/rollout/safari-manual-gate.md`,
`artifacts/rollout/assistive-technology-manual-gate.md`). They are not passing
evidence (T322/T323 via T328).

**No Phase 26 production enablement gate is open.**

## Scope controls — no out-of-scope producer implemented

Normative scope controls (spec.md Scope; tasks overview Out of scope; tasks
traceability Scope confirmation; T023 `firebase-web-sdk-gate.md` Scope controls)
forbid this feature from implementing registration, consent/age collection,
account-policy administration, catalogue administration, or a production
provisioning producer.

| Out-of-scope surface | Implemented in this feature? | Evidence |
|----------------------|------------------------------|----------|
| Registration UI / workflow | **no** | Port documents producer outside this feature (`provision_policy_principal.rs`); web token boundary is provider-neutral with no registration/sign-in UI (tasks overview). |
| Consent collection | **no** | Feature evaluates persisted required-consent decisions; it does not collect consent. T325 production producer absent. |
| Age collection | **no** | Adult evidence is minimized `kind` + `version` only. T329: no date of birth; no known-child status. |
| Account-policy administration | **no** | Administration deferred to the future registration/account-policy capability (plan External Dependencies). |
| Catalogue administration | **no** | T326 `catalogue_admin_implemented: false`. Approved catalogue is the reviewed bootstrap source, not an admin UI. |
| Production Policy Principal Provisioning Boundary producer | **no** | T081 / T325: producer absent; only the `identity_access` application port exists. Synthetic fixtures are non-production only. |

Quickstart Prerequisites and Acceptance Record: this feature must not silently
implement registration, consent collection, age collection, or policy
administration. Production guided onboarding stays blocked until a real
registration/account-policy producer and its access/consent evidence are
operational. Experiment activation additionally requires confirmed-adult
reliability plus experiment, security, accessibility, localization,
instrumentation, and protection evidence. A failed experiment gate must not
prevent ordinary guided onboarding for an otherwise authorized user.

## Quickstart Acceptance Record mapping

Archive items stored by T324 remain those in `artifacts/acceptance/record.md`.
This summary does **not** convert Phase 26 closed gates into passing rollout
approvals.

| Quickstart Acceptance Record item | This summary |
|-----------------------------------|--------------|
| TypeSpec, suite reports, assignment/exposure, SBOM/digest, capacity, backup/rollback | Archived by T324; not reopened here |
| Explicit Firebase revocation-window / timing-anchor / tombstone privacy approval | T329 **closed**; not approved |
| Actual Safari matrix | T328 **closed**; Safari/AT genuine records absent |
| Production telemetry retention/alert wiring | T327 **closed**; not approved |
| Policy Principal producer operational; public access/consent reliable | T325 **closed**; producer absent; **not** ready for rollout |
| Experiment activation (confirmed-adult plus listed gates) | T330 **closed**; MUST NOT block ordinary guided onboarding |

## Bound prior evidence

| Binding | Path / identity |
|---------|-----------------|
| T324 acceptance record | `artifacts/acceptance/record.md` |
| T325–T331 gate records | `artifacts/rollout/{policy-principal,catalogue,ansible-sinks,browser-matrix,firebase-privacy,experiment-activation}-gate.md`, `artifacts/rollout/early-dependency-gates-index.md` |
| T081 producer-out-of-scope port | `backend/crates/identity_access/src/application/ports/provision_policy_principal.rs` |
| T023 Scope controls | `artifacts/rollout/firebase-web-sdk-gate.md` |
| Spec Scope | `specs/001-language-profile-onboarding/spec.md` |
| Tasks scope controls | `specs/001-language-profile-onboarding/tasks/overview.md`, `specs/001-language-profile-onboarding/tasks/traceability.md` |
| Quickstart Acceptance Record | `specs/001-language-profile-onboarding/quickstart.md` |
| Plan External Dependencies | `specs/001-language-profile-onboarding/plan.md` |
| T297 RC image digest | `artifacts/security/image-digest.txt` (`sha256:10a35ca109ef0e93514c0d5780e1204f3417afd14c4e96252defbabc8daf58e3`) |

## Non-claims

- This summary does **not** open production guided onboarding or experiment
  activation.
- T325 is **not** a passing producer and **not** an open-onboarding claim.
- T326 catalogue match against reviewed RC source is **not** live production
  enablement.
- Chrome/Edge/Firefox fail records, Safari/AT handoffs, procedures, placeholders,
  and Playwright WebKit are **not** a passing browser matrix.
- Autonomous suite PASS results are **not** production security/privacy sign-off
  or production A/B activation.
- T331 does **not** reopen Phase 2 dependency decisions.
- Secrets, tokens, credentials, issuer/subject values, and environment dumps are
  not recorded here.
