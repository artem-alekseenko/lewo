---
description: Generate an actionable, dependency-ordered tasks.md for the feature based on available design artifacts.
handoffs:
  - label: Analyze For Consistency
    agent: speckit.analyze
    prompt: Run a project analysis for consistency
    send: true
  - label: Implement Project
    agent: speckit.implement
    prompt: Start the implementation in phases
    send: true
scripts:
  sh: scripts/bash/setup-tasks.sh --json
  ps: scripts/powershell/setup-tasks.ps1 -Json
  py: scripts/python/setup_tasks.py --json
---

## User Input

```text
$ARGUMENTS
```

You **MUST** consider the user input before proceeding (if not empty).

## Pre-Execution Checks

**Check for extension hooks (before tasks generation)**:
- Check if `.specify/extensions.yml` exists in the project root.
- If it exists, read it and look for entries under the `hooks.before_tasks` key
- If the YAML cannot be parsed or is invalid, do not skip silently: tell the user that `.specify/extensions.yml` could not be read (include the parser error) and that no hooks were checked, including any mandatory (`optional: false`) hooks registered there, then continue normally
- Filter out hooks where `enabled` is explicitly `false`. Treat hooks without an `enabled` field as enabled by default.
- For each remaining hook, do **not** attempt to interpret or evaluate hook `condition` expressions:
  - If the hook has no `condition` field, or it is null/empty, treat the hook as executable
  - If the hook defines a non-empty `condition`, skip the hook and leave condition evaluation to the HookExecutor implementation
- For each executable hook, output the following based on its `optional` flag:
  - **Optional hook** (`optional: true`):
    ```
    ## Extension Hooks

    **Optional Pre-Hook**: {extension}
    Command: `/{command}`
    Description: {description}

    Prompt: {prompt}
    To execute: `/{command}`
    ```
  - **Mandatory hook** (`optional: false`):
    ```
    ## Extension Hooks

    **Automatic Pre-Hook**: {extension}
    Executing: `/{command}`
    EXECUTE_COMMAND: {command}

    Wait for the result of the hook command before proceeding to the Outline.
    ```
    After emitting the block above you MUST actually invoke the hook and wait for it to finish before continuing. Run it the same way you would run the command yourself in this agent/session (the invocation may differ from the literal `{command}` id shown above, e.g. a skills-mode agent runs it as `/skill:speckit-...` or `$speckit-...`). Emitting the block alone does not run the hook.
- If no hooks are registered or `.specify/extensions.yml` does not exist, skip silently

## Outline

1. **Setup**: Run `{SCRIPT}` from repo root and parse FEATURE_DIR, TASKS_TEMPLATE_CONTENT, TASKS_TEMPLATE, and AVAILABLE_DOCS list. `FEATURE_DIR` and `TASKS_TEMPLATE` must be absolute paths when provided. `AVAILABLE_DOCS` is a list of document names/relative paths available under `FEATURE_DIR` (for example `research.md` or `contracts/`). For single quotes in args like "I'm Groot", use escape syntax: e.g 'I'\''m Groot' (or double-quote if possible: "I'm Groot").

2. **Load design documents**: Read from FEATURE_DIR:
   - **Required**: plan.md (tech stack, libraries, structure), spec.md (user stories with priorities)
   - **Optional**: data-model.md (entities), contracts/ (canonical TypeSpec and fixtures),
     adrs/ (decisions), research.md (decisions), quickstart.md (validation scenarios)
   - **IF EXISTS**: Load `.specify/memory/constitution.md` for project principles and governance constraints
   - Note: Not all projects have all documents. Generate tasks based on what's available.

3. **Execute task generation workflow**:
   - Load plan.md and extract tech stack, libraries, project structure
   - Load spec.md and extract user stories, priorities, acceptance criteria, domain
     invariants, failure modes, and the complete risk-based test strategy
   - Extract contract, offline, security, privacy, observability, AI, cost, experiment,
     accessibility, localization, container, compatibility, and migration obligations
   - If data-model.md exists: Extract entities and map to user stories
   - If contracts/ exists: Map canonical TypeSpec, generation, fixtures, and consumers to stories
   - If research.md or adrs/ exists: Extract decisions and compliance tasks
   - Generate tasks organized by user story (see Task Generation Rules below)
   - Generate dependency graph showing user story completion order
   - Create parallel execution examples per user story
   - Validate task completeness (each user story has all needed tasks, independently testable)

   - If data-model.md has constrained fields: Verify every constrained field has an explicit, resolving citation to `data-model.md` and its `Entity.field` in at least one implementing task; correct missing or unresolved citations before returning tasks.md

4. **Generate tasks.md**: Use TASKS_TEMPLATE_CONTENT as the effective structure. For older setup scripts that omit this field, read TASKS_TEMPLATE. Fill with:
   - Correct feature name from plan.md
   - Phase 1: Setup tasks (project initialization)
   - Phase 2: Foundational tasks (blocking prerequisites for all user stories)
   - Phase 3+: One phase per user story (in priority order from spec.md)
   - Each phase includes: story goal, measurable independent criteria, required tests, and implementation tasks
   - Final Phase: cross-story and release validation not required by an earlier story
   - All tasks must follow the strict checklist format (see Task Generation Rules below)
   - Clear file paths for each task
   - Dependencies section showing story completion order
   - Parallel execution examples per story
   - Implementation strategy section (MVP first, incremental delivery)

## Mandatory Post-Execution Hooks

**You MUST complete this section before reporting completion to the user.**

Check if `.specify/extensions.yml` exists in the project root.
- If it does not exist, or no hooks are registered under `hooks.after_tasks`, skip to the Completion Report.
- If it exists, read it and look for entries under the `hooks.after_tasks` key.
- If the YAML cannot be parsed or is invalid, do not skip silently: tell the user that `.specify/extensions.yml` could not be read (include the parser error) and that no hooks were checked, including any mandatory (`optional: false`) hooks registered there, then continue to the Completion Report.
- Filter out hooks where `enabled` is explicitly `false`. Treat hooks without an `enabled` field as enabled by default.
- For each remaining hook, do **not** attempt to interpret or evaluate hook `condition` expressions:
  - If the hook has no `condition` field, or it is null/empty, treat the hook as executable
  - If the hook defines a non-empty `condition`, skip the hook and leave condition evaluation to the HookExecutor implementation
- For each executable hook, output the following based on its `optional` flag:
  - **Mandatory hook** (`optional: false`) — **You MUST emit `EXECUTE_COMMAND:` for each mandatory hook**:
    ```
    ## Extension Hooks

    **Automatic Hook**: {extension}
    Executing: `/{command}`
    EXECUTE_COMMAND: {command}
    ```
    After emitting the block above you MUST actually invoke the hook and wait for it to finish before continuing. Run it the same way you would run the command yourself in this agent/session (the invocation may differ from the literal `{command}` id shown above, e.g. a skills-mode agent runs it as `/skill:speckit-...` or `$speckit-...`). Emitting the block alone does not run the hook.
  - **Optional hook** (`optional: true`):
    ```
    ## Extension Hooks

    **Optional Hook**: {extension}
    Command: `/{command}`
    Description: {description}

    Prompt: {prompt}
    To execute: `/{command}`
    ```

## Completion Report

Output path to generated tasks.md and summary:
- Total task count
- Task count per user story
- Parallel opportunities identified
- Independent test criteria for each story
- Suggested MVP scope (typically just User Story 1)
- Format validation: Confirm ALL tasks follow the checklist format (checkbox, ID, labels, file paths)

Context for task generation: {ARGS}

The tasks.md should be immediately executable - each task must be specific enough that an LLM can complete it without context beyond the feature's design documents. This does not require copying those documents into task descriptions.

## Task Generation Rules

**CRITICAL**: Tasks MUST be organized by user story to enable independent implementation and testing.

**Tests are part of the feature**: Generate every test task required by the specification's
risk-based strategy. Each test MUST trace to an invariant, requirement, acceptance
criterion, failure mode, or compatibility risk. Do not add tests only to satisfy an
arbitrary coverage percentage. TDD MAY be used when the specification or user requests it.

### Checklist Format (REQUIRED)

Every task MUST strictly follow this format:

```text
- [ ] [TaskID] [P?] [Story?] Description with file path
```

**Format Components**:

1. **Checkbox**: ALWAYS start with `- [ ]` (markdown checkbox)
2. **Task ID**: Sequential number (T001, T002, T003...) in execution order
3. **[P] marker**: Include ONLY if task is parallelizable (different files, no dependencies on incomplete tasks)
4. **[Story] label**: REQUIRED for user story phase tasks only
   - Format: [US1], [US2], [US3], etc. (maps to user stories from spec.md)
   - Setup phase: NO story label
   - Foundational phase: NO story label
   - User Story phases: MUST have story label
   - Cross-story validation phase: NO story label
5. **Dependencies**: Include exactly one `(depends: none)` or `(depends: T001, T002)` per task. Use actual task IDs, reject duplicates and cycles, and keep dependency prose consistent with the declarations.
6. **Description**: Clear action with an exact file path and a source reference for every
   task. The source MUST be a requirement, risk, contract, plan decision, or ADR.

**Examples**:

- ✅ CORRECT: `- [ ] T001 Create planned module structure in backend/src/modules/ (refs: plan Project Structure) (depends: none) (validation: web-typecheck)`
- ✅ CORRECT: `- [ ] T005 [P] Implement SEC-001 authorization in backend/src/auth/authorize.ts (refs: SEC-001) (depends: T001) (validation: cargo-package-test:lewo_tests:auth)`
- ✅ CORRECT: `- [ ] T012 [P] [US1] Implement DM-001 domain invariant in backend/src/modules/learning/domain/learning-unit.ts (refs: DM-001) (depends: T001) (validation: cargo-package-filter:lewo_tests:learning_unit)`
- ✅ CORRECT: `- [ ] T014 [US1] Implement FR-001 use case in backend/src/modules/learning/application/create-unit.ts (refs: FR-001) (depends: T012) (validation: cargo-package-filter:lewo_tests:create_unit)`
- ❌ WRONG: `- [ ] Create User model` (missing ID and Story label)
- ❌ WRONG: `T001 [US1] Create model` (missing checkbox)
- ❌ WRONG: `- [ ] [US1] Create User model` (missing Task ID)
- ❌ WRONG: `- [ ] T001 [US1] Create model` (missing file path)

### Task Size (REQUIRED for Temporal execution)

Each task is executed, reviewed and committed on its own by agents. Large tasks
produce huge diffs that reviewers cannot converge on. Every task MUST:

- address one concern (one behavior, one module boundary or one UI element),
  touching about 1–6 files and roughly ≤300 changed lines of non-test code;
- state 1–3 checkable acceptance criteria in its own text — what is observable
  when it is done (a test passes, an endpoint returns X, a page shows Y);
- declare its checks explicitly with `(validation: …)` using known identities
  (`web-typecheck`, `web-test-unit`, `web-build`, `web-browser`, `ao-test-unit`,
  `cargo-package-test:<pkg>:<target>`, `cargo-package-filter:<pkg>:<filter>`);
  do not use `(scope: …)` declarations;
- avoid open-ended verbs ("harden", "make robust", "prevent all", "detect any").
  A task whose correctness depends on heuristics over unbounded inputs must be
  narrowed to the concrete cases the feature needs.

Split instead of combining: design → backend change → frontend change → tests
→ documentation are separate tasks. When in doubt, make two tasks. Keep the task
line under ~450 characters excluding the `(validation: …)` and `(depends: …)`
suffixes.

### Task Organization

1. **From User Stories (spec.md)** - PRIMARY ORGANIZATION:
   - Each user story (P1, P2, P3...) gets its own phase
   - Map all related components to their story:
     - Canonical domain behavior needed for that story
     - Separate persistence and generated wire models
     - Application interfaces and client behavior on affected platforms
     - Every risk-based test assigned to that story
     - Story-specific offline, security, observability, cost, accessibility, and localization work
   - Mark story dependencies (most stories should be independent)

2. **From Contracts**:
   - Map each canonical TypeSpec contract to the user story it serves
   - Create pinned-generation and stable-output tasks. Add CI regeneration checks that
     fail on any unexplained repository diff
   - TypeSpec generation and compatibility fixtures precede consumers; create schema
     fixture and consumer compatibility tasks before implementation
   - Generated artifacts MUST NOT be edited manually

3. **From Data Model**:
   - Map each entity to the user story(ies) that need it
   - If entity serves multiple stories: Put in earliest story or Setup phase
   - Relationships → service layer tasks in appropriate story phase
   - Keep canonical domain entities separate from persistence and generated wire models

4. **From Setup/Infrastructure**:
   - Shared infrastructure → Setup phase (Phase 1)
   - Foundational/blocking tasks → Foundational phase (Phase 2)
   - Story-specific setup → within that story's phase
   - Add only infrastructure supported by a documented requirement and ADR when triggered

5. **From Mandatory Impact Sections**:
   - Generate applicable tasks for idempotency, synchronization, conflicts, caches, and time
   - Generate applicable security, privacy, consent, audit, export, and deletion tasks
   - Generate logs, metrics, traces, correlation, and paid-operation attribution tasks
   - Generate AI generation, validation, judging, evaluation, and operation-record tasks
   - Generate experiment assignment, exposure, eligibility, and A/A test tasks
   - Generate accessibility, localization, compatibility, and client implementation tasks
     only for platforms affected by the current specification
   - Do not create implementation tasks for platforms explicitly declared out of scope
   - Contract compatibility tasks MAY still be required for future consumers when the
     specification requires them
   - Generate container lifecycle, migration, rollback, backup, and restore tasks
   - Generate applicable CI gates for module boundaries, required tests, migration safety,
     container configuration, stable generated contract output, CI regeneration, and
     secret scanning

### Phase Structure

- **Phase 1**: Setup (project initialization)
- **Phase 2**: Foundational (blocking prerequisites - MUST complete before user stories)
- **Phase 3+**: User Stories in priority order (P1, P2, P3...)
  - Within each story: Contracts and fixtures → domain → application → adapters and clients → required validation
  - Each phase should be a complete, independently testable increment
- **Final Phase**: Cross-Story and Release Validation

Security, observability, offline correctness, accessibility, localization, and cost work
MUST remain in the story phase when required for that story's acceptance criteria.

## Done When

- [ ] tasks.md generated with all phases, task IDs, and file paths
- [ ] Extension hooks dispatched or skipped according to the rules in Mandatory Post-Execution Hooks above
- [ ] Completion reported to user with task count, story breakdown, and MVP scope
