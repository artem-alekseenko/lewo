# Feature Specification: Three Fixes after the Current State Baseline

**Created**: 2026-12-26

**Status**: Follow-up of [031](../031-current-state-baseline/spec.md). The owner agreed to the three fixes on 2026-12-26 (D-005, D-012 and
D-013 in [differences.md](../031-current-state-baseline/coverage/differences.md))

## Problem

Writing the specification of the present state showed three promises that the code does not keep:

1. A meaning added to a draft by a confirm is not reported to `knowledge`. A later dictionary update may delete this meaning while the
   saved word still uses it, and the word then fails to open.
2. Unsent vocabulary operations stay in the browser after sign-out, so they remain readable on a shared device.
3. The web application is served without a Content Security Policy. The browser database holds the learner's profile choices, and a policy
   limits what an injected script could do with them. The client also compiles its contract checks with `new Function`, which a strict policy
   forbids.

## User Stories

### US1 - A confirmed meaning stays (P1)

- **AC-US1-001**: Given a draft whose missing meaning was confirmed, when two dictionary updates no longer confirm this meaning, then the
  entry still opens with it.
- **AC-US1-002**: Given a unit confirmed and then deleted, when all events are delivered in any order the outbox allows, then no reference
  of the unit remains.

### US2 - Sign-out leaves no vocabulary operation behind (P1)

- **AC-US2-001**: Given queued operations, when the person signs out, then the browser holds no vocabulary queue.
- **AC-US2-002**: Given a queue of account A, when the vocabulary opens under account B, then the queue of A is deleted and that of B stays.
- **AC-US2-003**: Given a session lost without the person signing out, when the same account signs in again, then its queue is replayed.

### US3 - The browser enforces a content policy (P2)

- **AC-US3-001**: Every file that the application serves as static content carries the policy of FR-007.
- **AC-US3-002**: The built client signs in with a password and with Google, completes onboarding and saves a word under the policy, and the
  browser reports no violation.

## Requirements

- **FR-001**: A confirm that adds a selection MUST append `LearningUnitSenseConfirmedV1` with the unit identifier, the confirmed sense
  identifier and the time, in its own transaction. A repeated or refused confirm appends nothing. The payload holds no user identifier.
- **FR-002**: `knowledge` MUST add one reference of the unit to the confirmed sense when it consumes the event, once per event.
- **FR-003**: The outbox MUST NOT hand out a deleted event while a created or confirmed event of the same unit is unprocessed.
- **FR-004**: A sign-out by the person MUST delete every vocabulary queue in this browser. A failure to delete MUST NOT stop the sign-out.
- **FR-005**: Opening the vocabulary MUST delete the queues of all other accounts. A session that ends in any other way deletes nothing.
- **FR-006**: The client MUST check contract values without compiling code in the browser. The accepted and refused values and the reported
  issues do not change.
- **FR-007**: Every response of the static asset service that delivers a file MUST carry one `Content-Security-Policy` with these directives
  and no `unsafe-inline` or `unsafe-eval`, where `<project>` is the configured Firebase project:

  | Directive | Value |
  |---|---|
  | `default-src`, `style-src`, `img-src`, `form-action` | `'self'` |
  | `script-src` | `'self' https://apis.google.com` |
  | `connect-src` | `'self' https://identitytoolkit.googleapis.com https://securetoken.googleapis.com` |
  | `frame-src` | `https://<project>.firebaseapp.com` |
  | `object-src`, `base-uri`, `frame-ancestors` | `'none'` |

- **FR-008**: The present rules in `docs/specification` MUST state the new behaviour, and the three items MUST leave "Not built".

## Limits and Decisions

- An operation that another tab of a different account has not sent yet is lost when the vocabulary opens under a second account (FR-005).
  Two accounts in one browser at the same time are rare, and the alternative keeps data of the first account on the device.
- References for confirms made before this feature are not filled in: both databases are created again before the next release (031).
- The initial file `7001_learning.sql` is edited in place for the same reason: no real database has applied it. If a database were to apply it
  before this feature is merged, a new migration would be needed instead.
- No contract, paid call, AI use or new dependency. Rollback is the previous image; it needs a database without unprocessed confirmed events,
  because it does not know their type.
- `/api` responses carry no policy: they are data and are never rendered.

## Success Criteria

- **SC-001**: The gzip size of the built JavaScript does not grow.
- **SC-002**: The full Rust, web and Playwright suites pass.
