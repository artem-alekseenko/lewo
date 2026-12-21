---
name: speckit-clarify
description: Identify underspecified areas in the current feature spec by asking up
  to 5 highly targeted clarification questions and encoding answers back into the
  spec.
argument-hint: "Optional areas to clarify in the spec"
compatibility: Requires spec-kit project structure with .specify/ directory
metadata:
  author: github-spec-kit
  source: preset:lewo
  version: 0.1.0
user-invocable: true
disable-model-invocation: false
---

# Speckit Clarify Skill

## User Input

```text
$ARGUMENTS
```

You **MUST** consider the user input before proceeding (if not empty).

## Pre-Execution Checks

Before reading project files or dispatching hooks, verify the caller-authorized physical checkout and the feature as in step 1. Reject symlink redirects in any component, paths outside that checkout and unsafe or multiply linked write targets. Recheck identity, selection and unchanged inputs after hooks and before each write. Stop on any mismatch.

**LEWO authorization applies before dispatch in both hook phases.** Git and GitHub extensions are deferred. Never create or switch branches, commit, push, publish, or install extensions here, directly or through hooks. Check the actual action against repository policy and user authorization before emitting execution directives. Skip prohibited optional actions and report them. If a mandatory action is prohibited, lacks authorization, cannot run or fails, stop and report the blocker. Optional suggestions require explicit opt-in. Use the integration's invocation prefix below for display and invocation, treating `/{command}` as a placeholder. Keep the dotted ID in EXECUTE_COMMAND. Do not mutate Git or GitHub, enable extensions or change selection metadata. A conditional mandatory hook needs a confirmed delegated skip or authorized success. If its disposition cannot be verified, report unknown status. On any blocker retain only safe partial work and report it without advancing.

**Check for extension hooks (before clarification)**:
- Check if `.specify/extensions.yml` exists in the project root.
- If it exists, read it and look for entries under the `hooks.before_clarify` key
- If the configuration is unreadable or invalid, report the read or parse error and that `before_clarify` hooks were unchecked. Mandatory hook status is unknown. Apply the Completion Report blocker below.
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

Goal: Detect and reduce ambiguity or missing decision points in the active feature specification and record the clarifications directly in the spec file.

Clarify requirements before architecture planning. If the user skips clarification, warn of downstream rework risk and report the skipped assessment. Never infer readiness from a skip. Do not produce plans, tasks, code, database schemas or workflow changes. Record implementation constraints only when authoritative or explicitly accepted as necessary.

Execution steps:

1. Perform this check once before the pre-hooks. Establish the intended existing feature from caller context. Inspect the trusted prerequisite script and its inputs before running it. Use `SPECIFY_FEATURE_DIRECTORY` first, otherwise `.specify/feature.json` field `feature_directory`. Relative paths are rooted at the checkout. Require a feature under `specs/` or an explicitly authorized custom feature within this checkout. Stop for clarification of stale, conflicting or uncertain selection. Never infer permission from metadata alone.
   - Run `.specify/scripts/bash/check-prerequisites.sh --json --paths-only` at that root. Preserve `SPECIFY_FEATURE_NO_PERSIST` and paths-only no-persist behavior. Abort on failure or invalid JSON. Verify `REPO_ROOT`, `FEATURE_DIR` and `FEATURE_SPEC` against the physical root, intended directory and its exact `spec.md`. Neither `BRANCH` (possibly just a basename) nor `SPECIFY_FEATURE` selects the directory. Ignore `IMPL_PLAN` and `TASKS`.
   - Paths-only does not validate files. Require an existing readable nonempty feature specification matching the intended subject. Reject invalid state before mutation. Apply the same containment checks to the optional checklist and hook configuration.

2. **IF EXISTS**: Load `.specify/memory/constitution.md` for project principles and governance constraints. Inspect applicable repository policies, governing contracts and the active spec template. Read the complete spec including earlier Clarifications and acceptance criteria. Exclude questions settled by authoritative sources. Do not reopen accepted decisions or justified N/A without a concrete conflict or explicit user request. Surface conflicts without overriding binding constraints.

3. Load the current spec file. Perform a structured ambiguity & coverage scan using this taxonomy. For each category, mark status: Clear / Partial / Missing. Produce an internal coverage map used for prioritization (do not output raw map unless no questions will be asked).

   Functional Scope & Behavior:
   - Core user goals & success criteria
   - Explicit out-of-scope declarations
   - User roles / personas differentiation

   Domain & Data Model:
   - Entities, attributes, relationships
   - Identity & uniqueness rules
   - Lifecycle/state transitions
   - Separation of canonical domain, persistence, wire, UI, and AI concepts
   - Deterministic inputs, rule versions, and server-time rules
   - Data volume / scale assumptions

   Interaction & UX Flow:
   - Critical user journeys / sequences
   - Error/empty/loading states
   - Web, native Android, and native iOS impact
   - Accessibility and localization requirements

   Non-Functional Quality Attributes:
   - Performance (workload, percentile, threshold, measurement window)
   - Scalability (horizontal/vertical, limits)
   - Reliability & availability (uptime, recovery expectations)
   - Observability (logs, bounded metric labels, traces, correlation, alerts)
   - Security, privacy, consent, and child-safety impact
   - AI, media, infrastructure cost, attribution, and measurable budgets
   - Compliance / regulatory constraints (if any)

   Integration & External Dependencies:
   - External services/APIs and failure modes
   - Data import/export formats
   - Canonical TypeSpec sources, pinned generation inputs, stable generated output, and CI regeneration checks
   - Protocol, schema, consumer compatibility, and versioning assumptions
   - AI provider neutrality, structured output, validation, and evaluation gates

   Failure Modes & Recovery:
   - Negative scenarios
   - Rate limiting / throttling
   - Conflict resolution (e.g., concurrent edits)
   - Offline operation IDs, idempotency, synchronization, caches, and expiry
   - Server-time and client-time handling

   Constraints & Tradeoffs:
   - Technical constraints (language, storage, hosting)
   - Explicit tradeoffs or rejected alternatives
   - Data, contract, content, client, deployment, and rollback migrations
   - Container lifecycle and immutable deployment requirements

   Terminology & Consistency:
   - Canonical glossary terms
   - Avoided synonyms / deprecated terms

   Completion Signals:
   - Acceptance criteria testability
   - Measurable Definition of Done style indicators
   - Risk-based test strategy mapped to requirements and failure modes
   - Required fixtures, datasets, and compatibility matrices

   Misc / Placeholders:
   - TODO markers / unresolved decisions
   - Ambiguous adjectives ("robust", "intuitive") lacking quantification

   Also assess each mandatory impact section against its template fields:
   - Domain invariants, learning subject and LearningUnit readiness
   - Authentication, authorization, ownership, validation, abuse controls, retention, deletion, export, redaction, voice, prompt data, parent and teacher access, separate child threat and privacy analyses
   - Backend and client ownership, supported capabilities and fallback behavior
   - AI generation, canonical data boundary, deterministic pre-judge checks, dataset version, sample size, false-acceptance limit, operation records and paid-operation attribution
   - Feature flags, experiment eligibility, exclusions, sticky assignment, render-time exposure, guardrails, approvals and rollout or stop conditions

   Distinguish applicable and specified, applicable but unresolved, unknown applicability, and explicitly N/A with a reason. Unknown applicability is never N/A. Keep all mandatory assessments. Treat missing assessments as gaps even if the section contains text.

   For each category with Partial or Missing status, add a candidate question opportunity unless:
   - Clarification would not materially change implementation or validation strategy
   - The item is specifically about implementation method, tech-stack comparison, or task breakdown (note internally)

4. Generate (internally) a prioritized queue of candidate clarification questions (maximum 5). Do NOT output them all at once. Apply these constraints:
    - Maximum of 5 total questions across the whole session.
    - Each question must be answerable with EITHER:
       - A short multiple‑choice selection (2–5 distinct, mutually exclusive options), OR
       - A one-word / short‑phrase answer (explicitly constrain: "Answer in <=5 words").
    - Only include questions whose answers materially impact architecture, data modeling, task decomposition, test design, UX behavior, operational readiness, or compliance validation.
    - Ensure category coverage balance: attempt to cover the highest impact unresolved categories first; avoid asking two low-impact questions when a single high-impact area (e.g., security posture) is unresolved.
    - Exclude questions already answered, trivial stylistic preferences, or plan-level execution details (unless blocking correctness).
    - Favor clarifications that reduce downstream rework risk or prevent misaligned acceptance tests.
    - If more than 5 categories remain unresolved, select the top 5 by (Impact * Uncertainty) heuristic.

5. Sequential questioning loop (interactive):
    - A recommendation is not acceptance. Only explicit user answers count. Never fill material gaps by default.
    - Present EXACTLY ONE question at a time.
    - **Question writing quality (applies to every question, MC or short-answer):**
       - Lead with `**Question:**` followed by a full interrogative that ends with `?`. The question text before the `?` must make sense on its own.
       - NEVER use a topic label, section heading, or requirement id as the question itself. For example, `Acceptance device/runtime matrix (FR-023)` is INVALID — it is a label, not a question.
       - After the `?`, the only permitted suffix is an optional parenthesized requirement/question id. Exact format: `**Question:** <interrogative>?` or `**Question:** <interrogative>? (FR-023)`. Never put the id before the `?`, and never use the id (alone or with a topic label) as the whole prompt.
       - Immediately after the question line, add one plain-language "Why it matters" sentence (the stake for acceptance or shipping) before the recommendation/options.
       - Use everyday wording; introduce jargon only if defined in the same sentence. Self-check: a reader who does not know Spec Kit must be able to answer from the Question line alone. Terse is fine; cryptic labels are not.
    - For multiple‑choice questions:
       - **Analyze all options** and determine the **most suitable option** based on:
          - Best practices for the project type
          - Common patterns in similar implementations
          - Risk reduction (security, performance, maintainability)
          - Alignment with any explicit project goals or constraints visible in the spec
       - Present your **recommended option prominently** at the top with clear reasoning (1-2 sentences explaining why this is the best choice).
       - Format as: `**Recommended:** Option [X] - <reasoning>`
       - Then render all options as a Markdown table:

       | Option | Description |
       |--------|-------------|
       | A | <Option A description> |
       | B | <Option B description> |
       | C | <Option C description> (add D/E as needed up to 5) |
       | Short | Provide a different short answer (<=5 words) (Include only if free-form alternative is appropriate) |

       - After the table, add: `You can reply with the option letter (e.g., "A"), accept the recommendation by saying "yes" or "recommended", or provide your own short answer.`
    - For short‑answer style (no meaningful discrete options):
       - Provide your **suggested answer** based on best practices and context.
       - Format as: `**Suggested:** <your proposed answer> - <brief reasoning>`
       - Then output: `Format: Short answer (<=5 words). You can accept the suggestion by saying "yes" or "suggested", or provide your own answer.`
    - After the user answers:
       - If the user replies with "yes", "recommended", or "suggested", use your previously stated recommendation/suggestion as the answer.
       - Otherwise, validate the answer maps to one option or fits the <=5 word constraint.
       - If ambiguous, ask for a quick disambiguation (count still belongs to same question; do not advance).
       - Once satisfactory, integrate and validate immediately per steps 6–7 before asking again. Reassess remaining questions in light of each decision.
    - Stop asking further questions when:
       - All critical ambiguities resolved early (remaining queued items become unnecessary), OR
       - User signals completion ("done", "good", "no more"), OR
       - You reach 5 asked questions.
    - Never reveal future queued questions in advance.
    - If no valid questions exist at start, skip the loop and report actual coverage and any remaining blockers.

6. Integration after EACH accepted answer (incremental update approach):
    - Maintain in-memory representation of the spec (loaded once at start) plus the raw file contents.
    - For the first integrated answer in this session:
       - Ensure a `## Clarifications` section exists (create it just after the highest-level contextual/overview section per the spec template if missing).
       - Under it, create (if not present) a `### Session YYYY-MM-DD` subheading for today.
    - Append a bullet line immediately after acceptance: `- Q: <question> → A: <final answer>`.
    - Then immediately apply the clarification to the most appropriate section(s):
       - Scope, behavior and roles → Requirements / Functional Requirements and User Scenarios & Testing (stories and acceptance scenarios).
       - Entities, relationships and invariants → Key Entities and Domain Model Impact. Keep canonical concepts separate from persistence, wire, UI and AI representations.
       - API, schema, client compatibility and versions → Contract and Compatibility Impact.
       - Offline operation, conflicts, idempotency, synchronization, caches and time → Offline Behavior. Reflect state rules in Domain Model Impact.
       - Authorization, ownership, consent, child protection and data rights including retention → Security, Privacy, and Child Safety.
       - Logs, metrics, alerts and traces → Observability Requirements.
       - AI evaluation, generation, paid-operation attribution and budgets → AI and Infrastructure Cost Impact.
       - Eligibility, assignment, exposure and rollout flags → Experiment Impact.
       - Platform access, language and locale → Accessibility and Localization for each affected platform.
       - Risk, fixtures and evidence → Test Strategy. Data, contract, client, deployment and rollback changes → Migration Requirements.
       - Performance and other thresholds → relevant impact sections and Success Criteria / Measurable Outcomes with workload, percentile, threshold and window as applicable.
       - Negative flows → Failure Modes with trigger, required behavior, data integrity, retry or fallback and user-visible result.
       - Terminology conflict → Normalize term across spec; retain original only if necessary by adding `(formerly referred to as "X")` once.
    - History alone is insufficient. Update normative sections, dependent requirements, acceptance criteria and test links as needed. Preserve existing IDs and history. Record changed applicability with reasons. Repair missing template sections when necessary. Use references instead of competing copies. If integration fails, report the pending decision and block readiness.
    - If the clarification invalidates an earlier ambiguous statement, replace that statement instead of duplicating; leave no obsolete contradictory text.
    - Save the spec file AFTER each integration to minimize risk of context loss (atomic overwrite).
    - Preserve formatting: do not reorder unrelated sections; keep heading hierarchy intact.
    - Keep each inserted clarification minimal and testable (avoid narrative drift).

7. Validation (performed after EACH write plus final pass):
   - Clarifications session contains exactly one bullet per accepted answer (no duplicates).
   - Total distinct questions asked ≤ 5, including unanswered questions.
   - Updated sections contain no lingering vague placeholders the new answer was meant to resolve.
   - No contradictory earlier statement remains (scan for now-invalid alternative choices removed).
   - Markdown structure valid; allow only necessary template headings and `## Clarifications`, `### Session YYYY-MM-DD`.
   - Terminology consistency: same canonical term used across all updated sections.

8. Verify saved decisions in `FEATURE_SPEC`. Avoid rewriting unchanged content.

9. **Re-validate Spec Quality Checklist** (if it exists):
   - Check if `FEATURE_DIR/checklists/requirements.md` exists.
   - If it does NOT exist, skip this step silently.
   - If it exists:
     1. Read the checklist file.
     2. Identify all GitHub task-list checkbox lines — lines matching `- [ ]`, `- [x]`, or `- [X]` (case-insensitive, tolerant of leading whitespace for nested items) outside of code fences. Ignore all other content (headings, notes, non-checkbox bullets, metadata).
     3. For each checkbox line, record its current marker state (checked or unchecked) and item text into a before-snapshot list.
     4. Re-evaluate each checkbox item against the **updated** spec (the version just saved in step 7).
     5. For each checkbox item, update only if the checked/unchecked state actually changes:
        - If the item now passes and was unchecked: change `[ ]` to `[x]`.
        - If the item now fails and was checked: change `[x]`/`[X]` to `[ ]`.
        - If the state is unchanged: leave the marker as-is (preserve existing case to avoid cosmetic diffs).
     6. Save the updated checklist file. **Only toggle the `[ ]`/`[x]` marker portion of checkbox lines whose state changed.** All other file content — headings, metadata, notes, line ordering, whitespace — must remain unchanged to avoid noisy diffs.
     7. Compare the before-snapshot with the current state to compute three lists for the Completion Report:
        - **Newly passing**: items that changed from unchecked to checked.
        - **Regressions**: items that changed from checked to unchecked.
        - **Still unchecked**: items that remain unchecked.
     8. Record the before/after pass counts as checked/total checkbox items (e.g., "12/16 → 15/16 items passing").

Behavior rules:

- If no meaningful ambiguities found (or all potential questions would be low-impact), respond: "No critical ambiguities detected worth formal clarification." and assess readiness below.
- If spec file missing, instruct user to run `/speckit-specify` first (do not create a new spec here).
- Never exceed 5 total asked questions (clarification retries for a single question do not count as new questions).
- Avoid speculative tech stack questions unless the absence blocks functional clarity.
- Respect user early termination signals ("stop", "done", "proceed").
- If no questions asked due to full coverage, output a compact coverage summary (all categories Clear) then assess readiness below.
- If quota reached with unresolved high-impact categories remaining, explicitly flag them under Deferred with rationale.

Context for prioritization: $ARGUMENTS

## Mandatory Post-Execution Hooks

**You MUST complete this section before reporting completion to the user.**

Check if `.specify/extensions.yml` exists in the project root.
- If it does not exist, or no hooks are registered under `hooks.after_clarify`, skip to the Completion Report.
- If it exists, read it and look for entries under the `hooks.after_clarify` key.
- If the configuration is unreadable or invalid, report the read or parse error and that `after_clarify` hooks were unchecked. Mandatory hook status is unknown. Apply the Completion Report blocker below.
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

Report completion (after questioning loop ends or early termination):
- Count questions asked, answers explicitly accepted and decisions integrated separately. Identify unanswered questions and pending integrations.
- Path to updated spec.
- Sections touched (list names).
- Spec quality checklist status (if `FEATURE_DIR/checklists/requirements.md` was re-validated): show before/after pass counts (e.g., "Spec Quality Checklist: 12/16 → 15/16 items passing") and list any items that changed state — both newly checked (unchecked → checked) and any regressions (checked → unchecked). If any items remain unchecked, list them as areas needing attention.
- Show a coverage table for every category. Use Clear for already sufficient, Resolved for addressed gaps, Deferred for quota overflow or implementation method, technology comparison or task breakdown, and Outstanding for remaining unanswered gaps including early stops. List mixed issues separately with rationale and materiality. Quota-deferred material issues remain outstanding for readiness.
- Report both hook phases and blockers. Disclosure does not count as execution. Unknown mandatory hook status blocks successful completion and readiness for planning even with a complete checklist. The same applies to prohibited, unauthorized, unavailable or failed mandatory hooks.
- Distinguish session end from planning eligibility. Never infer resolution from the question limit. If material decisions, applicable requirements, assessments, integration, checklist or hook blockers remain, identify what must be resolved and recommend revision and `/speckit-clarify` again before planning. Otherwise suggest `/speckit-plan`. Never automatically start planning.

## Done When

- [ ] Spec ambiguities identified and clarifications integrated into spec file
- [ ] Spec quality checklist re-validated against updated spec (if `FEATURE_DIR/checklists/requirements.md` exists)
- [ ] Extension hooks dispatched or skipped according to the rules in Mandatory Post-Execution Hooks above
- [ ] Completion reported to user with questions answered, sections touched, checklist status, and coverage summary
