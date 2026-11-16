# Tasks: verification contracts

Feature 007 is an explicitly authorized change to the Temporal orchestrator.
Read specs/007-verification-contracts/spec.md, AGENTS.md and the existing
orchestrator task authority, validation, continuation and replay designs. Do not
reopen old feature tasks, alter historical execution records, or deploy/push.
The feature 006 T003 paused snapshot must remain recoverable. This plan uses a
single phase; keep every result independently reviewed and tested.

## Phase 1: Reliable verification authority

- [x] T001 Design the versioned verification contract, trusted catalog authority, all-task preflight, safe amendments and unchanged-review loop detection in specs/007-verification-contracts/design.md. Trace current T003 failure and compatibility with frozen campaigns; identify safety invariants and executable test cases. (depends: none)
- [ ] T002 Implement strict versioned structured task verification contracts and deterministic immutable catalog binding, including safe bounded Cargo and web/contract/browser check identities; reject arbitrary shell, untrusted authority and unsafe parameters. Add decoding, adversarial and backward-compatibility tests. Prior unaccepted work is in specs/007-verification-contracts/t002-unaccepted-recovery.patch.b64; decode, inspect, and apply it, then independently verify and fix it. It is not accepted evidence. (validation: ao-test-unit) (depends: T001)
- [ ] T003 Implement all-task admission preflight for explicit required evidence and catalog capability, including missing/unsupported checks and web toolchains, failing before model execution with actionable diagnostics; add unit and integration tests. (depends: T002)
- [ ] T004 Implement snapshot-bound independent validation evidence with exact contract, environment and command identity and explicit nonzero test-discovery proof for applicable test types; ensure executor self-report and untrusted scripts cannot become authority. Add tampering, zero-test, toolchain and legacy replay tests. (depends: T003)
- [ ] T005 Implement typed missing-check requests and a safe versioned amendment path or explicit actionable operator pause, with catalog-only authorization, retained continuation and fresh evidence binding. Test malicious requests, replay and crash recovery. (depends: T004)
- [ ] T006 Implement bounded detection and diagnosis of repeated blocking findings with unchanged snapshot/evidence, preserving genuine code or evidence progress and current Temporal history replay; test continuation and no unnecessary model loops. (depends: T005)
- [ ] T007 Exercise end-to-end the feature 006 T003-like web-plus-Rust scenario, independent validation, reviewer evidence, missing-check pause/amendment and loop breaker, plus orchestrator unit, integration and Temporal replay gates. Record real commands and results in specs/007-verification-contracts/validation.md. (depends: T006)
- [ ] T008 Document operator migration from paused feature 006, model confirmation, safe preservation and re-validation of its T003 snapshot, catalog administration and rollout limits; leave existing production/deployment gates closed. (depends: T007)
