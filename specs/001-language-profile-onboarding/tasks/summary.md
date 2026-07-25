## Task Count Summary

| Phase | Tasks | Count |
|-------|-------|------:|
| 1 Repository, Crate Manifests, and Minimal Binary Skeleton | T001–T013 | 13 |
| 2 Pre-Implementation Dependency Gates with Standalone Probes | T014–T024 | 11 |
| 3 Runnable Test Package and Quickstart Filter Registry | T025–T030 | 6 |
| 4 TypeSpec Consumer and Generated-Contract Validation | T031–T034 | 4 |
| 5 Module Layers and Architecture Enforcement | T035–T040 | 6 |
| 6 Runtime Building Blocks (Config, Pools, Router Shell) | T041–T046 | 6 |
| 7 PostgreSQL Migrations, Roles, and Migration Runner Binary | T047–T053 | 7 |
| 8 Language Catalogue Bootstrap (Repository Before Import) | T054–T064 | 11 |
| 9 Firebase Verification and Auth Middleware | T065–T070 | 6 |
| 10 Identity Persistence Adapters, Digest Crypto, and Policy-Principal Port | T071–T082 | 12 |
| 11 ProductUser Resolution, Lifecycle Authorization, and Identity Audit Wiring | T083–T093 | 11 |
| 12 LanguageSet Domain, Profile Digests, Mutation, Compaction, and Profile Audit Wiring | T094–T118 | 25 |
| 13 Guided Baseline Screen Workflow (No Experiment Extension) | T119–T146 | 28 |
| 14 Experiment Extension: Assignment, Timing Anchors, and Extended Composition | T147–T156 | 10 |
| 15 Onboarding Event Ingestion, Event Digest, and Exposure Classification | T157–T168 | 12 |
| 16 Profile Outbox Protocol, Completion Projection, and Experiment Decision Lifecycle | T169–T185 | 17 |
| 17 Authenticated Web Token Provider Boundary | T186–T189 | 4 |
| 18 Vue Application Shell, Renderer, Resolve Client, and Submit Orchestration | T190–T224 | 35 |
| 19 Account-Partitioned Offline Store and Service Worker | T225–T235 | 11 |
| 20 Accessibility, Localization, and Browser/AT Procedure Preparation | T236–T245 | 10 |
| 21 Event-Route Limits Extension and Rate-Limit Verification | T246–T249 | 4 |
| 22 Export/Deletion Adapters, Module Retention Ownership, Observability, and Final Runtime Composition | T250–T283 | 34 |
| 23 Container, Compose, Collector, Recovery Tooling, and Separated Capacity Evidence | T284–T297 | 14 |
| 24 CI Workflow and Security Scanning | T298–T306 | 9 |
| 25 Cross-Story Acceptance Evidence Execution | T307–T324 | 18 |
| 26 External Rollout Gates and Release Evidence | T325–T332 | 8 |
| **Total** | **T001–T332** | **332** |

**By user story (story-labeled tasks only)**: US1 44 · US2 3 · US3 89 · US4 15 · US5 15

**`[P]` tasks**: 122

**Test discovery/filtering strategy**: exact quickstart leaf-function prefixes; `deploy/scripts/verify-quickstart-filters.sh --list` performs one `cargo test --locked --workspace -- --list` preflight, fails on zero valid members, substring collisions, or ambiguous multi-prefix membership, and `--run` executes the real filtered suites only after collision-free discovery.

**Guided backend**: `backend/crates/api_runtime/src/composition/guided_application.rs` + `backend/crates/api_runtime/src/bin/guided_server.rs` via `cargo run -p api_runtime --bin guided_server`.

**Migration / catalogue-import executables**: `backend/crates/api_runtime/src/bin/migrate.rs`, `backend/crates/api_runtime/src/bin/import_catalogue.rs`.
