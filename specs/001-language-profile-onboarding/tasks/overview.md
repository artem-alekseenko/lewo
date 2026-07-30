# Tasks: Authenticated Language Profile Onboarding

**Input**: Design documents from `/specs/001-language-profile-onboarding/`

**Prerequisites**: `plan.md`, `spec.md`, `research.md`, `data-model.md`, `contracts/`, `adrs/`, `quickstart.md`, `checklists/requirements.md`, and `.specify/memory/constitution.md`

**Tests**: Every test task traces to an invariant, acceptance criterion, failure mode, fixture family, risk, ADR, or quickstart section. Backend integration tests live under `backend/crates/lewo_tests/tests/` and every test function uses the **exact** quickstart libtest filter prefix. Filter discovery with `--list` runs only after every referenced suite exists.

**Organization**: Dependency-ordered phases. User-story labels `[US1]`–`[US5]` mark story increments. Setup, foundation, delivery, and rollout-gate phases have no story label.

**Selected foundations**:

- **Standalone dependency probes**: `backend/dependency-probes/` bins executed before gate records; Firebase candidate SDK added before its probe.
- **Exact quickstart filters**: `contract_`, `architecture_`, `auth_`, `identity_`, `eligibility_`, `rate_limit_`, `profile_domain_`, `profile_postgres_`, `profile_concurrency_`, `operation_replay_`, `operation_resurrection_`, `screen_document_`, `offline_sync_`, `analytics_delivery_fault_`, `experiment_assignment_`, `exposure_timing_`, `onboarding_event_idempotency_`, `experiment_analysis_`, `observability_`, `fault_injection_`, `owner_export_`, `retention_`, `deletion_contribution_`.
- **Guided runnable backend**: `composition/guided_application.rs` plus `bin/guided_server.rs` (exact command `cargo run -p api_runtime --bin guided_server`); online e2e depends on it. Full `composition/application.rs` extends guided composition.
- **Application-layer composition**: `resolve_onboarding_screen.rs` uses only module application ports/services; architecture tests reject cross-module `infrastructure` imports in composition.
- **Feature vs experiment bootstrap**: onboarding ledger after applied `3001`/`3002` continues `3003_add_account_binding_id.sql`, then feature seed `3004_seed_language_profile_onboarding_feature.sql` before guided readiness; experiment seed `3005_seed_language_profile_onboarding_experiment.sql` only in experiment-extension phase.
- **Profile outbox protocol**: claim/deliver/ack through language_profile and onboarding application ports; `api_runtime` workers never query private tables.
- **Catalogue bootstrap**: SQLx catalogue repository before import; `migrate` and `import_catalogue` binaries.
- **Web token boundary**: provider-neutral `auth_token_provider.ts`; no registration/sign-in UI.
- **Vue shell**: `index.html`/`main.ts`/`App.vue`/`OnboardingView.vue`; service-worker registration only after SW modules exist.
- **Retention ownership**: module-owned `cleanup_retention.rs` services; runtime worker only schedules.

**Contract rules**:

- TypeSpec under `specs/001-language-profile-onboarding/contracts/` remains canonical.
- Generated OpenAPI/JSON Schema under `contracts/generated/` are never edited manually.
- Backend and web wire models are derived from or validated against TypeSpec.
- All four protected operations support HTTP 409 `account_access_unavailable`.
- Every required screen section has an independently supportable fallback.
- Baseline learning-language fallback is `learning_language_selector_fallback` / `default`.
- Generated-artifact reproducibility checks detect changed, deleted, untracked, and nondeterministic output.

**Out of scope (no tasks)**: registration UI/workflow; consent/age collection; account-policy administration; production Policy Principal Provisioning Boundary producer; catalogue administration; generalized platforms; Redis/Kafka/Kubernetes/microservices/replicas; AI/media/billing/LearningUnit; Android/iOS UI; parent/teacher/child-account management; generalized export/deletion orchestration beyond module contributions; generalized feature-flag/experimentation administration platform.

