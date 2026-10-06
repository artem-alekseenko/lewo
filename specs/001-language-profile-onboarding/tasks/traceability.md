## Traceability and Completeness

### Quickstart Cargo filter → test-function prefix mapping

| Quickstart filter | Required test-function prefix / suites |
|-------------------|----------------------------------------|
| `contract_` | `contract_*` — TypeSpec/schema/probe/sync-failure contract suites |
| `architecture_` | `architecture_*` — module, schema/SQL, and composition boundary suites |
| `auth_` | `auth_*` — JWT trust-matrix suite |
| `identity_` | `identity_*` — policy-principal, first-access, lifecycle/conflict, two-owner, digest suites |
| `eligibility_` | `eligibility_*` — access/consent cross-product suite |
| `rate_limit_` | `rate_limit_*` — rate and input-limit suite |
| `profile_domain_` | `profile_domain_*` — role/domain invariant suite |
| `profile_postgres_` | `profile_postgres_*` — migration, catalogue bootstrap, first-save, sequential, support-change, rollback suites |
| `profile_concurrency_` | `profile_concurrency_*` — two-client race suite |
| `operation_replay_` | `operation_replay_*` — operation replay and operation-digest crypto suites |
| `operation_resurrection_` | `operation_resurrection_*` — operation resurrection suite (after compaction) |
| `screen_document_` | `screen_document_*` — capability/fallback/oversized/feature-configuration suites |
| `offline_sync_` | `offline_sync_*` — outbox claim/deliver/ack protocol suite |
| `analytics_delivery_fault_` | `analytics_delivery_fault_*` — mutation success while worker unavailable suite |
| `experiment_assignment_` | `experiment_assignment_*` — assignment/timing and experiment-config fail-safe suites |
| `exposure_timing_` | `exposure_timing_*` — online/offline/skew/forged/out-of-range exposure suite |
| `onboarding_event_idempotency_` | `onboarding_event_idempotency_*` — event idempotency and event-digest crypto suites |
| `experiment_analysis_` | `experiment_analysis_*` — outcome exclusivity and analysis decision suites |
| `observability_` | `observability_*` — metric-label prohibition suite |
| `fault_injection_` | `fault_injection_*` — mapping-conflict/sync-failure/fallback-threshold suite |
| `owner_export_` | `owner_export_*` — owner export contribution suite |
| `retention_` | `retention_*` — module cleanup/retention suite |
| `deletion_contribution_` | `deletion_contribution_*` — owner deletion contribution suite |

### Functional requirements → tasks

| Requirement family | Primary tasks |
|--------------------|---------------|
| FR-AUTH-001..011 | identity/auth phases through guided server; web token provider |
| FR-LS-001..012 | catalogue bootstrap; `ReadLanguageProfile`/`ReadCatalogue`; mutation/compaction |
| FR-SCR-001..011 | resolution services; guided composition; `screen_document_*` suites; Vue renderer |
| FR-EXP-001..017 | feature bootstrap (P13); experiment bootstrap/extension (P14); events; outbox protocol; analysis worker |
| FR-OFF-001..011 | operation digest with `AccountBindingId`; profile/operation binding persistence; screen-resolution copied binding; IndexedDB partition by `(AccountBindingId, OnboardingSessionId)`; SW after guided build (ADR-0007) |
| FR-SEC-001..009 | guided-route limits; export/deletion adapters; CI scan wiring |
| FR-OBS-001..004 | telemetry; `observability_*` / `fault_injection_*` |
| FR-COST-001..002 | separated latency/cost/zero-AI evidence |
| FR-A11Y-001..011 | a11y/locale; procedures in P20; locally executable browser evidence plus external Safari/AT handoffs in P25; closed-until-proven browser rollout gate in P26 |

### Early gates (probe code + evidence Markdown)

| Gate | Probe path | Evidence | Retained as |
|------|------------|----------|-------------|
| SQLx / PostgreSQL 18 | `cargo run --locked --manifest-path backend/dependency-probes/Cargo.toml --bin sqlx_pg18_prepare`<br>`cargo run --locked --manifest-path backend/dependency-probes/Cargo.toml --bin sqlx_pg18` | sqlx-pg18-gate.md | `contract_dependency_probes.rs` |
| JWT RS256/PEM/malformed | `cargo run --locked --manifest-path backend/dependency-probes/Cargo.toml --bin jwt_rs256` | jsonwebtoken-gate.md | `contract_dependency_probes.rs` |
| Draft 2020-12 JSON Schema + `$id` | `cargo run --locked --manifest-path backend/dependency-probes/Cargo.toml --bin json_schema_draft2020` | schema-validator-gate.md | `contract_dependency_probes.rs` |
| Firebase web token acquisition | candidate Firebase SDK pin/install in `web/package.json`; retained probe `web/tests/contract/firebase_token_probe.test.ts`; `npm test --prefix web -- --run tests/contract/firebase_token_probe.test.ts` (via `npm run test:contract --prefix web` after Phase 4 wiring) | firebase-web-sdk-gate.md | retained web contract probe (not Rust `contract_dependency_probes.rs`) |

### External rollout gates (not code completion)

Final rollout phase. The autonomous campaign records Safari/AT operator handoffs but never claims external interactive execution. The browser gate remains closed until genuine post-RC-image execution records exist; procedures, handoffs, and placeholders are not passing evidence. Production Policy Principal Provisioning Boundary **producer** remains out of scope.

### Unmapped items

None. All FR families, RISK-001..020 (**no RISK-005** in the authoritative current specification), AC-US1..US5, ADR-0001..0006, and quickstart validation areas map to tasks. Every authoritative quickstart Cargo filter maps to at least one explicitly named test-function prefix.

### Scope confirmation

No task introduces registration UI, consent/age collection, account-policy admin UI, catalogue administration, production provisioning producer, Android/iOS apps, AI/media, LearningUnits, Redis/Kafka/Kubernetes/microservices, generalized platforms, or a generalized feature-flag/experimentation administration platform.

### Format and graph validation

All 332 tasks use `- [ ]`, sequential IDs T001–T332, optional `[P]`, story labels only where applicable, exact paths, refs, and depends. Dependency edges are backward-only; topological sort visits every task (acyclic).

---
