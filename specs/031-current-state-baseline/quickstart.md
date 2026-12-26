# Acceptance and operator steps

A step marked **owner** needs the owner's own approval at that time. On 2026-12-26 the owner approved steps 6 to 8, the push and the release in
advance.

1. Create the local tag `before-031-baseline`. Pushing it: **owner**.
2. Run the campaign of [tasks.md](tasks.md). Run the full Rust, web and quickstart suites.
3. **Owner**: answer `coverage/differences.md` and the constitution review. Apply the answers.
4. Reduce the orchestrator by [orchestrator.md](orchestrator.md). It ends with the module `DEV` and the coverage tables of 002, 003 and 007.
5. **Owner**: accept the complete coverage table.
6. In one commit delete `specs/001` to `specs/030`, the fixture `migrations-before-031`, `initial_schema.rs` and `specification_coverage.rs`.
   Search the tree for paths of deleted files; only code comments covered by L2 may name old tasks. Run all suites again.
7. **Owner**: recreate `test.lewo.app` by the runbook. Check sign-in with a browser that holds old data, onboarding, lookup, saving a word,
   `/ready`, the end of the beta, the import report and `language-leftovers.sql`. Rehearse the way back once.
8. **Owner**: release and recreate `lewo.app` by the runbook. The count of accounts goes to the owner before the erasure.
