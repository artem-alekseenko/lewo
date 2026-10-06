# Cross-story acceptance record

- Task: T324
- Feature: `001-language-profile-onboarding`
- Refs: `specs/001-language-profile-onboarding/quickstart.md` Acceptance Record;
  Phase 25 checkpoint
- Recorded at: 2026-10-06
- RC image digest (T297):
  `sha256:10a35ca109ef0e93514c0d5780e1204f3417afd14c4e96252defbabc8daf58e3`
  (`artifacts/security/image-digest.txt`)

This file archives stored autonomous evidence for a release candidate. It does
**not** open production rollout, does **not** approve experiment activation, and
does **not** treat Safari.app or assistive-technology handoffs as passing
evidence.

Phase 26 gate files (`artifacts/rollout/policy-principal-gate.md`,
`catalogue-gate.md`, `ansible-sinks-gate.md`, `browser-matrix-gate.md`,
`firebase-privacy-gate.md`, `experiment-activation-gate.md`,
`early-dependency-gates-index.md`, `rc-summary.md`) are neighboring-task
authority and are not written here.

## Combined capacity evidence (T317 + T318 + T319)

The three capacity reports remain separately authoritative for their own
gates. This section is the T324 combination required by the frozen task and
by `artifacts/capacity/zero-ai-media-report.md`.

| Report | Path | Gate | Required | Measured | Verdict |
| --- | --- | --- | --- | --- | --- |
| Latency / load (T317) | `artifacts/capacity/latency-report.md` | Interactive p95 | < 2000 ms | 273.6 ms | pass |
| Latency / load (T317) | `artifacts/capacity/latency-report.md` | Terminal save p99 | < 2000 ms | 39.52 ms | pass |
| Latency / load (T317) | `artifacts/capacity/latency-report.md` | Completed sessions | 25 | 25 | pass |
| Projected monthly cost (T318) | `artifacts/capacity/cost-report.md` | Approved total | <= USD 100.00 | USD 54.00 | pass |
| Zero-AI / media (T319) | `artifacts/capacity/zero-ai-media-report.md` | Paid per-request AI/media ops | 0 | 0 | pass |
| Zero-AI / media (T319) | `artifacts/capacity/zero-ai-media-report.md` | Paid per-request AI/media cost | USD 0.00 | USD 0.00 | pass |
| Zero-AI / media (T319) | `artifacts/capacity/zero-ai-media-report.md` | Product AI/media dependency and provider config | absent | absent | pass |
| Zero-AI / media (T319) | `artifacts/capacity/zero-ai-media-report.md` | Capacity-run AI/media metric or invocation | absent | absent | pass |

Shared inputs:

- Raw k6 summary: `artifacts/capacity/k6-summary.json`
- Raw k6 SHA-256:
  `1d34e0add52712a1f7e994469db6a6c7bdaeaaf160f3a61d7dbe7330ce7bb44c`
- Cost worksheet: `deploy/cost/feature-cost-inputs.yaml`
- Cost worksheet SHA-256:
  `a032eddee34c3d669549e2ac942a637ff5b9e68f6bd640e5fe569caa25f7deb7`

**Combined autonomous capacity verdict: PASS** for SC-007 latency, the
CL-002 / FR-COST-002 USD 100/month envelope, and FR-COST-001 zero-AI/media
absence. Bounded telemetry cost is the `telemetry_sinks` line (USD 15.00) in
the T318 worksheet; production sink product selection remains a Phase 26
Ansible gate (T327).

## Linked completed artifact directories

| Directory | Source tasks | What is stored | Autonomous status |
| --- | --- | --- | --- |
| `artifacts/tests/` | T307 | Quickstart filter discovery and authoritative `--run` evidence | discovery + run completed for 23 filters |
| `artifacts/contracts/` | T308 | TypeSpec generation / consumer compatibility Phase 4 report | overall PASS |
| `artifacts/architecture/` | T309 | `architecture_` workspace evidence | passed |
| `artifacts/integration/` | T310 | Identity, eligibility, profile, operation suite logs + rollup | overall PASS |
| `artifacts/experiment/` | T311 | Screen, assignment, exposure, event, analysis, analytics-fault logs + rollup | overall PASS |
| `artifacts/web/` | T312 | Online, offline, a11y, localization suite logs + rollup | all required T312 commands exit 0 |
| `artifacts/security/` | T313; earlier T297/T304 | Rate-limit / observability / fault-injection logs; SBOM; secret-scan; image digest | T313 overall PASS; digest and scan artifacts present |
| `artifacts/privacy/` | T314 | Owner export, retention, deletion-contribution logs + rollup | overall PASS |
| `artifacts/recovery/` | T315, T316 | Backup/restore RPO/RTO and migration rollback rehearsal | both `result: pass` |
| `artifacts/capacity/` | T317, T318, T319 | Latency, cost, zero-AI/media reports and raw k6 summary | combined PASS above |
| `artifacts/browser/` | T320, T321; procedures T242–T245 | Chrome/Edge/Firefox execution records and Safari/AT procedures | Chrome/Edge/Firefox executed (cells fail); Safari/AT execution records absent |
| `artifacts/rollout/` | T322, T323; Phase 2 probes | Safari and AT **handoffs**; retained Phase 2 dependency-probe gates | Safari/AT `pending` / production gates `closed` (not a pass) |
| `artifacts/acceptance/` | T324 | This record | archives links; does not close rollout |

Index of primary files inside those directories:

- Tests: `artifacts/tests/quickstart-filter-discovery.txt`,
  `artifacts/tests/quickstart-filter-run.txt`
- Contracts: `artifacts/contracts/phase4-report.txt`
- Architecture: `artifacts/architecture/report.txt`
- Integration: `artifacts/integration/report.txt` plus per-filter logs
  (`identity_`, `eligibility_`, `profile_domain_`, `profile_postgres_`,
  `profile_concurrency_`, `operation_replay_`, `operation_resurrection_`)
- Experiment: `artifacts/experiment/report.txt` plus per-filter logs
  (`screen_document_`, `experiment_assignment_`, `exposure_timing_`,
  `onboarding_event_idempotency_`, `experiment_analysis_`,
  `analytics_delivery_fault_`)
- Web: `artifacts/web/report.txt` plus `test-a11y.log`,
  `test-e2e-onboarding-online.log`, `test-e2e-offline.log`,
  `test-localization.log`
- Security suites: `artifacts/security/report.txt` plus `rate_limit_.log`,
  `observability_.log`, `fault_injection_.log`
- Container SBOM / scan / digest: `artifacts/security/sbom/`
  (`backend-cargo.cdx.json`, `web-npm.cdx.json`,
  `application-image.cdx.json`), `artifacts/security/secret-scan/`
  (`repository.json`, `image.json`), `artifacts/security/image-digest.txt`
- Privacy: `artifacts/privacy/report.txt` plus `owner_export_.log`,
  `retention_.log`, `deletion_contribution_.log`
- Recovery: `artifacts/recovery/restore-report.md` (RPO 29s, RTO 1s,
  PostgreSQL 18.4), `artifacts/recovery/rollback-report.md` (accepted state
  preserved; writes paused before rollback)
- Capacity: combined table above
- Browser execution (autonomous, not a T328 pass):
  `artifacts/browser/chrome-edge-execution.md` (four cells `result: fail`),
  `artifacts/browser/firefox-execution.md` (two cells `result: fail`).
  Guided and script/region flows passed; `flows.compact` and
  `flows.safe_fallback` failed (`T320-DEF-COMPACT-INVALID-DOCUMENT`,
  `T320-DEF-SAFE-FALLBACK-NO-406`). No approved exceptions.
- Browser procedures (not execution evidence):
  `artifacts/browser/chrome-edge-procedure.md`,
  `artifacts/browser/firefox-procedure.md`,
  `artifacts/browser/safari-procedure.md`,
  `artifacts/browser/assistive-technology-procedure.md`
- Phase 2 retained probe gates (not reopened):
  `artifacts/rollout/sqlx-pg18-gate.md`,
  `artifacts/rollout/jsonwebtoken-gate.md`,
  `artifacts/rollout/schema-validator-gate.md`,
  `artifacts/rollout/firebase-web-sdk-gate.md`

## Unresolved external rollout gates (not passing acceptance evidence)

These two files are **operator handoffs**. They are stored so an external
campaign can later supply genuine records. They are **not** Safari evidence,
**not** assistive-technology evidence, and **not** an open production browser
matrix. Playwright WebKit, `devices["Desktop Safari"]`, axe-core / Vitest
(T239 / T312), and T320/T321 Chromium/Firefox records MUST NOT substitute.

| Gate | Handoff | Bound procedure | Genuine execution record | Status |
| --- | --- | --- | --- | --- |
| Real Safari.app latest-two-stable cells (FR-A11Y-011, CL-002) | `artifacts/rollout/safari-manual-gate.md` (T322) | `artifacts/browser/safari-procedure.md` | `artifacts/browser/safari-execution.md` **absent** | `pending`; production Safari gate **closed** |
| Windows/macOS screen-reader cells (FR-A11Y-002..005, AC-US5-002) | `artifacts/rollout/assistive-technology-manual-gate.md` (T323) | `artifacts/browser/assistive-technology-procedure.md` | `artifacts/browser/assistive-technology-execution.md` **absent** | `pending`; production AT gate **closed** |

Close conditions remain those recorded on the handoffs: validator-accepted
genuine cells against the T297 digest
(`validateSafariExecutionRecord` /
`validateAssistiveTechnologyExecutionRecord`). T328 is the later browser-matrix
gate that MUST keep production closed until those records exist. This T324
record does not open that gate.

## Quickstart Acceptance Record mapping

Archive list from `quickstart.md` Acceptance Record, mapped to stored
directories. Items marked **Phase 26** are cited for completeness and are
**not** satisfied by this task.

| Quickstart archive item | Linked evidence | T324 claim |
| --- | --- | --- |
| TypeSpec generation diff and consumer compatibility | `artifacts/contracts/phase4-report.txt` | stored; overall PASS |
| Rust, PostgreSQL, Vue, offline, accessibility, localization, browser, security, and fault-suite reports with fixture versions | `artifacts/architecture/`, `artifacts/integration/`, `artifacts/web/`, `artifacts/browser/`, `artifacts/security/` | stored; Chrome/Edge/Firefox execution records exist and fail required compact/safe-fallback flows; Safari/AT are handoffs only |
| Assignment/A/A, exposure timing, outcome, and stop-gate results | `artifacts/experiment/` | stored; overall PASS |
| Container SBOM / vulnerability / secret-scan and immutable image digest | `artifacts/security/sbom/`, `artifacts/security/secret-scan/`, `artifacts/security/image-digest.txt` | stored |
| Latency, load, projected monthly cost, and bounded telemetry | combined capacity section | stored; combined PASS |
| Latest backup-restore timing and rollback rehearsal | `artifacts/recovery/restore-report.md`, `artifacts/recovery/rollback-report.md` | stored; both pass |
| Explicit approval of Firebase token-expiry revocation window, timing-anchor threat model, operation tombstone privacy classification | Phase 26 T329 | **not** approved here |
| Actual Safari matrix | T322 handoff + future T328 | **unresolved external gate**; not passing evidence |
| Production telemetry retention/alert wiring | Phase 26 T327 | **not** approved here |
| Policy Principal Provisioning Boundary operational; public access/consent reliable | Phase 26 T325 | **not** approved here; guided onboarding is not production-ready |
| Experiment activation (confirmed-adult plus experiment/security/a11y/localization/instrumentation/protection) | Phase 26 T330 | **not** approved here; a failed experiment gate must not block ordinary guided onboarding |

## Non-claims

- This record is not `artifacts/rollout/rc-summary.md` and does not declare
  implementation-complete versus gates open/closed beyond the Phase 25
  evidence surface.
- Chrome, Edge, and Firefox execution files are autonomous evidence of
  executed cells against the RC digest. They are not a passing browser matrix.
- Safari and assistive-technology **handoffs are unresolved external rollout
  gates**, not passing acceptance evidence.
- Playwright WebKit is supporting automation only.
- No registration, consent, age, admin, catalogue-admin, or production
  policy-principal producer is claimed by this record.
- Secrets, tokens, credentials, and identity subjects are not copied here.
