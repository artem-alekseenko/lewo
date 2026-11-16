# Owner-approved scope simplification

2026-11-16. This document supersedes conflicting requirements in spec.md and
design.md for all unaccepted tasks of feature 007. T001 remains a historical
accepted design, not acceptance of its implementation. Keep existing snapshots
and histories, but do not import the unaccepted T002 static-scanner implementation.

## Practical trust model

This is a single-owner development repository. Execute repository tests and npm
scripts using the existing validation process and confinement. Treat their logs
as ordinary test results, not cryptographic proof against malicious source code.
Do not build a JavaScript interpreter, import-closure analyzer, authenticated
test-count channel, rewritten runner configuration, or custom test sandbox.
No guarantee against adversarial repository code or external contributors is
claimed. No production security gate is opened by this development workflow.

Preserve existing credential redaction, exact snapshot binding, separate reviewer,
no arbitrary shell supplied by models, role boundaries, frozen task authority,
feature-specific commit targets and Temporal replay compatibility. Respect the
owner's CPU policy: no throttling, priority/affinity changes or CPU limits.

## Required outcome

1. Fixed, repository-maintained check identities cover ordinary web typecheck,
   unit, build and browser checks, Cargo and orchestrator checks. Validate bounded
   parameters and use argv without a shell. Do not parse executable configuration.
2. Check the complete plan before the first executor invocation. Explicit task
   declarations and bounded path/scope metadata determine mandatory checks;
   missing/unknown mandatory checks produce actionable admission errors. Do not
   claim to infer every obligation from arbitrary natural-language requirements.
3. Validator executes selected checks and produces one snapshot-bound report with
   commands, environment, outcomes and logs. Executor self-reports stay descriptive.
   Report zero selected tests honestly using ordinary runner output; missing or
   unrecognized counts are unavailable, never fabricated as successful discovery.
   This is a developer diagnostic, not a defense against forged test output.
4. A missing-check finding becomes a typed, actionable operator pause rather than
   another code-correction loop. New required checks require a reviewed plan
   revision/new campaign with preserved snapshot; no hot authority mutation.
5. Repeated blocking findings against unchanged code and unchanged evidence stop
   boundedly with an explicit diagnosis. Real source/evidence progress must not
   be mistaken for repetition. Preserve cancellation and continuation recovery.
6. Prove the web-plus-Cargo failure case in automated tests. Document how to
   restart feature 006 from its saved T003 without accepting unreviewed code.

New admission/contract behavior is versioned and opt-in for new campaigns. Do
not retroactively reject this bootstrap campaign or alter its frozen authority;
prove the next feature 006 plan against the implemented admission checks before
starting it. Existing named checks remain the evidence authority for this run.

This document is context for reviewers, not an acceptance source (RV-REVIEW-018).
Do not require the intentionally deferred adversarial runner guarantees. Genuine auth, data loss,
credential leakage, command injection and production-boundary defects still block.
