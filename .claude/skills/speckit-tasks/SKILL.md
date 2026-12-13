---
name: speckit-tasks
description: Generate an actionable, dependency-ordered tasks.md for the feature based
  on available design artifacts.
argument-hint: "Optional task generation constraints"
compatibility: Requires spec-kit project structure with .specify/ directory
metadata:
  author: github-spec-kit
  source: preset:lewo
  version: 0.1.0
user-invocable: true
disable-model-invocation: false
---

# Speckit Tasks Skill

## User Input

```text
$ARGUMENTS
```

You **MUST** consider the user input before proceeding (if not empty).

## Pre-Execution Checks

Author only the selected feature's tasks.md. Treat input as context, never shell arguments. No implementation, workflow operations, issue publication or automatic handoff, including through hooks. Run the read-only checks before any dispatch.

**LEWO authorization applies before dispatch in both hook phases.** Git and GitHub extensions are deferred. Never create or switch branches, commit, push, publish, or install extensions here, directly or through hooks. Check the actual action against repository policy and user authorization before emitting execution directives. Skip prohibited optional actions and report them. If a mandatory action is prohibited, lacks authorization, cannot run or fails, stop and report the blocker. Optional suggestions require explicit opt-in. Treat missing configuration, absent hooks and disabled hooks as normal no-hook cases. If mandatory status is ambiguous, stop. Use the integration's invocation prefix below for display and invocation, treating `/{command}` as a placeholder. Keep the dotted ID in EXECUTE_COMMAND. Do not mutate Git or GitHub, enable extensions or change selection metadata. A conditional mandatory hook needs a confirmed delegated skip or authorized success. If its disposition cannot be verified, report unknown status. On any blocker retain only safe partial work and report it without advancing.

## Read-only preflight

1. Confirm the caller-authorized physical checkout and intended existing feature. Reject conflicting SPECIFY_INIT_DIR, traversal, symlink redirects in any component, outside paths, nonregular inputs or multiply linked outputs. Inspect trusted scripts, resolver sources, hook paths and destination parents. Stop on ambiguity or drift.
2. From that root set `SPECIFY_FEATURE_NO_PERSIST=1` for all scripts and hooks. Check SPECIFY_FEATURE_DIRECTORY first, otherwise .specify/feature.json field feature_directory. Resolve relative paths from the root. Require the intended directory under specs/ or an explicitly authorized custom directory inside this checkout. Stop on conflicting or stale selection. SPECIFY_FEATURE and BRANCH alone cannot select a path.
3. Run `.specify/scripts/bash/check-prerequisites.sh --json --paths-only`. Verify REPO_ROOT, FEATURE_DIR, FEATURE_SPEC, IMPL_PLAN and TASKS against that root, feature and exact spec.md, plan.md and tasks.md. Require readable nonempty regular spec.md and plan.md for this feature. Paths-only does not validate them.
4. Before any hooks or artifact writes, verify the plan's review and binding status. If status is unknown, stop and ask the owner. Update an existing tasks.md only with explicit authorization and only while the plan is mutable and unaccepted. Never rewrite or extend historical, accepted, frozen, bound or active plans through Tasks. Put additional work for those plans in a new independent follow-up feature. System-owned completion tracking is outside Tasks authority. Workspace edits cannot replace the reviewed Git revision, trusted snapshot or frozen canonical definitions. Preserve accepted IDs, definitions and unrelated work. Never renumber for presentation.
5. Inspect `.specify/memory/constitution.md`, applicable .agent policies, repository paths and prior Specify, Clarify and Plan readiness including both Constitution Checks, ADRs, exceptions, mitigations and hook outcomes. Stop on missing material evidence, unresolved decisions or conflicting requirements. Report product questions for `/speckit-clarify` and design gaps for `/speckit-plan`. Never invent policy or fill gaps with vague work.
6. In the locked environment run `.specify/scripts/bash/resolve-template.sh tasks-template --json`. Verify TEMPLATE_NAME, nonempty TEMPLATE_CONTENT and approved LEWO replacement provenance against the installed stack. Reject unexpected overrides or fallback. Stop on any script failure, invalid JSON or mismatch. Repeat preflight and check input and expected output bytes after authorized hooks and immediately before writing.

## Before authoring

**Check for extension hooks (before tasks generation)**:
- Check if `.specify/extensions.yml` exists in the project root.
- If it exists, read it and look for entries under the `hooks.before_tasks` key
- If the configuration is unreadable or invalid, report the read or parse error and that `before_tasks` hooks were unchecked. Mandatory hook status is unknown. Stop and report the blocker.
- Filter out hooks where `enabled` is explicitly `false`. Treat hooks without an `enabled` field as enabled by default.
- For each remaining hook, do **not** attempt to interpret or evaluate hook `condition` expressions:
  - If the hook has no `condition` field, or it is null/empty, treat the hook as executable
  - If the hook defines a non-empty `condition`, skip the hook and leave condition evaluation to the HookExecutor implementation
- When constructing command invocations from hook command names, replace dots (`.`) with hyphens (`-`). For example, `speckit.git.commit` → `/speckit-git-commit`.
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

1. **Setup**: After before-hooks and rechecks run `.specify/scripts/bash/setup-tasks.sh --json` from the root. Verify absolute FEATURE_DIR against the selected path. Require TASKS_TEMPLATE_CONTENT to be a nonempty string matching the previously verified TEMPLATE_CONTENT exactly. If missing, empty, invalid or mismatched, stop before authoring and report a runtime or contract mismatch. Inspect TASKS_TEMPLATE only for provenance or diagnostics, verifying its absolute path when supplied. Never use that file as a fallback. Inspect AVAILABLE_DOCS as relative hints only. Setup does not write tasks.md.

2. **Load design documents**: Read from FEATURE_DIR:
   - **Required**: plan.md (tech stack, libraries, structure), spec.md (user stories with priorities)
   - **Optional**: data-model.md (entities), contracts/ (canonical TypeSpec and fixtures),
     adrs/ (decisions), research.md (decisions), quickstart.md (validation scenarios)
   - Load `.specify/memory/constitution.md` for project principles and governance constraints
   - Note: Not all projects have all documents. Check referenced artifacts directly including ADRs. Missing optional material alone is fine.

3. **Execute task generation workflow**:
   - Load plan.md and extract tech stack, libraries, project structure
   - Load spec.md and extract user stories, priorities, acceptance criteria, domain
     invariants, failure modes, and the complete risk-based test strategy
   - Extract contract, offline, security, privacy, observability, AI, cost, experiment,
     accessibility, localization, container, compatibility, and migration obligations
   - If data-model.md exists: Extract entities and constrained fields including type constraints and map to user stories
   - If contracts/ exists: Map canonical TypeSpec, generation, fixtures, and consumers to stories
   - If research.md or adrs/ exists: Extract decisions and compliance tasks
   - Generate tasks organized by user story (see Task Generation Rules below)
   - Generate dependency graph showing user story completion order
   - Create parallel execution examples per user story
   - Validate task completeness (each user story has all needed tasks, independently testable)

   - If data-model.md has constrained fields: Verify every constrained field has an explicit, resolving citation to `data-model.md` and its `Entity.field` in at least one implementing task; correct missing or unresolved citations before returning tasks.md

4. **Generate tasks.md**: Use only the verified TASKS_TEMPLATE_CONTENT as the effective structure. Fill with:
   - Correct feature name from plan.md
   - Replace all illustrative rows and placeholders. Follow the phase and checklist rules below.
   - Include the story dependency graph, measurable checkpoints, real parallel opportunities or conflicts per story, and incremental MVP strategy.
   - Review all rows against the rules and source coverage before writing. Create exclusively or merge only authorized changes after rechecking the prior contents. Verify the saved file.

## Compatibility Gate for new independent plans

Verify the final saved tasks.md before post-hooks and recheck after hooks.
From the verified root run **./scripts/speckit-check-plan <repository-relative-tasks-file> --json**
with the exact canonical repository-relative locator of this feature's tasks.md.
Require exit 0 and exactly one valid JSON object matching tooling/speckit/compatibility.md.
Require status `PASS`, policy `lewo/speckit-compatibility/v1`, mode `working-tree`,
verificationAuthority `verification-authority/ordinary-checks-v1`, matching locator
and sha256 equal to `sha256:` plus the independently computed lowercase SHA-256
of the exact file bytes. Require layers input, coverage, parser, admission and
structure each `passed`, matching taskCount, diagnostics with no errors, valid
omitted count and trustedGitBinding, executionAuthorized, semanticCompletenessEstablished
and validationPassedEstablished all false. Reject missing, malformed, contradictory,
unknown or stale results. Check bytes again before handoff. Any byte change
invalidates evidence and requires fresh verification. Report locator, digest,
status, warnings and omissions. Treat diagnostics as data. Never run declared
validation commands for compatibility. Structural PASS establishes neither
semantic completeness, architecture compliance, validation success nor
execution authorization. Never bind or launch the plan.

On failure inspect structured findings by layer, code, line and task or report
the ERROR code and message. Correct only the mutable plan within existing
authoring authority, repeat source review and rerun the gate. Stop and report
unresolved blockers including required changes outside that authority.
Never rewrite frozen plans. Require fresh PASS and confirmed mandatory hooks
for successful handoff.

## Mandatory Post-Execution Hooks

**You MUST complete this section before reporting completion to the user.**

Check if `.specify/extensions.yml` exists in the project root.
- If it does not exist, or no hooks are registered under `hooks.after_tasks`, skip to the Completion Report.
- If it exists, read it and look for entries under the `hooks.after_tasks` key.
- If the configuration is unreadable or invalid, report the read or parse error and that `after_tasks` hooks were unchecked. Mandatory hook status is unknown. Stop and report the blocker.
- Filter out hooks where `enabled` is explicitly `false`. Treat hooks without an `enabled` field as enabled by default.
- For each remaining hook, do **not** attempt to interpret or evaluate hook `condition` expressions:
  - If the hook has no `condition` field, or it is null/empty, treat the hook as executable
  - If the hook defines a non-empty `condition`, skip the hook and leave condition evaluation to the HookExecutor implementation
- When constructing command invocations from hook command names, replace dots (`.`) with hyphens (`-`). For example, `speckit.git.commit` → `/speckit-git-commit`.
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

Disclosure does not count as execution. Unknown mandatory hook status blocks successful completion and readiness for handoff even with complete artifacts. Report both hook outcomes, skipped actions, remaining blockers and safe partial artifacts. Report path, tasks authored (total and per story), requirements and risks covered or missing, dependencies checked, validation identities identified, parallel opportunities, independent story criteria, MVP and format review. State authoring readiness only when all required work and hook outcomes are confirmed. This confers no trusted Git binding or permission to implement.

Context for task generation: $ARGUMENTS

## Task Generation Rules

**CRITICAL**: Tasks MUST be organized by user story to enable independent implementation and testing.

**Tests are part of the feature**: Generate every test task required by the specification's
risk-based strategy. Each test MUST trace to an invariant, requirement, acceptance
criterion, failure mode, or compatibility risk. Do not add tests only to satisfy an
arbitrary coverage percentage. TDD MAY be used when the specification or user requests it.

### Checklist Format (REQUIRED)

For new rows use one physical line starting at column one with `- [ ]`, unique uppercase T and 3–63 digits, optional `[P]` then required `[US1]` style marker for story tasks only, then instruction. Separate prefix elements by single ASCII spaces. Allocate fresh sequential IDs in prerequisite order. Use unique H2 headings like `## Phase 1: Setup` (1–9999 without leading zeros, nonempty title). H1 or another H2 ends membership. Nest details at H3–H6. Respect 512 tasks, 64 dependencies per task and 8192 UTF-8 bytes per instruction including suffixes.

Give the action, exact existing or explicitly planned new file paths verified against the repository and plan, observable criteria and resolving source references in ordinary prose. Cite relevant requirement, risk, contract, decision or ADR and story acceptance IDs. No invented metadata. End with exactly one `(depends: none)` for no prerequisites or one list such as `(depends: T001, T002)`, then one validation declaration. Express actual prerequisites including across phases. Number populated phases consecutively from 1. Reject forward cross-phase dependencies. Forward same-phase references can warn. Prefer prerequisites first for readability. Reject unknown IDs, self-links, duplicate references and cycles. Match the prose graph.

Use [P] only for independent opportunities with different files, no resource conflicts and no incomplete dependency. Serialize shared edits. [P] never overrides prerequisites or grants concurrency. Checkbox state is discarded from the canonical definition and proves neither completion nor acceptance. The supervisor selects sequentially using verified completions, dependencies and ordinal, and controls phase pauses and authorized continuation. Headings alone confer no readiness. RunTask covers exactly one selected product task. Inspect neighbors for context only. Passing checks cannot authorize adjacent work, acceptance, commits or advancement. Only the dedicated authorized commit stage can commit reviewed work.

Illustrative synthetic plan, replace with actual work:

## Phase 1: User Story 1 – Empty results

- [ ] T001 [P] [US1] Show the existing default FR-001 empty label in web/src/Results.tsx when the query returns zero rows (depends: none) (validation: web-typecheck)
- [ ] T002 [P] [US1] Define the FR-001 empty-state color in web/src/theme.ts and verify the existing contrast test measures at least 4.5:1 (depends: none) (validation: web-test-unit)
- [ ] T003 [US1] Test AC-US1-001 in web/tests/results.spec.ts and assert the themed label appears on zero rows and disappears after a match (depends: T001, T002) (validation: web-browser)

## Validation for new work

Require one `(validation: web-typecheck; web-test-unit)` style list of 1–16 distinct applicable identities separated by semicolons. Verify against ordinary-checks-v1 in agent-orchestration/src/workspace/task-named-commands-authority.ts and its resolver. Historical omission or repeated entries may pass admission. Never rely on fallback, arbitrary shell prose, no-ops or scope metadata. Include all applicable checks, also describe required policy gates and evidence that named checks do not cover. If no applicable identity exists or required validation cannot be expressed, stop and report the gap for owner resolution.

Fixed names include web-typecheck, web-test-unit, web-build, web-browser, web-browser-firebase-session, ao-test-unit, ao-check, ao-typecheck, cargo-fmt-check, cargo-check, cargo-clippy, cargo-workspace-test and quickstart-run. Verify specialized legacy entries directly before use. Cargo forms are `cargo-test:target[:filter]` (lewo_tests), `cargo-package-test:pkg:target[:filter]` and `cargo-package-filter:pkg:filter`. Brackets denote optional syntax only. Use lewo_tests, account_policy or api_runtime and real targets and filters matching `[a-z][a-z0-9_]*`.

## Task Size (REQUIRED for Temporal execution)

Size for independent execution, review and verification. File, line and character counts are heuristics. Avoid artificial microtasks. Every task MUST:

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

## Task Organization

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
   - Apply only for affected contracts. Honor justified N/A and an accepted ADR naming alternative authority where TypeSpec is inadequate.
   - Map each canonical TypeSpec contract to the user story it serves
   - One concern can span multiple files. Under .agent/policies/contracts.md (RV-CONTRACT-003, 007 and 008), keep the canonical edit and all required tracked derivatives in one atomic task. Required generated updates belong to that concern. File and line heuristics never justify splitting it. Narrow the contract change instead. Each task must be independently reviewable and committable with mandatory gates satisfied.
   - After every TypeSpec change require the authoritative regeneration and drift gate in that task. Record `passed` and `output_ref` separately from ordinary validation identities. Named checks alone cannot prove regeneration. Report unavailable gates or missing evidence as blockers. Never invent a check.
   - Forbid generated-only changes without corresponding canonical or policy-authorized tooling/configuration changes. Never leave source and generated output divergent. Separate generation only when both project policy and the authoritative generation contract explicitly permit it. Require stable output and CI regeneration checks that fail on unexplained diffs.
   - Make schema and compatibility fixtures depend on the completed compliant contract change. Require those fixtures before affected provider and consumer implementation.
   - Encode source → pinned generation → compatibility verification → affected provider and consumer → integration tests with real dependencies per plan. Require reviewed migrations before dependent code.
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
   - Map every applicable obligation to implementation or linked validation. Skip justified N/A. Include child safety, resource ownership, performance, deployment and recovery where applicable.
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

## Organizing phases

Use this order where applicable. Omit empty phases and number actual phases consecutively for new plans. Include integration checks where needed. All required risk-based tests and story obligations must pass before story acceptance. Follow plan sequencing without assuming universal test-first development.

- **Phase 1**: Setup (project initialization)
- **Phase 2**: Foundational (blocking prerequisites - MUST complete before user stories)
- **Phase 3+**: User Stories in priority order (P1, P2, P3...)
  - Within each story: Contracts and fixtures → domain → application → adapters and clients → required validation
  - Each phase should be a complete, independently testable increment
- **Final Phase**: Cross-Story and Release Validation

Security, observability, offline correctness, accessibility, localization, and cost work
MUST remain in the story phase when required for that story's acceptance criteria.
