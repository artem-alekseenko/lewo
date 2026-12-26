# Implementation Plan: Three Fixes after the Current State Baseline

**Branch**: `032-baseline-gap-fixes` | **Date**: 2026-12-26 | **Spec**: [spec.md](spec.md)

## Design

**Confirmed meaning.** The event is a third type of the existing outbox, consumed by the existing worker. The consumer comes first (T001, T002), the
producer second (T003), so no accepted state writes an event that nobody reads. The delivery order of created and confirmed events does not
matter: adding a reference is idempotent. Only a deleted event has to wait for both.
*Rejected*: sending the created event again with all meanings, which gives one event name two meanings.

**Queue after sign-out.** The queue storage gets one operation, "keep only this account or none". `AccountGate` knows whether the person asked to
sign out and tells `App`, which calls the vocabulary feature. The two features stay unaware of each other. `VocabularyGate` calls the same
operation with its account when it opens. A replay that ends after the purge must not write a record again.
*Rejected*: purging when the vocabulary view closes, because a lost connection to the sign-in service would then delete unsent words.

**Content policy.** ajv can write its checks as source code at build time. A Vite plugin offers them as a virtual module for the 19 schemas that
the client reads, from the same registration code that the tests use. A trial build gave 76 KB gzip of checks, which replace the ajv compiler
and all schema files in the bundle. The header is set in the static asset service from the configured Firebase project.
*Rejected*: `unsafe-eval`, which gives up the main protection; generated files in the repository, which can go out of date.

## Constitution Check

| Principle area | Status |
|---|---|
| Domain model, storage first | PASS: the reference rule of ADR 0003 is now kept; no new concept |
| Contracts | PASS: no wire change; the same schemas are checked |
| Modular architecture | PASS: `learning` and `knowledge` still meet only in the outbox and the worker |
| Offline and idempotency | PASS: operation identifiers and replay do not change; loss is limited to the case in the spec |
| Security and privacy | PASS: less data on the device, a policy in the browser, no user identifier in the event |
| Observability and cost | PASS: the worker logs and counts the new event like the others; no paid call |
| Risk-based testing | PASS: see the tasks and the acceptance below |
| Delivery | PASS: migration edited only while no real database has it |
| Simplicity | PASS: no new dependency, table or role |

## Acceptance after the last task

1. Full Rust, web and Playwright suites.
2. The built client served by `api_runtime` in a real browser: password sign-in, Google sign-in, onboarding, saving a word, sign-out. The console
   shows no policy violation. Google sign-in needs the Firebase project `lewo-test` and an origin it allows; if that is only possible on the test
   stand, this step runs there before a release to `lewo.app`.
3. Compare the gzip size of the bundle before and after.
