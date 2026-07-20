# `lewo_tests` — integration suite package

**Feature**: `001-language-profile-onboarding`

This package hosts backend integration tests. It depends on `test_support` and the
workspace crates, plus the pinned JSON Schema validator. It contains **no** product
implementation.

## Authoritative quickstart filter registry

Filter matching is based on **Rust test-function names**, not test filenames.

Every future test function MUST begin with its applicable exact filter prefix from this
list:

| Filter prefix | Purpose |
| --- | --- |
| `contract_` | Contract and dependency-probe regressions |
| `architecture_` | Module/schema architecture invariants |
| `auth_` | JWT trust and authentication |
| `identity_` | Identity mapping and lifecycle |
| `eligibility_` | Access/consent eligibility decisions |
| `rate_limit_` | Rate-limit behavior |
| `profile_domain_` | Language-profile domain rules |
| `profile_postgres_` | Profile PostgreSQL/migration behavior |
| `profile_concurrency_` | Profile concurrency and locking |
| `operation_replay_` | Operation idempotency / replay |
| `operation_resurrection_` | Operation resurrection after compaction |
| `screen_document_` | Screen document issuance |
| `offline_sync_` | Offline synchronization |
| `analytics_delivery_fault_` | Analytics delivery faults |
| `experiment_assignment_` | Experiment assignment stickiness |
| `exposure_timing_` | Exposure timing anchors |
| `onboarding_event_idempotency_` | Onboarding event idempotency |
| `experiment_analysis_` | Experiment outcome analysis |
| `observability_` | Observability / audit signals |
| `fault_injection_` | Fault-injection scenarios |
| `owner_export_` | Owner export contributions |
| `retention_` | Retention windows |
| `deletion_contribution_` | Deletion contributions |

Phase 3 creates this registry and the verification script. **It does not claim that every
filter already discovers tests.**

## CI / acceptance sequence (after all suites exist)

Constitution XI / quickstart require the following sequence for CI and acceptance. Phase 3
creates the mechanism but does **not** claim complete filter coverage.

1. Execute `deploy/scripts/verify-quickstart-filters.sh --list`
2. Fail when any filter discovers zero tests
3. Execute `deploy/scripts/verify-quickstart-filters.sh --run`
4. Fail when any actual suite fails

Do not treat Phase 3 as a green full-registry gate. Full registry execution belongs to
later CI/acceptance tasks after every referenced suite exists.

## Retained dependency-probe regressions

Rust functions in `tests/contract_dependency_probes.rs` use the `contract_` prefix and
invoke the standalone Phase 2 probes.

Firebase web SDK regression remains the Vitest probe (not invoked from Rust):

```bash
cd web
npm ci
npm test -- --run tests/contract/firebase_token_probe.test.ts
```
