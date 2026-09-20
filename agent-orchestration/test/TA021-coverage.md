# TA021 — Local Development Operator CLI Defaults Parity — Coverage Matrix

**Status:** accepted.

TA014–TA020 remain **accepted**. TA021 is a post-acceptance correction
discovered by the first real post-TA020 operator invocation:

`development:preflight` applied local defaults; `development:adopt` did not,
so the same operator shell failed with `LEWO_REPOSITORY_KEY must be set`
before any DevelopmentRun Workflow start.

## Incident (acceptance evidence)

| Field | Value |
|-------|-------|
| Sequence | `development:runtime` READY → `development:preflight` PASS → `development:adopt` FAIL |
| Failure | `orchestration_boundary` / `orchestration_invariant_failed` / `LEWO_REPOSITORY_KEY must be set` |
| DevelopmentRun started | no |
| RunTask started | no |
| Model inference | none |
| Git mutation | none |
| Next product task | still `t097` / `T097` |

Root cause: `development-preflight-main.ts` called `applyDevelopmentLocalDefaults`;
`development-run-main.ts` (adopt path) did not share that composition boundary.

## Coverage

| ID | Rule | Enforcement |
|----|------|-------------|
| A | Absent local env → operator defaults | `ta021-unit` A |
| B | Preflight and adopt resolve identical shared fields | `ta021-unit` B (composition boundary, not defaults helper alone) |
| C | Explicit env overrides preserved | `ta021-unit` C |
| D | Production mode → no development defaults | `ta021-unit` D |
| E | Production missing repository key → fail closed | `ta021-unit` E |
| F | Repository root = Git top-level | `ta021-unit` F |
| G | Helper before adopt config/authority load | `ta021-unit` G (entrypoint source order + authority gate) |
| H | Invalid config → no Temporal Workflow start | `ta021-unit` H |
| I | pause/resume/query/result Temporal defaults | `ta021-unit` I |
| J | No secrets synthesized | `ta021-unit` J |
| K | No `shell:true` | `ta021-unit` K |

## Shared operator boundary

| Item | Value |
|------|-------|
| Module | `src/runtime/development-operator-environment.ts` |
| Function | `applyDevelopmentOperatorEnvironment` |
| `LEWO_RUNTIME_MODE=production` | env untouched |
| `LEWO_RUNTIME_MODE=development` | `applyDevelopmentLocalDefaults` |
| mode absent/empty | select development + apply local defaults |
| Entrypoints | `development-run-main.ts`, `development-preflight-main.ts`, `development-publish-main.ts` (non-secret only) |

Shared fields (must match across preflight/adopt):

- `LEWO_REPOSITORY_KEY=lewo`
- `LEWO_REPOSITORY_ROOT` = Git top-level
- `TEMPORAL_ADDRESS=127.0.0.1:7233`
- `TEMPORAL_NAMESPACE=lewo-agent-dev`
- `LEWO_STORAGE_ROOT=~/.local/share/lewo-agent-orchestration`
- `LEWO_EXECUTOR_BACKEND=codex`
- `LEWO_REVIEWER_BACKEND=codex`
- `LEWO_COMMIT_TARGET_REF=refs/heads/main`

## Product invariants (unchanged)

| Check | Expected |
|-------|----------|
| Plan tasks | 332 |
| Baseline | 96 (T001–T096) |
| Next | `t097` / reportTaskId `T097` |
| T097 definition | unchanged |
| Campaign started by TA021 | no |

## Normal local UX (after TA021)

```bash
# Terminal 1
npm --prefix agent-orchestration run development:runtime

# Terminal 2 — no giant LEWO_* export block
HEAD="$(git rev-parse HEAD)"
npm --prefix agent-orchestration run development:preflight -- \
  --repository-key lewo \
  --plan-source-revision "$HEAD" \
  --source-plan-locator specs/001-language-profile-onboarding/tasks.generated.md \
  --baseline-source-locator specs/001-language-profile-onboarding/development-baseline.json

npm --prefix agent-orchestration run development:adopt -- \
  --repository-key lewo \
  --plan-source-revision "$HEAD" \
  --source-plan-locator specs/001-language-profile-onboarding/tasks.generated.md \
  --baseline-source-locator specs/001-language-profile-onboarding/development-baseline.json \
  --orchestration-policy-version 1.4.0 \
  --policy-version 1.0.0
```

Node PATH export remains operator-local and outside this task.
