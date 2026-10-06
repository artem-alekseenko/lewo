# Browser-matrix evidence rollout gate

**Feature**: `001-language-profile-onboarding`
**Task**: T328
**Date**: 2026-10-06
**Status**: **`pending` — production browser-matrix gate `closed`**

This file records the Phase 26 browser-evidence gate for FR-A11Y-011 / CL-002 /
RISK-015. It verifies the available Chrome, Edge, and Firefox execution records
against the T297 RC digest, references the Safari and assistive-technology
manual handoffs, and keeps the production gate **closed**.

It is **not** a browser-matrix pass, **not** an open production gate, and
**not** a substitute for genuine Safari.app or assistive-technology execution
records.

Playwright WebKit (`web/playwright.config.ts` project `webkit`, including
`devices["Desktop Safari"]`) is supporting automation only (T241, research.md
§14) and **MUST NOT** be treated as Safari.app. Procedures, operator handoffs,
unfilled `_unexecuted_` templates, and other placeholders are **not** passing
evidence.

## Gate status

| Field | Value |
|-------|--------|
| Gate-record status | `pending` |
| Production browser-matrix gate | **`closed`** |
| Chrome / Edge latest-two-major record | present; digest matches T297; validator accepts a well-formed **fail** record |
| Firefox latest-two-major record | present; digest matches T297; validator accepts a well-formed **fail** record |
| Genuine `artifacts/browser/safari-execution.md` | **absent** (T322 handoff only) |
| Genuine `artifacts/browser/assistive-technology-execution.md` | **absent** (T323 handoff only) |
| Playwright WebKit | supporting-automation-only; **not** a Safari cell |
| Allowed close-as-passed condition | Genuine validator-accepted execution records exist for Chrome, Edge, Firefox, Safari.app, and the four recorded Windows/macOS screen-reader cells, each bound to the T297 digest, with every required cell `result: pass`. Procedures, T322/T323 handoffs, placeholders, Playwright WebKit, axe-core, and T241 supporting projects **MUST NOT** satisfy this condition |

Status remains `pending` and this production gate remains `closed` until that
close condition is met. Schema-valid fail records, pending handoffs, and
missing execution files are evidence that the gate stays closed; they are not
a pass.

```json
{
  "schema_version": "browser-matrix-gate/1",
  "task": "T328",
  "handoff_status": "pending",
  "production_gate": "closed",
  "webkit_substitute": false,
  "playwright_webkit_role": "supporting-automation-only",
  "axe_core_substitute": false,
  "procedures_are_passing_evidence": false,
  "handoffs_are_passing_evidence": false,
  "placeholders_are_passing_evidence": false,
  "rc_image_digest_ref": "artifacts/security/image-digest.txt",
  "rc_image_digest": "sha256:10a35ca109ef0e93514c0d5780e1204f3417afd14c4e96252defbabc8daf58e3",
  "acceptance_record_ref": "artifacts/acceptance/record.md",
  "chrome_edge": {
    "execution_record_ref": "artifacts/browser/chrome-edge-execution.md",
    "procedure_ref": "artifacts/browser/chrome-edge-procedure.md",
    "validator": "web/chrome-edge-execution-record.ts#validateChromeEdgeExecutionRecord",
    "record_present": true,
    "digest_match": true,
    "validator_accepted": true,
    "cell_results": "fail",
    "passing_evidence": false
  },
  "firefox": {
    "execution_record_ref": "artifacts/browser/firefox-execution.md",
    "procedure_ref": "artifacts/browser/firefox-procedure.md",
    "validator": "web/firefox-execution-record.ts#validateFirefoxExecutionRecord",
    "record_present": true,
    "digest_match": true,
    "validator_accepted": true,
    "cell_results": "fail",
    "passing_evidence": false
  },
  "safari": {
    "handoff_ref": "artifacts/rollout/safari-manual-gate.md",
    "procedure_ref": "artifacts/browser/safari-procedure.md",
    "execution_record_ref": "artifacts/browser/safari-execution.md",
    "validator": "web/safari-execution-record.ts#validateSafariExecutionRecord",
    "record_present": false,
    "handoff_status": "pending",
    "passing_evidence": false
  },
  "assistive_technology": {
    "handoff_ref": "artifacts/rollout/assistive-technology-manual-gate.md",
    "procedure_ref": "artifacts/browser/assistive-technology-procedure.md",
    "execution_record_ref": "artifacts/browser/assistive-technology-execution.md",
    "validator": "web/assistive-technology-execution-record.ts#validateAssistiveTechnologyExecutionRecord",
    "record_present": false,
    "handoff_status": "pending",
    "passing_evidence": false
  }
}
```

## Bound RC digest (T297)

| Source | Digest |
|--------|--------|
| `artifacts/security/image-digest.txt` | `sha256:10a35ca109ef0e93514c0d5780e1204f3417afd14c4e96252defbabc8daf58e3` |

Every execution-record `rc_image_digest` (top-level and per cell) that this
gate may later accept MUST equal that T297 value. Host-local T222
`cargo run -p api_runtime --bin guided_server` and Vite `:5173` are **not**
the RC stack.

## Chrome and Edge latest-two-major (T320) — verified, not a pass

T328 re-checked `artifacts/browser/chrome-edge-execution.md` against
`artifacts/browser/chrome-edge-procedure.md` with
`validateChromeEdgeExecutionRecord`. The filled record is schema-valid. The
top-level digest and all four cell digests equal the T297 digest above.

| product | major_slot | browser_version | result | digest match |
|---------|------------|-----------------|--------|--------------|
| chrome | current-stable | 154.0.8037.97 | fail | yes |
| chrome | previous-stable | 153.0.8010.52 | fail | yes |
| edge | current-stable | 154.0.4258.62 | fail | yes |
| edge | previous-stable | 153.0.4234.48 | fail | yes |

Guided and script/region flows passed. `flows.compact` and
`flows.safe_fallback` failed on every cell
(`T320-DEF-COMPACT-INVALID-DOCUMENT`, `T320-DEF-SAFE-FALLBACK-NO-406`). No
approved exceptions. Validator acceptance of a well-formed **fail** record is
not a T328 pass.

## Firefox latest-two-major (T321) — verified, not a pass

T328 re-checked `artifacts/browser/firefox-execution.md` against
`artifacts/browser/firefox-procedure.md` with
`validateFirefoxExecutionRecord`. The filled record is schema-valid. The
top-level digest and both cell digests equal the T297 digest above.

| product | major_slot | browser_version | result | digest match |
|---------|------------|-----------------|--------|--------------|
| firefox | current-stable | 157.0.1 | fail | yes |
| firefox | previous-stable | 156.0.1 | fail | yes |

Guided and script/region flows passed. `flows.compact` and
`flows.safe_fallback` failed on both cells (same defect ids as T320). No
approved exceptions. Validator acceptance of a well-formed **fail** record is
not a T328 pass.

## Safari and assistive-technology manual handoffs (T322 / T323)

These files are operator handoffs archived by T324 as unresolved external
rollout gates. T328 references them and **MUST NOT** treat them as passing
evidence.

| Gate | Handoff | Bound procedure | Genuine execution record | Validator | Status |
|------|---------|-----------------|--------------------------|-----------|--------|
| Real Safari.app latest-two-stable cells (FR-A11Y-011, CL-002, research.md §14) | `artifacts/rollout/safari-manual-gate.md` | `artifacts/browser/safari-procedure.md` | `artifacts/browser/safari-execution.md` **absent** | `validateSafariExecutionRecord` | `pending`; production Safari gate **closed** |
| Windows/macOS screen-reader cells (FR-A11Y-002..005, AC-US5-002, `quickstart.md` §9) | `artifacts/rollout/assistive-technology-manual-gate.md` | `artifacts/browser/assistive-technology-procedure.md` | `artifacts/browser/assistive-technology-execution.md` **absent** | `validateAssistiveTechnologyExecutionRecord` | `pending`; production AT gate **closed** |

Close conditions remain those recorded on the handoffs: an external operator
fills genuine cells against the T297 digest and the named validator accepts
the record **and** every required cell is `result: pass`. This T328 gate
stays closed until that happens **and** the Chrome, Edge, and Firefox cells
above are also `result: pass`.

T328 did **not** execute or synthesize Safari.app or assistive-technology
evidence. This host is not real macOS Safari.app and does not provide an
interactive NVDA, Narrator, or VoiceOver session.

## What MUST NOT count as passing evidence

The following **MUST NOT** open this production gate and **MUST NOT** be
recorded as a browser-matrix pass:

- Procedure templates (`artifacts/browser/chrome-edge-procedure.md`,
  `firefox-procedure.md`, `safari-procedure.md`,
  `assistive-technology-procedure.md`), including JSON Schema fences and
  `_unexecuted_` placeholders
- Operator handoffs (`safari-manual-gate.md`,
  `assistive-technology-manual-gate.md`) while their execution records are
  absent or unvalidated
- Unfilled or placeholder version strings (`_unexecuted_`, `generic`,
  `placeholder`)
- Playwright WebKit, `devices["Desktop Safari"]`, Playwright bundled
  Chromium/Firefox, or T241 supporting-automation projects
- T239 / T312 axe-core / Vitest output
- T222 `guided_server` e2e journeys
- Schema-valid Chrome, Edge, or Firefox records whose required cells are
  `result: fail`

## Playwright WebKit supporting-only

T241 configures Playwright projects `chromium`, `firefox`, and `webkit` with
`metadata.evidenceRole: supporting-automation-only`. Research.md §14 requires
real Safari.app on macOS or an approved provider before browser-support
sign-off. WebKit is supporting, not substitutive, evidence.

## Bound prior evidence

| Binding | Path / identity |
|---------|-----------------|
| FR-A11Y-011 / CL-002 / RISK-015 | `specs/001-language-profile-onboarding/spec.md` |
| Safari environment gate | `specs/001-language-profile-onboarding/research.md` §14 |
| T320 Chrome/Edge execution | `artifacts/browser/chrome-edge-execution.md` |
| T321 Firefox execution | `artifacts/browser/firefox-execution.md` |
| T322 Safari handoff | `artifacts/rollout/safari-manual-gate.md` |
| T323 AT handoff | `artifacts/rollout/assistive-technology-manual-gate.md` |
| T324 acceptance record | `artifacts/acceptance/record.md` (Safari/AT listed as unresolved external gates, not a pass) |
| T241 supporting Playwright | `web/playwright.config.ts` |

## Non-claims

- T328 did **not** re-execute Chrome, Edge, or Firefox cells and did **not**
  fix `T320-DEF-COMPACT-INVALID-DOCUMENT` or `T320-DEF-SAFE-FALLBACK-NO-406`.
- T328 did **not** create Safari or assistive-technology execution records.
- This file is **not** passing evidence that FR-A11Y-011 browser acceptance is
  complete.
- Neighboring T325 policy-principal, T326 catalogue, T327 Ansible sinks, T329
  Firebase privacy, T330 experiment activation, T331 early-dependency index,
  and T332 RC summary are out of scope.
- Secrets, tokens, credentials, issuer/subject values, and environment dumps
  are not recorded here.
