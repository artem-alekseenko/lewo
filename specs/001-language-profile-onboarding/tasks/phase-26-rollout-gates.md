## Phase 26: External Rollout Gates and Release Evidence

**Purpose**: Production gates distinct from code completion; browser rollout depends on post-image execution records, not templates.

- [ ] T325 Record Policy Principal Provisioning Boundary gate status in `artifacts/rollout/policy-principal-gate.md` requiring the external producer to call the identity_access port only; keep synthetic fixtures for non-prod; block production guided onboarding until access/consent evidence is reliable (refs: plan External Dependencies, research §14, FR-AUTH-007) (depends: T081, T324)
- [ ] T326 [P] Record the approved active catalogue rollout gate in `artifacts/rollout/catalogue-gate.md`, confirming before guided onboarding is enabled that: exactly one valid active catalogue exists; its catalogue version and content digest match the reviewed release source; the approved product language-option matrix covers the required native, learning, and target roles, reviewed script/region variants, and required LTR/RTL metadata; catalogue-aware readiness is included in the release evidence; and any mismatch keeps the rollout gate closed (refs: spec Assumptions catalogue required) (depends: T063, T324)
- [ ] T327 [P] Record production TLS proxy and telemetry sink acceptance in `artifacts/rollout/ansible-sinks-gate.md` against retention, alerts, redaction, and cost ceiling (refs: research §14, ADR-0006) (depends: T246, T272, T324)
- [ ] T328 Record complete latest-two-major browser evidence gate in `artifacts/rollout/browser-matrix-gate.md` covering Chrome, Edge, Firefox, and real Safari plus assistive-technology execution records against the RC image digest; keep Playwright WebKit supporting-only; MUST NOT accept procedure templates alone (refs: FR-A11Y-011, CL-002, RISK-015) (depends: T320, T321, T322, T323, T324)
- [ ] T329 [P] Record Firebase revocation-latency and adult-evidence privacy acceptance in `artifacts/rollout/firebase-privacy-gate.md` (refs: ADR-0004, research §14, FR-SEC-008) (depends: T067, T092, T324)
- [ ] T330 Record experiment activation gate in `artifacts/rollout/experiment-activation-gate.md` requiring contract/security/a11y/localization/instrumentation/protection evidence plus confirmed-adult reliability; failed experiment gate must not block ordinary guided onboarding (refs: FR-EXP-013..015, CL-003/004, RISK-020) (depends: T324, T325, T183)
- [ ] T331 [P] Reference Phase 2 gate evidence from `artifacts/rollout/{sqlx-pg18,jsonwebtoken,schema-validator,firebase-web-sdk}-gate.md` and the retained probe tests in `artifacts/rollout/early-dependency-gates-index.md` without reopening those decisions (refs: research §14) (depends: T016, T018, T020, T023, T030, T324)
- [ ] T332 Publish release-candidate summary `artifacts/rollout/rc-summary.md` stating implementation complete versus gates open/closed and confirming no registration/consent/age/admin/catalogue-admin/production policy-principal producer was implemented (refs: Scope controls, quickstart Acceptance Record) (depends: T325, T326, T327, T328, T329, T330, T331)

**Checkpoint**: RC summary states code-complete vs gates open/closed; no out-of-scope producer implemented.

---

