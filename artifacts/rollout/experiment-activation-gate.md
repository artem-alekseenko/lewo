# Experiment activation rollout gate

**Feature**: `001-language-profile-onboarding`
**Task**: T330
**Date**: 2026-10-06
**Status**: **`pending` — production experiment-activation gate `closed` — this closed or failed gate MUST NOT block ordinary guided onboarding**

This file records the Phase 26 rollout-gate **acceptance evaluation** for production
A/B activation of experiment `language-profile-onboarding-layout` version `1`
(FR-EXP-013 through FR-EXP-015, CL-003, CL-004, RISK-020).

It is a gate record, not an experiment-activation approval, not an open production A/B
rollout, not a confirmed-adult producer, and not a change to ordinary guided onboarding
enablement.

T324 archived autonomous acceptance evidence and left experiment activation **not**
approved (`artifacts/acceptance/record.md`). T325 independently keeps production guided
onboarding blocked until product-access and required-consent evidence is reliable; that
is a different gate. T183 proved the CL-003 analysis decisions, including protection
regression `safety_stopped`. T330 does **not** implement registration, consent or age
collection, account-policy administration, or a production policy-principal producer, and
does **not** turn the layout experiment on in production.

## Gate status

| Field | Value |
|-------|--------|
| Handoff / gate-record status | `pending` |
| Production experiment activation | **`closed`** |
| Ordinary guided onboarding blocked by **this** gate | **no** |
| Production guided onboarding (T325 access/consent) | independently **`closed`** until that gate's close condition; **not** a T330 claim |
| Confirmed-adult reliability (production assignment candidates) | **absent** |
| CL-003 production sample-volume gate | **MUST NOT** block first release or ordinary guided onboarding |
| Feature enablement vs experiment activation | independent (`language-profile-onboarding-enabled` vs `language-profile-onboarding-layout`) |
| Allowed close-as-passed condition | A later authorized rollout operator records passing contract, security, accessibility, localization, instrumentation, and protection evidence **and** reliable confirmed-adult experiment eligibility for assignment candidates. A remaining closed or failed state of **this** file still MUST NOT block ordinary guided onboarding for an otherwise authorized user |

Status remains `pending` and this production experiment-activation gate remains `closed`
until that close condition is met. This record itself is not a pass. Autonomous suite
PASS results are **not** production A/B activation. Leaving this gate closed or failed
**MUST NOT** prevent ordinary guided onboarding once T325 access/consent evidence is
actually operational (FR-EXP-005, FR-AUTH-007, RISK-020).

```json
{
  "schema_version": "experiment-activation-gate/1",
  "task": "T330",
  "handoff_status": "pending",
  "production_gate": "closed",
  "production_experiment_activation": "blocked",
  "ordinary_guided_onboarding_blocked_by_this_gate": false,
  "t325_guided_onboarding_independently_blocked": true,
  "confirmed_adult_reliability_production": "absent",
  "cl_003_sample_volume_blocks_release": false,
  "cl_003_cl_004_spec_approved": true,
  "feature_enablement_independent_of_experiment": true,
  "experiment_id": "language-profile-onboarding-layout",
  "experiment_version": 1,
  "registration_consent_age_producer": false,
  "acceptance_record_ref": "artifacts/acceptance/record.md",
  "policy_principal_gate_ref": "artifacts/rollout/policy-principal-gate.md",
  "experiment_analysis_suite_ref": "backend/crates/lewo_tests/tests/experiment_analysis_decisions.rs",
  "experiment_evidence_ref": "artifacts/experiment/report.txt",
  "rc_image_digest_ref": "artifacts/security/image-digest.txt",
  "rc_image_digest": "sha256:10a35ca109ef0e93514c0d5780e1204f3417afd14c4e96252defbabc8daf58e3"
}
```

## Required evidence axes (FR-EXP-013)

Production experiment activation MUST require **all** of the following. Each row is the
T330 evaluation. In-repo autonomous suites are **not** a production A/B pass.

| Axis | Required for A/B activation | In-repo evidence (not a production pass) | Production sign-off evidence | Verdict |
|------|-----------------------------|------------------------------|------------------------------|---------|
| Contract | Passing contract tests for both variants and client-visible eligibility/experiment surfaces | T308 `artifacts/contracts/phase4-report.txt` overall PASS (`bash scripts/contracts/verify-generated.sh` plus consumer compatibility). T311 `screen_document_` in `artifacts/experiment/` overall PASS | No named production contract-activation sign-off beyond the archived autonomous suite | **`not_accepted` for production A/B** |
| Security | Passing security tests; no confirmed privacy, consent, security, child-safety, or payment regression at activation | T313 `artifacts/security/report.txt` overall PASS (`rate_limit_`, `observability_`, `fault_injection_`). T297 digest `sha256:10a35ca109ef0e93514c0d5780e1204f3417afd14c4e96252defbabc8daf58e3`. T329 Firebase-privacy / adult-evidence privacy remains `closed` / `not_accepted` | No named production security sign-off that A/B may start | **`not_accepted` for production A/B** |
| Accessibility | Both variants pass accessibility tests (FR-A11Y-001..005, FR-EXP-013 start conditions) | T312 `artifacts/web/report.txt` `test:a11y` exit 0 (supporting Playwright). T328 production browser-matrix gate **`closed`**: Chrome/Edge/Firefox compact and safe-fallback cells `result: fail`; Safari.app and assistive-technology execution records **absent** | Production a11y/browser matrix is not passing | **`not_accepted` for production A/B** |
| Localization | Both variants pass localization tests (FR-A11Y-006..010) | T312 `artifacts/web/report.txt` `test:localization` exit 0 (supporting Playwright; Arabic/RTL covered in that suite) | No production localization/browser-matrix pass (T328 closed) | **`not_accepted` for production A/B** |
| Instrumentation | Assignment/A/A, exposure-not-assignment, online/offline timing, and stop-gate fixtures pass; no production A/A volume gate | T311 `artifacts/experiment/report.txt` overall PASS: `experiment_assignment_`, `exposure_timing_`, `onboarding_event_idempotency_`, `experiment_analysis_`, `analytics_delivery_fault_`. Quickstart §8 seeded A/A is autonomous only | No production instrumentation/activation sign-off | **`not_accepted` for production A/B** |
| Protection | No confirmed privacy, consent, security, child-safety, payment, or accessibility regression; stop path exists (FR-EXP-014) | T183 `experiment_analysis_protection_regression_is_safety_stopped` and `experiment_analysis_worker_stops_delivery_on_protection_regression` in `backend/crates/lewo_tests/tests/experiment_analysis_decisions.rs`; T177 `stop_experiment_delivery.rs` forces guided without new assignments | No production protection-regression clearance for A/B start; T328 compact/safe-fallback fails are not a clearance | **`not_accepted` for production A/B** |
| Confirmed-adult reliability | Reliable adult experiment-eligibility decisions for assignment candidates (FR-EXP-013, FR-AUTH-007, CL-004) | T092 / T310 `eligibility_adult_states_route_guided_without_assignment`; T152 `experiment_assignment_non_confirmed_adult_states_receive_guided`. Adult evidence is minimized `kind` + `version` only; registration/age collection remains out of scope; no production age/consent producer | Production confirmed-adult source is **absent** (T325 producer absent; T329 adult-evidence privacy not accepted) | **`absent` / `not_accepted`** |

T324 explicitly mapped “Experiment activation (confirmed-adult plus
experiment/security/a11y/localization/instrumentation/protection)” to this Phase 26 file
and did **not** approve it.

## Failed or closed experiment gate MUST NOT block ordinary guided onboarding (RISK-020)

RISK-020 is adult experiment-eligibility uncertainty blocking guided onboarding or
creating an assignment. Required control is FR-AUTH-007, FR-EXP-005, and FR-EXP-013.
Required evidence is guided-fallback and this activation-gate record.

Therefore:

1. This gate evaluates **A/B activation only**. It is not a public-onboarding enablement
   switch.
2. Ineligible, unknown, or unavailable adult experiment eligibility MUST disable
   assignment and return guided onboarding with **zero** assignment and exposure when
   product access is allowed and required consent is satisfied (FR-EXP-005, CL-004,
   SC-012). It MUST NOT fail closed as `eligibility_unavailable`.
3. If adult experiment eligibility becomes unavailable after A/B would otherwise be
   eligible to run, **new assignments MUST stop** and guided MUST remain available for
   users who pass product-access and required-consent checks (FR-EXP-013).
4. A closed, pending, or failed experiment-activation gate **MUST NOT** prevent ordinary
   guided onboarding for an otherwise authorized user (quickstart Acceptance Record;
   FR-AUTH-007 adult-only failure path).
5. Feature flag `language-profile-onboarding-enabled` remains independent of experiment
   activation (FR-EXP-001). Inactive, stopped, missing, or malformed experiment
   configuration already fail-safes to guided (`experiment_assignment_feature_enabled_inactive_experiment_delivers_guided`
   and related fixtures).

T325 remains the production gate that blocks **guided** onboarding until access/consent
evidence is reliable. Closing T325, if that later happens, MUST still leave A/B off while
this file is `closed`. This file MUST NOT be cited as a reason to keep guided blocked.

## CL-003 and CL-004 (approved specification decisions; not this gate's pass)

CL-003 and CL-004 are approved clarification groups in `spec.md`. FR-EXP-013 requires
those approved decisions **and** operational evidence. Spec approval is already present;
operational A/B evidence is not.

**CL-003** (production experiment decision policy), as bound here:

- **Do not block release on a production sample gate.** First release and ordinary guided
  onboarding MUST NOT wait for ≥100 exposures per variant.
- Normal review window: 90 days after experiment start.
- Outcome window: 24 hours from `canonicalExposureAt`.
- Compact winner only with ≥100 valid exposures per variant, ≥5 percentage-point observed
  uplift, and two-sided 95% Newcombe–Wilson interval lower bound above zero, with
  guardrails (sync ≤2%, fallback ≤1%, compact validation/abandonment no more than 3pp
  above guided, **no protection regression**).
- Otherwise finish **inconclusive** with guided as default.

T183 `experiment_analysis_*` fixtures cover compact winner, insufficient sample, uplift
below threshold, interval crossing zero, each guardrail failure, protection regression,
incomplete windows, pending outbox backlog, no counted exposure, and repeated analysis at
the same cutoff. Those fixtures are autonomous CL-003 evidence. They are **not** a
production sample-volume gate and **MUST NOT** be used to block guided onboarding.

**CL-004** (adult-only eligibility strategy), as bound here:

- Product access and required consent come from internal persisted policy and fail closed.
- Known-child status is **not** used.
- Adult experiment eligibility comes from IdP claims or internal age data collected during
  registration (out of scope for this feature). Unavailable adult eligibility **disables
  the experiment** and returns guided without assignment or exposure.
- A/B activation additionally requires reliable adult experiment eligibility. Public
  onboarding does not.

## Stop and after-end behavior (FR-EXP-014, FR-EXP-015)

Confirmed privacy, consent, security, child-safety, payment, or accessibility regression
MUST stop new experimental delivery. Normal analysis MAY end inconclusive under CL-003.
T177 `backend/crates/onboarding/src/application/stop_experiment_delivery.rs` records
`protection_regression` and forces guided without new assignments. After stop, new
onboarding MUST use guided behavior unless an approved ordinary product configuration
selects another variant (FR-EXP-015). Ended assignments MUST NOT control new screens.

A production protection regression discovered after any future close-as-passed **re-opens
this gate to `closed`** and stops A/B. It still MUST NOT block ordinary guided
onboarding.

## Bound prior evidence

| Binding | Path / identity |
|---------|-----------------|
| T324 acceptance record | `artifacts/acceptance/record.md` (experiment activation **not** approved; failed experiment gate must not block guided) |
| T325 policy-principal / guided | `artifacts/rollout/policy-principal-gate.md` (guided blocked on access/consent; adult reliability is T330; must not block guided once T325 closes) |
| T183 analysis decisions | `backend/crates/lewo_tests/tests/experiment_analysis_decisions.rs` (`experiment_analysis_*`) |
| T311 experiment archive | `artifacts/experiment/report.txt` (overall PASS) |
| T308 contracts | `artifacts/contracts/phase4-report.txt` (overall PASS) |
| T313 security suites | `artifacts/security/report.txt` (overall PASS) |
| T312 a11y / localization | `artifacts/web/report.txt` (required T312 commands exit 0; supporting Playwright only) |
| T328 browser matrix | `artifacts/rollout/browser-matrix-gate.md` (production gate `closed`) |
| T329 Firebase / adult-evidence privacy | `artifacts/rollout/firebase-privacy-gate.md` (production gate `closed`; adult evaluation must not block guided) |
| T092 / T310 eligibility | `backend/crates/lewo_tests/tests/eligibility_decision_cross_product.rs` (`eligibility_adult_states_route_guided_without_assignment`) |
| T152 assignment fallback | `backend/crates/lewo_tests/tests/experiment_assignment_and_timing.rs` (`experiment_assignment_non_confirmed_adult_states_receive_guided`) |
| T177 delivery stop | `backend/crates/onboarding/src/application/stop_experiment_delivery.rs` |
| T297 RC image digest | `artifacts/security/image-digest.txt` (`sha256:10a35ca109ef0e93514c0d5780e1204f3417afd14c4e96252defbabc8daf58e3`) |
| FR-EXP-013..015, CL-003, CL-004, RISK-020 | `specs/001-language-profile-onboarding/spec.md` |

## Close conditions (external; not claimed by T330)

This gate MAY move from `closed` to closed-as-passed only when **all** of the following
are true, recorded by a later authorized rollout operator — not by this task:

1. Contract, security, accessibility, localization, and instrumentation evidence required
   by FR-EXP-013 is passing for production activation, including both guided and compact
   variants. Supporting Playwright, axe-core, procedures, and T322/T323 handoffs **MUST
   NOT** substitute for the T328 production browser/AT matrix.
2. No confirmed privacy, consent, security, child-safety, payment, or accessibility
   regression exists at activation (FR-EXP-014 protection evidence).
3. Confirmed-adult experiment eligibility is **reliable** for assignment candidates
   (CL-004 / FR-AUTH-007). Missing, unknown, ineligible, or unavailable adult decisions
   continue to disable assignment and return guided with zero assignment and exposure.
4. Feature enablement remains independent of experiment activation. CL-003 sample size,
   90-day review, and winner rules remain analysis policy; they **MUST NOT** block first
   release or ordinary guided onboarding.
5. After any later stop, new onboarding uses guided unless an approved ordinary product
   configuration selects another variant (FR-EXP-015).
6. A failed, pending, or re-closed state of this file continues to leave ordinary guided
   onboarding unblocked by experiment activation (RISK-020).

Do not invent reviewer names, experiment-flag consoles, age-verification vendors,
credentials, or production assignment percentages here.

## Non-claims

- T330 did **not** enable production A/B assignment or change experiment configuration
  state.
- T330 did **not** implement registration, consent, age, admin, catalogue-admin, or a
  production Policy Principal Provisioning Boundary producer.
- This file is **not** passing acceptance evidence that confirmed-adult reliability or
  the FR-EXP-013 evidence axes are production-ready.
- Autonomous T308/T311/T312/T313 PASS results are **not** production experiment
  activation.
- CL-003 **MUST NOT** be read as a production sample-volume launch blocker.
- This file **MUST NOT** be used to block ordinary guided onboarding.
- Neighboring T325 policy-principal, T326 catalogue, T327 Ansible sinks, T328 browser
  matrix, T329 Firebase privacy, T331 early-dependency index, and T332 RC summary are
  out of scope except as cited evidence bindings.
- Secrets, tokens, credentials, issuer/subject values, dates of birth, and environment
  dumps are not recorded here.
