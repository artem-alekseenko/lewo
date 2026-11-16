---

description: "Task list template for feature implementation"
---

# Tasks: [FEATURE NAME]

**Input**: Design documents from `/specs/[###-feature-name]/`

**Prerequisites**: `plan.md` and `spec.md` are required. Use `research.md`,
`data-model.md`, `contracts/`, `adrs/`, and `quickstart.md` when present.

**Tests**: Every feature MUST include the tasks required by the test strategy in
`spec.md`. Each test task MUST trace to an invariant, acceptance criterion, failure mode,
or compatibility risk. Arbitrary coverage percentages MUST NOT determine task selection.

**Organization**: Tasks are grouped by user story. Each story MUST remain independently
implementable and testable after foundational work.

## Format: `[ID] [P?] [Story?] Description`

- **[P]**: The task MAY run in parallel because it changes different files and has no
  dependency on an incomplete task.
- **[Story]**: The user story label, such as `[US1]`.
- Every description MUST include an exact file path.
- Every task MUST cite a requirement, risk, contract, plan decision, or ADR in its description.
- Every task is one concern (about 1–6 files, roughly ≤300 changed lines of non-test
  code), states 1–3 checkable acceptance criteria and declares `(validation: …)`.
  Split rather than combine; see the Task Size rules in the speckit-tasks skill.

## Path Conventions

- **Backend module**: `backend/src/modules/[module]/domain/`, `application/`, `adapters/`
- **Canonical wire contracts**: `contracts/*.tsp`
- **Web**: `web/src/features/`, `web/tests/`
- **Android**: `android/app/src/main/`, `android/app/src/test/`
- **iOS**: `ios/Sources/`, `ios/Tests/`
- **Deployment**: `deploy/docker/`, `deploy/compose/`
- Paths below are examples. The generated task list MUST use paths from `plan.md`.
- Generate accessibility, localization, compatibility, and client implementation tasks
  only for platforms affected by the current specification.
- Do not create implementation tasks for platforms explicitly declared out of scope.
- Contract compatibility tasks MAY still be required for future consumers when the
  specification requires them.

<!--
  ============================================================================
  The tasks below are samples. /speckit-tasks MUST replace them with tasks derived from:
  - prioritized user stories and measurable acceptance criteria in spec.md;
  - domain invariants and failure modes;
  - the complete test strategy;
  - TypeSpec contracts, schema fixtures, and consumer compatibility requirements;
  - offline, security, privacy, observability, AI, cost, accessibility, localization,
    container, and migration impact sections;
  - data-model.md, research.md, quickstart.md, and ADRs.

  Do not retain irrelevant sample tasks. Do not defer a requirement needed by a story to
  the final phase. Every generated task MUST use the checklist format.
  ============================================================================
-->

## Phase 1: Setup (Shared Tooling)

**Purpose**: Create only the structure and tooling required by the plan.

- [ ] T001 Create the planned module and client directory structure in [exact paths] (refs: plan Project Structure)
- [ ] T002 Configure pinned build, lint, and formatting tools in [exact config paths] (refs: plan Technical Context)
- [ ] T003 [P] Configure canonical TypeSpec sources and pinned emitters in [exact paths] (refs: Contract and Compatibility Impact)
- [ ] T004 [P] Configure pinned contract generation for stable output and CI regeneration checks that fail on unexplained repository diffs in [exact paths] (refs: Contract and Compatibility Impact)
- [ ] T005 [P] Configure Docker Compose with production images, dependency parity, and compatible substitutes in [exact path] (refs: plan Delivery)

---

## Phase 2: Foundational (Blocking Prerequisites)

**Purpose**: Complete shared requirements that block every affected story.

**CRITICAL**: No dependent story work MAY begin until its foundational prerequisites are
complete.

Select only applicable tasks. Add requirement or risk references to every task.

- [ ] T006 Define separate domain, persistence, and generated wire model boundaries in [exact paths] (refs: Domain Model Impact)
- [ ] T007 [P] Add module-boundary enforcement tests in [exact test path] (refs: Constitution V)
- [ ] T008 Define canonical TypeSpec contracts and compatibility fixtures in [exact paths] (refs: Contract and Compatibility Impact)
- [ ] T009 [P] Implement authentication, authorization, ownership, and input-limit foundations in [exact paths] (refs: Security, Privacy, and Child Safety)
- [ ] T010 [P] Implement structured log, metric, trace, and correlation foundations in [exact paths] (refs: Observability Requirements)
- [ ] T011 Implement stable operation IDs, idempotency, sync, conflict, cache, and time foundations in [exact paths] (refs: Offline Behavior)
- [ ] T012 Define reviewed migrations and forward and rollback fixtures in [exact paths] (refs: Migration Requirements)
- [ ] T013 [P] Add structured configuration and secret-handling controls in [exact paths] (refs: Security, Privacy, and Child Safety)
- [ ] T014 [P] Add multi-stage non-root Dockerfiles, readiness, liveness, and graceful shutdown in [exact paths] (refs: plan Delivery)
- [ ] T015 Add applicable CI gates for module boundaries, required tests, migrations, containers, and secret scanning in [exact paths] (refs: Constitution Delivery and Compliance)

**Checkpoint**: Required foundations and their linked tests pass.

---

## Phase 3: User Story 1 - [Title] (Priority: P1)

**Goal**: [State the value delivered by this story.]

**Independent Test**: [Reference the story acceptance criteria and measurable threshold.]

### Tests for User Story 1

Include every test selected for this story in `spec.md`. Contract sources and schema
fixtures MUST exist before consumer implementation. A test-first sequence MAY be used
when the strategy requires it.

- [ ] T016 [P] [US1] Add [test type] for [FR/AC/FM/DM IDs] in [exact test path]
- [ ] T017 [P] [US1] Add contract and schema fixture tests for [contract IDs] in [exact test path]
- [ ] T018 [P] [US1] Add offline, accessibility, localization, or security tests for [risk IDs] in [exact test path]

### Implementation for User Story 1

- [ ] T019 [P] [US1] Implement canonical domain behavior for [DM/FR IDs] in [exact domain path]
- [ ] T020 [P] [US1] Implement persistence mapping for [FR IDs] in [exact adapter path]
- [ ] T021 [US1] Implement application use case for [FR/AC IDs] in [exact application path]
- [ ] T022 [US1] Implement API or semantic screen adapter from [TypeSpec contract] in [exact adapter path]
- [ ] T023 [US1] Implement client behavior for [AC IDs] on [affected platform(s)] in [exact paths]
- [ ] T024 [US1] Add story observability and paid-operation attribution for [risk IDs] in [exact paths]

**Checkpoint**: All linked acceptance criteria and required tests pass independently.

---

## Phase 4: User Story 2 - [Title] (Priority: P2)

**Goal**: [State the value delivered by this story.]

**Independent Test**: [Reference the story acceptance criteria and measurable threshold.]

### Tests for User Story 2

- [ ] T025 [P] [US2] Add [test type] for [FR/AC/FM/DM IDs] in [exact test path]
- [ ] T026 [P] [US2] Add compatibility, sync, or fault tests for [risk IDs] in [exact test path]

### Implementation for User Story 2

- [ ] T027 [P] [US2] Implement domain or client state for [DM/FR IDs] in [exact path]
- [ ] T028 [US2] Implement application use case for [FR/AC IDs] in [exact path]
- [ ] T029 [US2] Implement affected contract adapters and clients for [contract/AC IDs] in [exact paths]
- [ ] T030 [US2] Add story observability and cost controls for [risk IDs] in [exact paths]

**Checkpoint**: All linked acceptance criteria and required tests pass independently.

---

## Phase 5: User Story 3 - [Title] (Priority: P3)

**Goal**: [State the value delivered by this story.]

**Independent Test**: [Reference the story acceptance criteria and measurable threshold.]

### Tests for User Story 3

- [ ] T031 [P] [US3] Add [test type] for [FR/AC/FM/DM IDs] in [exact test path]
- [ ] T032 [P] [US3] Add platform or failure-mode tests for [risk IDs] in [exact test path]

### Implementation for User Story 3

- [ ] T033 [P] [US3] Implement domain or client state for [DM/FR IDs] in [exact path]
- [ ] T034 [US3] Implement application use case for [FR/AC IDs] in [exact path]
- [ ] T035 [US3] Implement affected adapters and clients for [contract/AC IDs] in [exact paths]

**Checkpoint**: All linked acceptance criteria and required tests pass independently.

---

[Add more story phases when required.]

## Phase N: Cross-Story and Release Validation

**Purpose**: Validate requirements that span completed stories. This phase MUST NOT hold
work required for an earlier story checkpoint.

Select applicable tasks and replace every placeholder with a measured target and path.

- [ ] TXXX [P] Regenerate derived contract artifacts, verify no unexplained repository diff, and validate consumer compatibility in [exact paths] (refs: Contract and Compatibility Impact)
- [ ] TXXX [P] Run migration forward and rollback tests with [fixture] in [exact paths] (refs: Migration Requirements)
- [ ] TXXX [P] Run offline synchronization and conflict tests for [risk IDs] in [exact paths] (refs: Offline Behavior)
- [ ] TXXX [P] Validate named security and privacy threats in [exact test paths] (refs: Security, Privacy, and Child Safety)
- [ ] TXXX [P] Run required accessibility and localization tests for [affected platform(s)] in [exact paths] (refs: Accessibility and Localization)
- [ ] TXXX [P] Run load and fault-injection tests at [threshold] in [exact paths] (refs: Test Strategy)
- [ ] TXXX [P] Run versioned AI evaluations or experiment A/A tests in [exact paths] (refs: AI and Experiment Impact)
- [ ] TXXX [P] Validate backup and restore at [recovery thresholds] in [exact paths] (refs: Test Strategy)
- [ ] TXXX Validate non-root images, lifecycle checks, shutdown, and immutable digest deployment in [exact paths] (refs: plan Delivery)
- [ ] TXXX Validate paid-operation attribution and cost budget at [threshold] in [exact paths] (refs: AI and Infrastructure Cost Impact)
- [ ] TXXX Validate quickstart scenarios and expected results in [quickstart path] (refs: plan Quickstart)
- [ ] TXXX Record or update required ADRs in [ADR paths] (refs: plan Complexity Tracking)

---

## Dependencies & Execution Order

### Phase Dependencies

- **Setup**: Has no dependencies.
- **Foundational**: Depends on Setup. It blocks affected user stories.
- **User Stories**: Depend only on their named foundational prerequisites where possible.
- **Cross-Story Validation**: Depends on every included story.

### Contract and Migration Dependencies

- Canonical TypeSpec MUST exist before generated artifacts and consumer implementation.
- Generated artifacts MUST be regenerated, never edited manually.
- Compatibility fixtures MUST exist before a breaking consumer change.
- Reviewed migrations MUST exist before code that depends on the new schema.
- Domain entities MUST remain separate from persistence and generated wire models.

### Within Each User Story

- Contract sources and compatibility fixtures precede consumers.
- Domain behavior precedes application orchestration.
- Application orchestration precedes adapters and client integration.
- The declared test strategy MUST pass before the story checkpoint.
- Tasks that modify the same file MUST run sequentially.

### Parallel Opportunities

- Tasks marked `[P]` MAY run in parallel only when their files and prerequisites differ.
- Different stories MAY run in parallel after their foundations are complete.
- Platform tests MAY run in parallel when they do not share generated inputs.

---

## Parallel Example: User Story 1

```text
Task: "Add domain property tests for DM-001 in backend/tests/domain/[file]"
Task: "Add accessibility tests for AC-US1-001 on [affected platform] in [exact path]"
Task: "Add localization tests for AC-US1-001 on [affected platform] in [exact path]"
```

---

## Implementation Strategy

### MVP First

1. Complete Setup.
2. Complete the foundations required by User Story 1.
3. Complete User Story 1 and its declared tests.
4. Validate its measurable acceptance criteria independently.
5. Deploy only when all applicable release gates pass.

### Incremental Delivery

1. Deliver each story only after its checkpoint passes.
2. Preserve contract and data compatibility between increments.
3. Re-run affected cross-story validation after each increment.

## Notes

- `[P]` means different files and no incomplete dependency.
- `[US#]` provides story traceability.
- A requirement, risk, contract, plan decision, or ADR reference MUST appear in every task.
- Security, observability, offline correctness, accessibility, localization, and cost work
  MUST remain in the story phase when required by that story.
- Vague tasks such as "improve performance" or "harden security" MUST be replaced with a
  measured threshold or named threat.
