# TA022 — Executor Outcome Contract Parity & Render Diagnostics

**Status:** accepted (after correction pass #1 and correction pass #2).

TA014–TA022 are **accepted**. TA022 is a post-acceptance correction discovered
by the first real product campaign for T097; human acceptance required both
correction passes before the first implementation was accepted.

## Live incident (acceptance evidence)

| Field | Value |
|-------|-------|
| Campaign workflowId | `lewo:development:v1:lewo:aaecdefe1d6430ded655b541dca53c1f2fc5c70b0ab206665cac2d6179480cfd` |
| T097 child workflowId | `lewo:development-task:v1:lewo:aaecdefe…:t097` |
| firstExecutionRunId | `01a0050b-8f1e-78ce-98cf-f178fe1d2e39` |
| loadTaskContext / prepareWorkspace | succeeded |
| Executor render 0 | ~15 min → `render_invalid` |
| Executor render 1 | ~8 min → `render_invalid` |
| RunTask terminal | `outcome=failed`, `workflowFailureCode=execution_draft_invalid` |
| DevelopmentRun pause | `pauseReason=run_task_failed_retryable`, `resumeAllowed=true` |
| Commit created | no |
| Product target ref | remains `976e994…` |
| Old campaign/history | **preserved** (must not be resumed after main advances) |

### Root cause

Production executor prompt and strict decoder were not contract-identical.

The prompt showed empty arrays (`requirementMapping: []`, `deviations: []`) and
said the model MAY populate them, without specifying exact element schemas.

Real Codex therefore emitted string shorthand, e.g.:

```json
"requirementMapping": [
  "T097 migration and ADR-0007 fail-fast policy: ..."
]
```

The strict decoder requires structured objects (`requirement_ref`, `satisfaction`,
`evidence`, `required`; deviations: `description`, `justification`, optional
`rule_id`). Syntactically valid JSON was rejected by `decodeAgentOutcome` and
mapped by `readAgentOutcomeResult` to `protocol_invalid` → `render_invalid`.

Both renders successfully wrote outcome files and finished `draft_ready` from
the model's perspective (including broad tests). The model's jq check only
verified top-level fields / command status consistency — not the authoritative
nested decoder.

### Why the decoder was NOT weakened

The structured schema is intentional untrusted descriptive material with closed
enums and exact keys. Accepting arbitrary strings would silently degrade report
assembly quality and hide future contract drift. TA022 makes the **prompt** match
the decoder, not the reverse.

## Correction pass #1 — production example invariants

Human review found blocking defects in the first TA022 populated protocol example.
This pass keeps the contract-parity approach and tightens the **actual production
prompt** example:

| Invariant | Rule |
|-----------|------|
| Task isolation | Populated example is built from the assigned `taskKey`; a `t098` prompt must not embed `T097` / foreign ADR / migration product text |
| Executor/correction parity | Same `(taskKey, outcomeLeaf)` → byte-identical canonical protocol section |
| generatedArtifacts | Generator-produced synthetic path only (`generated/example.json` + real-looking generator command); never `generator_command: "manual"` or a hand-authored migration |
| Mandatory gates | `git diff --check` in the draft_ready example is `passed` / exit 0; `not_run` is shown only on an explicitly OPTIONAL synthetic command |
| Actual-prompt decode | Extract the JSON example from `buildExecutorInstruction` / `buildCorrectionInstruction` and assert `decodeAgentOutcome` accepts it (not only the standalone builder) |
| Diagnostic durability | Same leaf + same bytes → idempotent reuse via `atomicPublishBytes`; conflict / corrupt → fail closed; no silent last-writer-wins |

## Correction pass #2 — absence vs corruption + command neutrality

| Invariant | Rule |
|-----------|------|
| Absent leaf | Genuinely missing diagnostic → `null` only |
| Unsafe path | Containment / symlink / path-integrity failure from safe-path lookup → fail closed (never collapsed to absent) |
| Unexpected I/O | Permission / TOCTOU / non-ENOENT read failure after presence proof → fail closed (not absent) |
| Corrupt leaf | Invalid JSON/shape → fail closed |
| Command neutrality | Canonical example commands other than repository-global policy examples (`git diff --check`) are synthetic (`example-*`); no `npm --prefix agent-orchestration …` or other unrelated subsystem commands |

**Accepted** after correction passes #1 and #2. The first implementation was
not accepted as-is.

## Coverage

| ID | Rule | Enforcement |
|----|------|-------------|
| A1 | Populated prompt-conforming outcome decodes | `ta022-unit` A |
| A2 | Production instruction embeds shared protocol + example | `ta022-unit` A |
| A3 | Correction shares identical protocol description | `ta022-unit` A |
| A4 | t098 executor/correction examples have no T097 contamination | `ta022-unit` A |
| A5 | Actual extracted production examples for t097+t098 decode | `ta022-unit` A |
| A6 | Policy-valid generatedArtifacts + git diff / not_run semantics | `ta022-unit` A |
| B1 | Live incident: string `requirementMapping` rejected | `ta022-unit` B |
| B2 | String `deviations` rejected | `ta022-unit` B |
| C1 | Pre-TA022 `{ kind: "render_invalid" }` still decodes | `ta022-unit` C + replay corpus |
| C2 | Bounded `protocolDiagnostic` on Activity result | `ta022-unit` C |
| C3 | Closed failure classes only | `outcome_missing` / `malformed_json` / `schema_invalid` |
| C4 | Durable diagnostic survives leaf cleanup | `ta022-unit` C |
| C5 | No raw outcome / secrets persisted | `ta022-unit` C |
| C6 | Security failures remain fail-closed (symlink/escape/oversize/foreign leaf) | existing TA008 invariants unchanged |
| D1 | Identical diagnostic persist twice is idempotent | `ta022-unit` D |
| D2 | Conflicting diagnostic same leaf fails closed | `ta022-unit` D |
| D3 | Corrupt durable diagnostic fails closed | `ta022-unit` D |
| D4 | Crash window: claim blocks re-spawn; same-value persist safe | `ta022-unit` D |
| E1 | Absent diagnostic → null | `ta022-unit` E A1 |
| E2 | Valid diagnostic reads | `ta022-unit` E A2 |
| E3 | Leaf symlink escape → fail closed (not null) | `ta022-unit` E A3 |
| E4 | Parent path symlink escape → fail closed | `ta022-unit` E A4 |
| E5 | Corrupt JSON/shape → fail closed | `ta022-unit` E A5 |
| E6 | Permission / unexpected I/O → fail closed (not absent) | `ta022-unit` E A6 |
| E7 | No unrelated orchestration commands in t097/t098 prompts | `ta022-unit` A |

## Shared contract authority

| Item | Value |
|------|-------|
| Module | `src/executor/outcome-protocol.ts` |
| Builder | `buildExecutorOutcomeProtocolDescription(outcomeLeaf, taskKey)` |
| Canonical example | `buildCanonicalDraftReadyOutcomeExample(taskKey)` |
| Consumers | `buildExecutorInstruction` → also used by `buildCorrectionInstruction` |
| Decoder authority | unchanged `decodeAgentOutcome` / `decodeExecutorDraftReportContent` |

There is one nested-schema description. Empty `[]` placeholders alone are no
longer the model's only guidance; the instruction includes exact field shapes,
enums, requiredness, explicit “string shorthand is INVALID” rules, and one
complete non-empty `draft_ready` example accepted by the decoder — always
referring to the currently assigned taskKey.

## Render diagnostic security bounds

| Persisted | Not persisted |
|-----------|---------------|
| `logicalImplementationAttempt`, `renderAttempt` | Raw outcome JSON |
| `protocolFailureClass` (closed enum) | stdout / stderr |
| `outcomeByteLength` when safely known | Credentials / secrets |
| `outcomeSha256Hex` when safely known | Prompt text |
| `decoderCategory` (closed enum, optional) | Unbounded DecodeError messages |
| | Repository contents |

Durable path (under executor-attempts capability root):

`runs/<ExecutionScopeKey>/executor-render-diagnostics/v1-<logical>-<render>.json`

Activity result may carry the same bounded `protocolDiagnostic` (replay-safe:
old plain `{ kind: "render_invalid" }` remains valid).

### Durability / crash reasoning

Production order: `claimPhysicalAttempt` → spawn → `persistExecutorRenderProtocolDiagnostic`
→ Activity idempotency commit.

- Persist uses `atomicPublishBytes` (same bytes → reuse; different bytes → fail closed).
- After a successful spawn, a crash before idempotency commit leaves the physical
  claim held; retry refuses duplicate spawn and therefore does not re-enter persist
  with a conflicting write.
- Combined: same identity + same diagnostic is retry-safe; conflict and corruption
  fail closed; silent last-writer-wins is forbidden.

### Absence vs corruption / path integrity (correction pass #2)

`readExecutorRenderProtocolDiagnostic` uses `lookupContainedPath`:

| Condition | Result |
|-----------|--------|
| Leaf never created / true ENOENT absence | `null` |
| Leaf symlink or ancestor symlink escapes storage root | `orchestration_invariant_failed` |
| Corrupt JSON / invalid diagnostic shape | `orchestration_invariant_failed` |
| Permission / unexpected I/O after presence proof | `orchestration_invariant_failed` |

Unsafe storage must never be reported as “diagnostic absent”.

## Replay compatibility

- Old Event History values `{ kind: "render_invalid" }` continue to decode.
- Full existing replay corpus must remain green.
- No regeneration of historical fixtures required for TA022.
- Frozen old Temporal campaign history must not be reset or deleted.

## Product / campaign invariants (unchanged by TA022)

| Check | Expected |
|-------|----------|
| TA014–TA022 | accepted |
| T097 product task | not accepted / not committed |
| Old `aaecdefe…` campaign | remains paused/preserved |
| Next product campaign | adopt a **NEW** campaign from the post-TA022 HEAD |
| Resume old campaign after main advances | **forbidden** |

## Operator note

`development:query` positional-vs-`--workflow-id` inconsistency is **out of
scope** for TA022 (separate follow-up). Do not mix that UX fix into this task.
