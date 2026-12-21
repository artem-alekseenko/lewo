---
description: "Task list template for feature implementation"
---

# Tasks for [FEATURE NAME]

Replace the entire synthetic example, including paths, references and checkpoints.
Use the selected feature's spec.md and plan.md plus applicable research.md,
data-model.md, contracts/, adrs/ and quickstart.md. Stop for unresolved material
inputs. Preserve authorized existing IDs and frozen definitions.

## Authoring notes

- Use one physical checklist line per concern with a unique T ID (at least
  three digits), optional [P], then [USn] only and always for story work.
  Use exact planned file paths, resolving source references and 1–3 checkable
  acceptance criteria in the instruction. Cite data-model.md and Entity.field
  for each constrained field. Aim for 1–6 files, roughly ≤300 non-test lines
  and under ~450 characters excluding dependency and validation suffixes.
- Declare exactly one dependency list (none or comma-separated valid IDs,
  no repeats, self-links or cycles) and one semicolon-separated list of
  applicable authorized validation identities. No scope declarations.
  Report validation gaps. Checkbox state and phase headings grant no authority.
- Use numbered Phase headings as shown. Include setup and foundations where
  needed, then one phase per story by priority, with goals and measurable
  independent checkpoints. Reserve final checks for genuine shared risks.
  Map each applicable spec and plan obligation to work or linked validation.
  Omit justified N/A and out-of-scope clients.
- Trace required risk-based tests to requirements, invariants, acceptance
  criteria, failures or compatibility risks. Use the plan's sequencing.
  All required tests and cross-cutting work must pass before story acceptance.
  Include applicable offline, security, child safety, privacy, observability,
  performance, AI quality, paid attribution, experiments, accessibility,
  localization, migration and recovery work in the owning story.
- Keep domain, persistence and generated wire models separate. Schedule
  reviewed migrations before dependent code. Use TypeSpec for external
  contracts unless an accepted ADR establishes another authority. Require
  pinned generation, stable output and CI regeneration with no unexplained
  diff. Never edit generated files manually. Verify compatibility before
  consumers. Named checks do not replace regeneration and drift evidence.
  Keep canonical changes and required tracked derivatives in one atomic task
  even when they exceed sizing heuristics. Require the authoritative gate
  after each TypeSpec change before completing that task.

Synthetic assumptions for the example only — the pinned search generator
has one tracked derivative. The existing schema suite checks omission and
invalid types. The plan requires a clean repeat generation. All paths and
tests below are illustrative.

## Phase 1: Foundational search contract

- [ ] T001 Define optional resultCount for FR-001 in contracts/search.tsp and regenerate web/src/generated/search.ts with the pinned generator in the same change. Record passed and output_ref for the authoritative regeneration and drift gate with no repeat diff and verify web/tests/schema.test.ts accepts omission and rejects strings (depends: none) (validation: web-typecheck; web-test-unit)
- [ ] T002 Add FR-001 compatibility fixtures in web/tests/search-contract.test.ts proving both the old empty response and a zero count decode with the generated schema (depends: T001) (validation: web-test-unit)

## Phase 2: User Story 1 – Show result counts (P1)

Goal and checkpoint — AC-US1-001 shows zero for an empty search and hides
the count for legacy responses. Require the contract and browser checks.

- [ ] T003 [US1] Return resultCount in web/src/provider/search.ts for FR-001 with zero for an empty match set and the exact length otherwise (depends: T002) (validation: web-typecheck; web-test-unit)
- [ ] T004 [US1] Render resultCount in web/src/Results.tsx for AC-US1-001 showing zero and hiding an absent value (depends: T002) (validation: web-typecheck; web-test-unit)
- [ ] T005 [US1] Exercise provider and view in web/tests/results.spec.ts for AC-US1-001 and assert zero for empty matches and no badge on legacy replay (depends: T003, T004) (validation: web-browser)

## Phase 3: User Story 2 – Localize count labels (P2)

Goal and checkpoint — AC-US2-001 shows the specified singular and plural
labels in both supported locales without changing legacy rendering.

- [ ] T006 [US2] Add FR-002 count forms to web/src/locales/en.ts so one uses “result” and zero uses “results” (depends: T004) (validation: web-typecheck; web-test-unit)
- [ ] T007 [US2] Add FR-002 count forms to web/src/locales/fr.ts so one uses “résultat” and two uses “résultats” (depends: T004) (validation: web-typecheck; web-test-unit)
- [ ] T008 [US2] Test AC-US2-001 in web/tests/locales.spec.ts and verify both locales select their specified count forms and omit missing counts (depends: T006, T007) (validation: web-browser)

## Phase 4: Cross-story compatibility

- [ ] T009 Test the plan upgrade risk in web/tests/upgrade.spec.ts by switching locale across a cached legacy replay and a fresh response and verify only the fresh count appears in the new locale (depends: T005, T008) (validation: web-browser)

## Dependencies and incremental delivery

T001 → T002 unlocks provider and view. T005 verifies their integration
for the MVP. US2 needs the view. T009 covers both stories after their checks.
Recheck compatibility after each increment and retain all applicable release gates.
T003 and T004 have distinct paths but must wait for T002. T006 and T007
share the locale registry as a runtime resource. Review conflicts explicitly.
Use [P] only for independent candidates with disjoint resources and no
incomplete prerequisites. It never grants concurrent execution. Serialize
same-file changes. RunTask remains limited to one selected task.
