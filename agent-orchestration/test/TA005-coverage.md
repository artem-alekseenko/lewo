# TA005 coverage / deferred ownership matrix

Sequencing clarification only. Requirements in `specs/002-agent-orchestration/`
remain normative (FR/AC/FM identifiers and outcomes unchanged).

**TA005 owns** the integration/replay foundation, the replay deployment gate, and
executable coverage for the current TA004 SUT. Acceptance scenarios whose
production SUT belongs to TA006/TA007/TA010 (or future `authorizeRerun`) remain
normative and MUST become executable gates when that owning production phase
lands. TA005 does not fake those tests.

This table maps original TA005 plan bullets to what is executable against the
current TA004 production SUT versus a later owner.

| Original TA005 scenario | Status in TA005 | Notes / production owner |
|-------------------------|-----------------|---------------------------|
| Same-key / same `canonicalInputDigest` reuse | **executable in TA005** | `evaluateLocalIdempotencyCacheHit` unit tests |
| Same-key / different `canonicalInputDigest` → `orchestration_invariant_failed` (never digest) | **executable in TA005** | unit tests |
| Cross-scope `ExecutionScopeKey` isolation vectors | **executable in TA005** | derivation + guard unit tests; integration scope observation |
| Multi-failure precedence matrix (digest > revision > invariant) | **executable in TA005** | classifier unit tests; auth digest → digest code |
| Policy-version replay for supported `1.0.0` | **executable in TA005** | committed cancel histories + `test:replay` |
| Unknown Agent/Orchestration policy rejected before start | **executable in TA005** | existing TA004 unit tests retained |
| Task-queue isolation (exact distinct names) | **executable in TA005** | unit tests on `TASK_QUEUES` / builder |
| Orchestration Worker Workflow-only (no fake Activities) | **executable in TA005** | builder assertion + integration Worker |
| Stub `RunTaskWorkflow` start / query / cancel against Temporal | **executable in TA005** | `test:integration` |
| Ordinary start conflict + closed reuse rejection | **executable in TA005** | unit constants + integration against test server |
| Committed history replay nondeterminism gate | **executable in TA005** | `test:replay` + fixtures |
| Wrong-scope implementation candidate semantic rejection | **executable in TA006** | `validateImplementationReport` unit gates (AC-ORCH-159–161); see `TA006-coverage.md` |
| Different-but-valid evidence-set pre-model rejection | deferred → **TA010** (trusted reviewer wrapper) | needs production evidence equality checks |
| Authorization canonicalization replay | **executable in TA007** | see `TA007-coverage.md` |
| Review artifact TOCTOU byte verification | **executable in TA006** (core) / later TA010 wiring | `validateReviewResult` re-reads `candidate.review` bytes; Activity wiring remains later |
| Full validate-review idempotency | deferred → **TA006** foundations / **TA010** wiring | validation core exists; reviewer Activity remains later |
| Authorized-rerun idempotency isolation | **TA014** — see `TA014-coverage.md` | ordinary start must remain non-rerun; run-local store exists in TA007 |
| Changed-evidence idempotency | **executable in TA007** (key identity) / **TA010** (Activity) | reviewer key builders + EvidenceSetDigest; `runReviewer` remains TA010 |

`authorizeRerun` is implemented in TA014 (`TA014-coverage.md`). ReadyForCommit pipeline
and Codex/model integration are
**not** implemented in TA005. TA007 lands ArtifactStore / workspace Activities /
snapshot authorization (see `TA007-coverage.md`).
