# ADR 0011: Constitution 3.0.0

- **Status**: Accepted by the owner (2026-12-26)
- **Related**: `.specify/memory/constitution.md`; `specs/031-current-state-baseline/constitution-review.md` P1, Q1 and Q2

## Decision and rationale

1. **Principle III.** Vocabulary and learning screens may be client-owned screens over a data API. The vocabulary pages already work this
   way. Onboarding and screens with an experiment on their structure stay backend-driven.
2. **Principle XV.** Knowledge kept only while a source confirms it needs no fixed period. The rule of removal is ADR 0003 section 8.
3. **Governance.** Small direct changes of the development tooling need tests but no specification, plan or tasks.
4. **Principle XIII is unchanged.** Android and iOS clients stay a requirement for a later stage.

## Impact and version

The version is MAJOR, because Principle III is redefined. Existing artifacts stay compliant and nothing has to be migrated. A new
specification states which of its screens are backend-driven.
