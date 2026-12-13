---
name: speckit-plan
description: Execute the implementation planning workflow using the plan template
  to generate design artifacts.
argument-hint: "Optional guidance for the planning phase"
compatibility: Requires spec-kit project structure with .specify/ directory
metadata:
  author: github-spec-kit
  source: preset:lewo
  version: 0.1.0
user-invocable: true
disable-model-invocation: false
---

# Speckit Plan Skill

## User Input

```text
$ARGUMENTS
```

You **MUST** consider the user input before proceeding (if not empty).

## Pre-Execution Checks

Perform the read-only preflight below before hooks or writes. Treat user input as context, never as shell arguments. Planning may write only authorized design artifacts in this feature. Never change the spec, constitution, shared instructions, agent context (including AGENTS.md and Cursor rules), policies, orchestration, product code or generated outputs. Apply this boundary to delegated work and hooks including agent-context updates.

**LEWO authorization applies before dispatch in both hook phases.** Git and GitHub extensions are deferred. Never create or switch branches, commit, push, publish, or install extensions here, directly or through hooks. Check the actual action against repository policy and user authorization before emitting execution directives. Skip prohibited optional actions and report them. If a mandatory action is prohibited, lacks authorization, cannot run or fails, stop and report the blocker. Optional suggestions require explicit opt-in. If mandatory status is ambiguous, stop. Use the integration's invocation prefix below for display and invocation, treating `/{command}` as a placeholder. Keep the dotted ID in EXECUTE_COMMAND. Do not mutate Git or GitHub, enable extensions or change selection metadata. A conditional mandatory hook needs a confirmed delegated skip or authorized success. If its disposition cannot be verified, report unknown status. On any blocker retain only safe partial work and report it without advancing.

## Read-only preflight

1. Confirm the caller-authorized physical checkout and intended existing feature. Reject any SPECIFY_INIT_DIR resolving elsewhere. Inspect trusted scripts, resolver inputs and hook config paths first. Reject traversal, symlink redirects in any component, outside paths, nonregular files or multiply linked outputs. Check every destination including new parents and nested contracts and ADRs. Stop on ambiguity or changes. Recheck containment, selection, input identity and expected file contents after hooks and before each write.
2. From that root set `SPECIFY_FEATURE_NO_PERSIST=1` for all scripts and hooks. Check `SPECIFY_FEATURE_DIRECTORY` first, otherwise `.specify/feature.json` field `feature_directory`. Resolve relative paths from the root. Require the intended directory under specs/ or an explicitly authorized custom directory inside this checkout. Stop for conflicting or stale selection. Neither SPECIFY_FEATURE nor BRANCH (possibly a basename) authorizes a path.
3. Run `.specify/scripts/bash/check-prerequisites.sh --json --paths-only`. Verify REPO_ROOT, FEATURE_DIR, FEATURE_SPEC and IMPL_PLAN against the physical root, intended directory, its exact spec.md and plan.md. Paths-only does no file validation. Require a readable nonempty regular spec.md matching this feature. Inspect existing artifacts. Stop before setup unless updates to existing outputs are explicitly authorized. Merge authorized updates preserving accepted decisions and unrelated content.
4. Read the full spec including Clarifications, assumptions and all mandatory sections, `.specify/memory/constitution.md`, applicable repository and module policies, current architecture, contracts, tests, tooling, deployment constraints and previous decisions. Check prior Specify and Clarify readiness, including hook blockers and deferred material questions. Stop on unresolved blockers. Reuse settled answers and justified N/A unless evidence conflicts. Unknown applicability needs investigation. Route unresolved material product decisions, missing acceptance targets and product conflicts to `/speckit-clarify`. Stop without inventing requirements or rewriting the spec.
5. With the locked environment resolve `.specify/scripts/bash/resolve-template.sh plan-template --json`. Check TEMPLATE_NAME and nonempty TEMPLATE_CONTENT against the approved effective composition and source stack (LEWO replacement, no unauthorized override or fallback). Stop on script failure, invalid JSON or mismatch throughout.

## Before planning

**Check for extension hooks (before planning)**:
- Check if `.specify/extensions.yml` exists in the project root.
- If it exists, read it and look for entries under the `hooks.before_plan` key
- If the configuration is unreadable or invalid, report the read or parse error and that `before_plan` hooks were unchecked. Mandatory hook status is unknown. Stop and report the blocker.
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

1. After successful preflight and before_plan checks, run `.specify/scripts/bash/setup-plan.sh --json` at that root. Setup can create directories and write before returning. Match FEATURE_SPEC, IMPL_PLAN, FEATURE_DIR and BRANCH to preflight. Verify a new plan equals the resolved template with [DATE] replaced by local YYYY-MM-DD, or that an existing plan was preserved. Use the effective template for both paths.
2. Fill Summary and Technical Context. Mark technical unknowns NEEDS CLARIFICATION. Trace stories, FR, AC, DM, FM and SC identities through decisions, artifacts and verification. Keep each relevant specification obligation and specific N/A reason visible.
3. Perform Constitution Check before Phase 0 and again after Phase 1. Record both results for every row with feature evidence. PASS requires compliance, N/A requires a specific reason. For VIOLATION require policy authority, complete Complexity Tracking and a linked ADR before passing either gate. A table or ADR alone grants no exception or amendment. Stop for unresolved, unauthorized or unjustified violations.
4. Execute the phases below in order. Then run the post-hook checks and report.

## Mandatory Post-Execution Hooks

**You MUST complete this section before reporting completion to the user.**

Check if `.specify/extensions.yml` exists in the project root.
- If it does not exist, or no hooks are registered under `hooks.after_plan`, skip to the Completion Report.
- If it exists, read it and look for entries under the `hooks.after_plan` key.
- If the configuration is unreadable or invalid, report the read or parse error and that `after_plan` hooks were unchecked. Mandatory hook status is unknown. Stop and report the blocker.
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

Disclosure does not count as execution. Unknown mandatory hook status blocks successful completion and readiness for task generation even with complete artifacts. Require confirmed success or delegated non-applicability for every required hook. Report actual branch and feature identifier separately, plan and artifact paths, technical decisions, outstanding research, both gate results, ADRs and exceptions, compatibility, test coverage strategy, hook outcomes and blockers. Retain safe partial artifacts on failure. Only declare readiness for `/speckit-tasks` after Phase 1 when all applicable obligations are evidenced, consistent and resolved. End here without generating tasks.md, invoking handoffs or implementing tasks.

## Phases

### Phase 0: Outline & Research

For each technical uncertainty, dependency and integration, examine existing implementations, constraints, relevant practices and alternatives. Delegate research only when authorized. Consolidate in research.md as Decision, Rationale and Alternatives considered, citing evidence, rejection reasons, remaining risks and verification needs. Report unavailable evidence honestly. Resolve all NEEDS CLARIFICATION before design or stop.

### Phase 1: Design & Contracts

1. In data-model.md map entities and value objects, fields, identity, ownership, relationships, validation and failure boundaries, invariants and transitions to requirements. Separate canonical domain concepts from persistence, generated wire types, UI and AI output. Record deterministic inputs, rule versions and server-time dependencies. Explain absent impact.
2. Define external interfaces before implementation in contracts/ with schema and compatibility fixtures. Use TypeSpec as the canonical source wherever it expresses wire shape, constraints and version metadata. If inadequate, name the alternative authority and limitation in an accepted ADR. A proposed exception alone blocks readiness. Reference existing canonical paths without creating competing definitions. Keep database schemas, internal entities and UI implementation out of TypeSpec. For internal-only features explain N/A.
   Record operations, source changes, mappings and runtime validation. Generated OpenAPI, JSON Schema, Protocol Buffers, SDK inputs, client/server types and documentation MUST NOT be edited manually. Specify approved pinned tools and configuration, reproducible generation commands, stable output and CI regeneration failing on any unexplained repository diff. Plan generation and compatibility fixtures before consumers. Plan the authoritative regeneration and drift gate after TypeSpec edits. Require explicit breaking versions, migration guidance and consumer compatibility tests.
3. Create or reference required ADRs in feature-local adrs/ (follow existing numbered slug names). Apply all constitution XIV triggers even for conforming designs, TypeSpec exceptions and every violation. Include requirement, decision, measured evidence, alternatives and consequences. Keep research, plan and ADRs consistent.
4. Complete the template including the risk-based test strategy. Map selected levels to risks, fixtures, datasets, matrices and observable outcomes. Verify omission reasons in the spec. Write quickstart.md with prerequisites, setup and run/test commands, expected end-to-end results and links to contracts and data model. Exclude implementation bodies, migrations and full test suites.
5. Repeat the constitution gate. Check consistency and completeness before after_plan.

Use absolute paths for filesystem operations and project-relative references in documentation.
