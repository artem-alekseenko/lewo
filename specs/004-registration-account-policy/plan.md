# Implementation Plan: Registration and Account Policy

Branch: `004-registration-account-policy` | Date: 2026-10-08 | [Spec](spec.md)

## Summary

Add account_policy to the modular monolith with owned PostgreSQL business state and
ordered decisions. Policy routes precede ProductUser mapping. Every protected product
request refreshes policy before identity resolution; withdrawal stays fail closed during
provisioning outages.

## Technical Context

Rust 1.97.1; SQLx 0.9.0; existing Axum/Tokio pins; PostgreSQL 18.4.
Vue/TypeScript/Firebase 12.16.0, Node 24.18.0, TypeSpec 1.14.0.
Backend/web affected; native UI out of scope. No new service/provider.
Scale ~1,000 users, 25 concurrent sessions; p95 read/p99 sync ≤2s over 5min.
Decision TTL ≤240s, clamped to beta/entitlement/document boundaries, PostgreSQL time.
No auth/evidence offline storage; operation IDs and durable exact retries.
Runtime/admin/migration roles separate. Admin URL never loaded by HTTP process.
Bounded correlated outcomes/retry/latency, no sensitive logging; existing alert thresholds.
No AI/media/charging operation; existing ≤USD100/month envelope.
Explicit migrations before future immutable non-root image, existing lifecycle checks.
Native labelled forms, focus/error announcements, existing locale/RTL conventions.

## Constitution Check

Pre-research and post-design: constitution 1.0.0.

| Principle Area | Status | Evidence |
|----------------|--------|----------|
| Domain model | PASS | data-model.md; learning concepts unaffected |
| TypeSpec | PASS | contracts/main.tsp before consumers; pinned generation/CI task |
| Backend-driven UI | PASS | server orders/classifies requirements; client owns auth interaction |
| Experiments | PASS | Unknown adult state; no activation |
| Modular architecture | PASS | ADR-0001; owned schema and public port |
| Learning core | N/A | no learning rule changes |
| AI dependency | N/A | no AI calls |
| Offline/idempotency | PASS | ADR-0001, operation IDs and durable revisions |
| Security/child safety | PASS | threat-privacy.md; isolation/rights tasks |
| Observability/cost | PASS | spec bounded telemetry and budget |
| Risk-based tests | PASS | spec test matrix, fault/role/browser tasks |
| Containers | PASS | existing non-root image; additive migration/admin, new RC required |
| Accessibility/localization | PASS | AC-US3 and native forms guidance |
| Simplicity/ADRs | PASS | ADR-0001; no additional infrastructure |

No exception proposed; production approvals remain absent.

## Project Structure

- backend/crates/account_policy/src/{domain,application,infrastructure,interface}
- backend/crates/account_policy/tests/
- backend/migrations/account_policy/5001_account_policy.sql
- backend/crates/api_runtime/src/http/routes/account_policy.rs
- backend/crates/api_runtime/src/bin/account_policy_admin.rs
- web/src/features/account/ and web/src/app/auth/
- specs/004-registration-account-policy/contracts/

Integrate runtime config/pools/composition, migration runner, architecture inventories,
CI, Containerfile and local Compose/logins. Do not edit historical SQL or execution records.

## Design and execution phases

1. Contracts/fixtures, domain and schema/roles.
2. Evidence and serialized durable provisioning, verified email boolean only.
3. HTTP and policy-before-onboarding web gate.
4. Audited admin, rights/retention and concurrency/role tests.
5. Auth recovery/linking, keyboard/localization/no-persistence tests.
6. Regression/load/fault checks, convergence and future RC handoff.

## Complexity Tracking

None; transaction/retry/digest design in ADR-0001.
