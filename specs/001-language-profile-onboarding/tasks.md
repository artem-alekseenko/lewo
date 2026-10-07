# Tasks: Authenticated Language Profile Onboarding

Compact implementation entry point. Editable task sources live in [`tasks/`](./tasks/);
the full automatically assembled document is [`tasks.generated.md`](./tasks.generated.md).

**Do not edit `tasks.generated.md` manually.** Change source fragments under `tasks/`, then
regenerate and verify.

## Current status

| Item | Value |
| --- | --- |
| Completed phases | 1–26 |
| Completed tasks | 332 / 332 |
| Active phase | none |
| Next incomplete task | none |

## Required agent context

When working on a task, load:

1. This file (`tasks.md`)
2. [`tasks/conventions.md`](./tasks/conventions.md)
3. The current phase file (see links below)
4. Predecessor phase files referenced by `(depends: ...)` on the target task
5. [`tasks/dependencies.md`](./tasks/dependencies.md) or
   [`tasks/traceability.md`](./tasks/traceability.md) only when the task requires them

Do not load all 332 tasks unless you explicitly need the full generated document.

## Source fragments

| Section | File |
| --- | --- |
| Overview (Input, Prerequisites, scope) | [`tasks/overview.md`](./tasks/overview.md) |
| Format and labeling conventions | [`tasks/conventions.md`](./tasks/conventions.md) |
| Phase 1: Repository skeleton | [`tasks/phase-01-repository-skeleton.md`](./tasks/phase-01-repository-skeleton.md) |
| Phase 2: Dependency gates | [`tasks/phase-02-dependency-gates.md`](./tasks/phase-02-dependency-gates.md) |
| Phase 3: Test package and filter registry | [`tasks/phase-03-test-package-and-filter-registry.md`](./tasks/phase-03-test-package-and-filter-registry.md) |
| Phase 4: TypeSpec contract validation | [`tasks/phase-04-typespec-contract-validation.md`](./tasks/phase-04-typespec-contract-validation.md) |
| Phase 5: Module layers and architecture | [`tasks/phase-05-module-layers-and-architecture.md`](./tasks/phase-05-module-layers-and-architecture.md) |
| Phase 6: Runtime building blocks | [`tasks/phase-06-runtime-building-blocks.md`](./tasks/phase-06-runtime-building-blocks.md) |
| Phase 7: PostgreSQL migrations and roles | [`tasks/phase-07-postgresql-migrations-and-roles.md`](./tasks/phase-07-postgresql-migrations-and-roles.md) |
| Phase 8: Language catalogue bootstrap | [`tasks/phase-08-language-catalogue-bootstrap.md`](./tasks/phase-08-language-catalogue-bootstrap.md) |
| Phase 9: Firebase verification | [`tasks/phase-09-firebase-verification.md`](./tasks/phase-09-firebase-verification.md) |
| Phase 10: Identity persistence | [`tasks/phase-10-identity-persistence.md`](./tasks/phase-10-identity-persistence.md) |
| Phase 11: Identity use cases | [`tasks/phase-11-identity-use-cases.md`](./tasks/phase-11-identity-use-cases.md) |
| Phase 12: Language profile mutation | [`tasks/phase-12-language-profile-mutation.md`](./tasks/phase-12-language-profile-mutation.md) |
| Phase 13: Guided baseline workflow | [`tasks/phase-13-guided-baseline-workflow.md`](./tasks/phase-13-guided-baseline-workflow.md) |
| Phase 14: Experiment extension | [`tasks/phase-14-experiment-extension.md`](./tasks/phase-14-experiment-extension.md) |
| Phase 15: Event ingestion and exposure | [`tasks/phase-15-event-ingestion-and-exposure.md`](./tasks/phase-15-event-ingestion-and-exposure.md) |
| Phase 16: Outbox and experiment decisions | [`tasks/phase-16-outbox-and-experiment-decisions.md`](./tasks/phase-16-outbox-and-experiment-decisions.md) |
| Phase 17: Web token provider | [`tasks/phase-17-web-token-provider.md`](./tasks/phase-17-web-token-provider.md) |
| Phase 18: Vue application shell | [`tasks/phase-18-vue-application-shell.md`](./tasks/phase-18-vue-application-shell.md) |
| Phase 19: Offline store and service worker | [`tasks/phase-19-offline-store-and-service-worker.md`](./tasks/phase-19-offline-store-and-service-worker.md) |
| Phase 20: Accessibility and localization | [`tasks/phase-20-accessibility-and-localization.md`](./tasks/phase-20-accessibility-and-localization.md) |
| Phase 21: Event route limits | [`tasks/phase-21-event-route-limits.md`](./tasks/phase-21-event-route-limits.md) |
| Phase 22: Retention, observability, composition | [`tasks/phase-22-retention-observability-and-composition.md`](./tasks/phase-22-retention-observability-and-composition.md) |
| Phase 23: Container, Compose, capacity | [`tasks/phase-23-container-compose-and-capacity.md`](./tasks/phase-23-container-compose-and-capacity.md) |
| Phase 24: CI and security scanning | [`tasks/phase-24-ci-and-security-scanning.md`](./tasks/phase-24-ci-and-security-scanning.md) |
| Phase 25: Acceptance evidence | [`tasks/phase-25-acceptance-evidence.md`](./tasks/phase-25-acceptance-evidence.md) |
| Phase 26: Rollout gates | [`tasks/phase-26-rollout-gates.md`](./tasks/phase-26-rollout-gates.md) |
| Dependencies and execution order | [`tasks/dependencies.md`](./tasks/dependencies.md) |
| Traceability and completeness | [`tasks/traceability.md`](./tasks/traceability.md) |
| Task count summary | [`tasks/summary.md`](./tasks/summary.md) |
| **Full generated document** | [`tasks.generated.md`](./tasks.generated.md) |

See also [`tasks/README.md`](./tasks/README.md) for editing workflow and agent scope rules.

## Generate and verify

```bash
python3 scripts/tasks/generate-language-profile-onboarding-tasks.py
python3 scripts/tasks/generate-language-profile-onboarding-tasks.py --check
python3 scripts/tasks/verify-language-profile-onboarding-tasks.py
```
