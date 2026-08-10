# TA006 coverage notes

TA006 lands the runtime report-validation foundation and converts selected
TA005-deferred gates into executable unit/CLI tests against the production
validation core (not a second CLI implementation).

## Executable in TA006

| Scenario | Coverage |
|----------|----------|
| Wrong-scope implementation candidate semantic rejection (AC-ORCH-159–161) | `validate-implementation-report.test.ts` |
| Review artifact TOCTOU / byte verification (AC-ORCH-131) | `validate-review-result.test.ts` |
| Exact implementation binding equality (AC-ORCH-132–133) | `validate-review-result.test.ts` |
| ReviewerEvidenceSet canonicalization / digest identity (AC-ORCH-147–148) | `reviewer-evidence-set.test.ts` |
| ArtifactBinding byte re-hash for applicable impl bindings | `validate-implementation-report.test.ts` |
| Trusted candidate observed SemVer `policyVersion` mismatch via decode→validate (not raw JSON; not typed mutate) | `validate-implementation-report.test.ts`, `report-validate-cli.test.ts` |
| Snapshot provenance / TreeRevision classification matrix | `validate-review-result.test.ts` |
| Blocked implementation + accepted review (AC-ORCH-058) | `validate-review-result.test.ts` |
| Runtime ↔ `verify-agent-policies.py` semantic parity (same mutated JSON to Python helpers + TS) | `report-verifier-parity.test.ts` |
| Unknown `deviations[]` / `residual_risks[]` `rule_id` parity | `report-verifier-parity.test.ts` |
| `.agent` authority path realpath/symlink confinement | `authority-path.test.ts` |
| Reader errors not rewritten as digest mismatch | `validate-implementation-report.test.ts` |
| Local `report:validate` CLI adapter (mapping escape / symlink / missing ref / duplicate / conflict) | `report-validate-cli.test.ts` |

## Still deferred / owned elsewhere

| Scenario | Owner |
|----------|-------|
| Different-but-valid evidence-set pre-model rejection | TA010 |
| Authorization canonicalization / SnapshotObject byte verify | **TA007** (`TA007-coverage.md`) |
| Full validate-review idempotency | TA006 foundations + TA010 wiring |
| Source/implementation/review/result externalBlockCodes equality | TA010 |
| ValidatedBlockedReview.externalBlockCodes from `.agent` categories | normative gap (no mapping); fail-closed in TA006 |
| ArtifactStore / workspace / snapshot persistence | **TA007** (`TA007-coverage.md`) |
| `runReviewer` model invocation | TA010 |
| Correction / ReadyForCommit / `authorizeRerun` | ReadyForCommit later; authorizeRerun → **TA014** |

See also `test/TA005-coverage.md` for the original deferred matrix updates.
