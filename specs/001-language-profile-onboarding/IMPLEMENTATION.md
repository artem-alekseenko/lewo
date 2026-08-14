# Implementation Entry: Authenticated Language Profile Onboarding

**Feature**: `001-language-profile-onboarding`

## Authoritative entry points

- **Task execution**: [`tasks.md`](./tasks.md) is the compact implementation entry.
  Editable task sources live under [`tasks/`](./tasks/); the full assembled view is
  [`tasks.generated.md`](./tasks.generated.md) (regenerate from sources — do not edit
  manually). Autonomous DevelopmentRun campaigns bind
  `tasks.generated.md` as the full campaign plan, but each `RunTaskWorkflow`
  executes exactly **one** frozen task definition (`taskKey` +
  `definitionDigest`) — not a phase and not a task range. Surrounding tasks
  may be inspected for context only. Execute tasks in dependency order; do not
  invent work outside that list.
- **Wire contracts**: [`contracts/`](./contracts/) remains the canonical TypeSpec source.
  Generated OpenAPI, JSON Schema, SDK inputs, and documentation under
  `contracts/generated/` are derived artifacts and must never be hand-edited to satisfy
  checks.
- **Agent process policies**: [`../../.agent/README.md`](../../.agent/README.md) defines
  executor/reviewer evidence rules and report schemas. It does not replace tasks,
  contracts, ADRs, or the constitution.

## Supporting artifacts (do not replace tasks or contracts)

| Artifact | Role |
| --- | --- |
| [`spec.md`](./spec.md) | Requirements, acceptance criteria, failure modes |
| [`plan.md`](./plan.md) | Technical context and project structure |
| [`research.md`](./research.md) | Resolved decisions and dependency gates |
| [`data-model.md`](./data-model.md) | Entities, invariants, fixture families |
| [`adrs/`](./adrs/) | Accepted architectural decisions |
| [`quickstart.md`](./quickstart.md) | Post-implementation validation entry points |

## Phase 1 note

Phase 1 establishes an empty compilable workspace and a minimal `api_runtime` process
entrypoint. It does not claim that configuration, routes, workers, Vue asset serving,
telemetry, or graceful drain work.
