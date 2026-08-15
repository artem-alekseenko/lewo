# TA024 — Implementation Report Assembly Contract Parity & Runtime Diagnostics

**Status:** accepted (after correction pass #1).

TA014–TA023 remain **accepted**. TA024 is a control-plane/runtime correction
discovered by the first real post-TA023 T097 product campaign
(`5d651568…`). T097 itself was **not** accepted as a product task — historical
candidate/validation evidence only.

## Live incident (forensic metadata only)

| Field | Value |
|-------|-------|
| DevelopmentRun | `lewo:development:v1:lewo:5d6515683028a590fedadab03b4de980e9aab912c8d1e22a4165f933a45dbfba` |
| parent runId | `01a0066d-4490-7512-90a3-b952721c1800` |
| RunTask | `…:t097` |
| firstExecutionRunId | `01a0066d-458a-731e-a35c-be8a2c13b60c` |
| requestCorrelationId | `f7ea1665-5071-4564-812d-2a6ed36ec4db` |
| executionScopeKey | `TUZZS6U3IMIULPSJU33SMY2QGQSMTFJWDTV57UOPX66D42N3TARQ` |
| Parent state | `stage=PAUSED`, `activeTaskKey=t097`, `pauseReason=run_task_failed_retryable`, `resumeAllowed=true` |
| Terminal Activity | `validateImplementationReport` → `implementation_report_invalid` |

| Stage | Result |
|-------|--------|
| runExecutor | SUCCESS `draft_ready` |
| runValidation | SUCCESS `passed` |
| assembleImplementationReport | SUCCESS `completed` |
| validateImplementationReport | **rejected** `implementation_report_invalid` |
| prepareReviewSnapshot / runReviewer / CommitTask | **never reached** |

Assembled report (CAP `artifacts/validation`, untouched):

| Field | Value |
|------:|-------|
| byte length | 7512 |
| SHA-256 | `bc68eb40d78a3059c09359befa766c177c3bc48a914a4dd1fc954e769c29cf20` |
| ref | `ar1.2b54b8b161035801543ac0fd6a4d7b2b94e0dab5e60c530f9c834d1adb1a1775` |
| Local rejection | `deviations[0].rule_id is not a known rule ID` |
| Category | `deviations` |

**Verbatim live report JSON MUST NOT be committed as a Git fixture.** CI uses
synthetic sanitized payloads that reproduce the same closed category.

### Root cause

`assembleImplementationReport` copied untrusted executor draft
`deviations[].rule_id` values verbatim into the final `.agent` implementation
report. The live draft carried freeform narrative ids (`scope-prior-code`,
`single-task-boundary`) — the same shape encouraged by the TA022 canonical
example. Production `validateImplementationReportBytes` requires any present
`rule_id` to be a known `RV-*` policy id.

Therefore:

- TA022 production executor protocol **passed live**.
- Deterministic validation **passed live**.
- Failure is **after assembly, before reviewer**.
- This is **not** evidence that T097 product implementation is incorrect.
- TA023 reviewer protocol was **not** exercised by this run.

### Why the validator / schema were NOT weakened

- Known-rule-id cross-field check retained
- No aliases; no synthesis of trusted command / `output_ref` evidence
- Required command semantics unchanged
- Task/report identity and policy checks unchanged

Producer correction: retain draft `rule_id` only when it is a known production
policy id; omit unknown freeform ids. Description/justification remain.

## Correction pass #1 — typed cross-field diagnostic authority

Cross-field diagnostic categories MUST NOT be reconstructed from free-form
rejection message text (`startsWith` / `includes`).

| Before | After |
|--------|-------|
| `checkImplementationCrossFields` → `string` | → `ImplementationCrossFieldIssue { category, message }` |
| `implementationCategoryFromCrossFieldMessage(message)` | **deleted** |
| category from message wording | category set at each exact branch |

`validateImplementationReportBytes` and `inspectImplementationReportProtocol`
share the same typed checker. AJV categories still derive from structured
keyword/instancePath data only.

Activity decoder binding:

- `implementation_report_invalid` ± optional `protocolDiagnostic` — accepted
- stronger codes without diagnostic — accepted
- any code ≠ `implementation_report_invalid` **with** `protocolDiagnostic` — **rejected**

## Accepted invariants

1. Assembler/validator parity for completed / blocked_external / executor_blocked
2. Draft `rule_id` boundary (omit unknown freeform; schema strict)
3. Trusted ValidationGateEvidence owns final commands[] trust fields
4. Typed cross-field classification (no message→category parser)
5. AJV categories from structured keyword/instancePath only
6. Bounded `implementation-report-protocol-diagnostic/1` on Activity result
7. No second artifact read for diagnostics
8. Strong failure precedence preserved
9. Decoder binds diagnostic only to `implementation_report_invalid`
10. Replay / pre-TA024 `{ kind, code }` compatibility

## Runtime diagnostics (Activity metadata only)

```text
schemaVersion: implementation-report-protocol-diagnostic/1
protocolFailureClass: malformed_json | schema_invalid
reportByteLength, reportSha256Hex
decoderCategories: closed[]  (empty when malformed_json)
```

Closed categories: `schema_envelope`, `task_identity`, `summary`,
`initial_git_state`, `changed_files`, `requirement_mapping`, `commands`,
`generated_artifacts`, `deviations`, `blockers`, `git`, `status_invariant`,
`unknown`.

Produced in `createReportValidatorActivities.validateImplementationReport` on
`implementation_report_invalid` only. Uses already-verified report bytes from
the rejection authority — **no second artifact read**, **no new writable
capability** (bytes already live under `artifacts.validation`).

Never in Temporal payloads: raw report JSON, paths, command strings, summaries,
AJV free-form messages, prompts, secrets.

Diagnostics never downgrade `artifact_digest_mismatch`,
`review_revision_mismatch`, `orchestration_invariant_failed`,
`agent_policy_version_mismatch`, or containment/I/O failures.

## Coverage map

| Group | Rules | Tests |
|-------|-------|-------|
| A Live class (sanitized) | unknown rule_id → deviations; omit → validates | `ta024-unit` A |
| B Byte categories | malformed / commands / artifacts / mapping / status | `ta024-unit` B |
| C Activity path | scenarios 1–10 incl. assembler+validator parity | `ta024-unit` C |
| D Assembler matrix | mapping, artifacts, history, deviations, files, blocked | `ta024-unit` D |
| E Decode / replay | pre-TA024; bounded diagnostic; non-protocol+diag rejected | `ta024-unit` E |
| F Typed cross-field | every branch → category; no message mapper | `ta024-unit` F |

## Separate CLI UX issue (out of scope)

`npm --prefix agent-orchestration run development:result -- "$CHILD"` against a
`RunTaskWorkflow` id returns `DevelopmentRunResult.schemaVersion: unsupported`
because `development:result` decodes DevelopmentRun results only. Recorded as a
separate CLI type-safety issue — not bundled into TA024.

## Product / campaign invariants

| Item | Status |
|------|--------|
| TA014–TA024 | **accepted** |
| `5d651568…` campaign | preserved / paused; **do not resume** |
| `ea0563b4…` campaign | preserved / paused; do not resume |
| `aaecdefe…` campaign | preserved / paused; do not resume |
| T097 | not product-accepted / not committed |
| Next campaign | adopt **new** from post-TA024 HEAD |
