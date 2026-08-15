# TA023 — Reviewer Result Contract Parity & Runtime Protocol Diagnostics

**Status:** accepted (after correction pass #1 and correction pass #2).

TA014–TA022 remain **accepted**. TA023 is a post-acceptance correction discovered
by the next real T097 product campaign after TA022. T097 itself was **not**
accepted as a product task — historical candidate/reviewer evidence only.

## Live incident (forensic metadata only)

| Field | Value |
|-------|-------|
| DevelopmentRun | `lewo:development:v1:lewo:ea0563b411868076…` |
| RunTask | `…:t097` |
| firstExecutionRunId | `01a00608-cdfd-7a53-a6b4-da4fb2f1d512` |
| executionScopeKey | `IFNWG6YGDOHRYFGEBY7WUTOR5HGFF3XLFXA2JH4KALLMOVK6W42A` |
| Terminal | `workflowFailureCode=review_result_invalid` |
| Implementation rejection? | **No** — both renders returned `accepted` / empty findings |

Raw CAP outputs remain host-local only (see
`test/fixtures/ta023-live-review/FORENSICS.md`). **Verbatim production reviewer
JSON MUST NOT be committed as Git fixtures.** CI uses synthetic sanitized
malformed payloads that reproduce the same closed categories.

| Render | Bytes | SHA-256 | Categories |
|--------|------:|---------|------------|
| 0 | 1290 | `c5fa20fd…34623bed` | `commands_reviewed`, `residual_risks`, `verdict_invariant` |
| 1 | 2032 | `e60794d7…c8227fe` | `commands_reviewed`, `residual_risks`, `verdict_invariant` |

### Root cause

Production prompt listed nested arrays without authoritative shapes / populated
examples → model invented `basis` / `source` / `reported_passed` / string risks.
Strict schema correctly rejected both. Same class as TA022: **prompt ≠ validator**.

### Why the validator was NOT weakened

- `reported_passed`, `source`, `basis`, string residual risks remain invalid
- `additionalProperties: false` retained
- No synthesis of missing fields; review render budget remains **2**

## Correction pass #2 (capability + classification)

| Area | Requirement |
|------|-------------|
| Capability isolation | `reviewer-attempts` restored owner-only (reviewer). Diagnostics use dedicated `reviewer-protocol-diagnostics` (report-validator owned). |
| Context-aware class | Branch-exact `reviewProtocol` on `ReportValidationRejection` for trusted-context invariants (`policy_version`, `verdict_invariant`, …) — never message parsing |
| No integrity downgrade | Activity uses already-verified bytes from the rejection; never catch-all re-read → null / `review_result_invalid` |
| Activity wiring | Real `createReportValidatorActivities` proofs for render 0/1, policy/verdict, digest mismatch, persistence conflict |
| Backup / retention | New durable capability in `STORAGE_CAPABILITY_IDS` / ansible / production fixtures / run-scope retention |
| Replay | Pre-TA023 `{ kind, code }` rejected results still decode; diagnostic optional |

## Coverage map

| Group | Rules | Tests |
|-------|-------|-------|
| A Producer / verdict examples | accepted + changes_required + blocked validate; T097/T098 prompt extract; no contamination | `ta023-unit` A |
| B Strict schema | basis/source/reported_passed/string risks; synthetic r0/r1 categories (hashes ≠ live) | `ta023-unit` B |
| C Runtime diagnostics | budget 2; attempt ids; malformed_json / schema_invalid; task_identity / policy_version; old decode | `ta023-unit` C |
| D Durability / security | idempotent; conflict; corrupt; absence; symlink leaf/parent; permission; survive cleanup | `ta023-unit` D |
| E Instruction parity | protocol section embedded in `buildReviewerInstruction` | `ta023-unit` E |
| F Capability isolation | diagnostic root; no reviewer-attempts; systemd/ansible owner-only restored | `ta023-unit` F + `ta013-*` |
| G Context classification | policy_version / verdict_invariant / malformed_json binding | `ta023-unit` G |
| H Real Activity path | render 0/1; malformed JSON; policy; verdict; digest; read fail; persist conflict; survive cleanup | `ta023-unit` H |
| I Workflow / replay | retry admission ignores diagnostic; pre-TA023 decode; budget 2 | `ta023-unit` I + `test:replay` / ta011 pipeline |
| J No downgrade | rejection carries bytes; blocked+accepted authority | `ta023-unit` J |
| Replay | old Event Histories green | `test:replay` |

## Diagnostic contract

```text
schemaVersion: reviewer-render-protocol-diagnostic/1
logicalReviewAttempt, renderAttempt
protocolFailureClass: malformed_json | schema_invalid
reviewByteLength, reviewSha256Hex
decoderCategories: closed[]  (empty when malformed_json)
```

Produced in `createReportValidatorActivities.validateReviewResult` on
`review_result_invalid` (Activity boundary — not Workflow). Persisted under
`reviewer-protocol-diagnostics/.../reviewer-render-diagnostics/v1-{logical}-{render}.json`.

Runtime classification combines:
- raw schema inspection (`inspectReviewResultProtocol`)
- exact trusted-context rejection classification from the validation branch

Never persisted / never in Temporal payloads: raw review JSON, summaries,
findings, prompts, stdout/stderr, secrets, AJV free-form strings,
`firstRejectionMessage`.

Diagnostics never downgrade `artifact_digest_mismatch`, containment / I/O, or
other orchestration boundary failures into `review_result_invalid`.

## Product / campaign invariants

| Item | Status |
|------|--------|
| TA014–TA023 | accepted |
| Review render budget | 2 (unchanged) |
| `ea0563b4…` campaign | preserved / paused; do not resume |
| `aaecdefe…` campaign | preserved / paused; do not resume |
| T097 | not product-accepted / not committed (historical evidence only) |
| Next campaign | adopt from post-TA023 HEAD |
