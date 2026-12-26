# Research: Current State Baseline

Read on revision `cc87f126`. Nothing here was run against a database: Docker was not running.

- **R1 Ledger.** `composition/migrate.rs` sets `ignore_missing(false)` and `/ready` compares the applied versions with the embedded ones.
  An old database therefore stops the new image. T011 proves that nothing is changed before the stop.
- **R2 Order.** Versions are sorted over all modules: 1xxx identity, 2xxx profile, 3xxx onboarding, 4xxx roles, 5xxx account policy, 6xxx
  knowledge, 7xxx learning. Grants of 4xxx name tables of 1xxx to 3xxx and the ledger. One file per band keeps this order: 7 files.
- **R3 Seeds.** 3004 and 3005 seed the feature and the draft experiment, 5001 the end of the open beta (2026-12-30T21:00:00Z), 6001 the
  source declaration. The release receiver requires the experiment row.
- **R4 Tests tied to old steps.** `knowledge_migrations`, `learning_migrations`, `profile_migration_smoke`, `isolated_document_origin` and
  `session_document_repository_t119` name versions. `knowledge_previous_image` tests only a previous image.
- **R5 Contracts.** About 60 files outside `specs/` name the contract directories of 001, 004 and 018, among them the Containerfile, CI,
  `verify-generated.sh` and the web tests. The gate `contracts-verify-generated` calls the script by its path, which stays.
- **R6 Requirements.** The old specifications define about 580 identifiers of the kinds FR, DM and FM, 188 of them for the orchestrator (002 and
  003). 007, 010, 013, 014 and 015 have none and get a row per normative statement.
- **R7 Evidence paths.** The coverage test checks that evidence exists. Moves of contracts and migrations therefore come before the
  specification is written.
- **R8 Checks for documents.** Temporal accepts a closed list of checks and none reads Markdown. A Rust test of `lewo_tests` checks the
  coverage tables and runs as `cargo-test:specification_coverage`.
- **R9 Orchestrator.** 14 different `patched` names were found. Nothing under `deploy/production` was applied to a server, as its README says.
