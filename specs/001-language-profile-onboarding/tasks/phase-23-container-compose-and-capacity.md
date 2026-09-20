## Phase 23: Container, Compose, Collector, Recovery Tooling, and Separated Capacity Evidence

**Purpose**: Delivery tooling with Compose depending on real migrate/import binaries and configuration bootstrap; separated latency, cost, and zero-AI evidence.

- [x] T284 Author multi-stage non-root `deploy/Containerfile` building web assets via successful Vue production build and the `api_runtime` binary for same-origin serving (refs: ADR-0006, Constitution XII) (depends: T278, T011, T044, T232)
- [x] T285 Author `deploy/compose.yaml` with app, PostgreSQL 18.4, local OTLP collector, migrate one-shot invoking the `migrate` binary, catalogue-import one-shot invoking the `import_catalogue` binary, applying reviewed onboarding seed migrations for feature and experiment configuration through the migrate binary (refs: ADR-0006, quickstart §2) (depends: T284, T052, T061, T062, T050, T122, T149)
- [x] T286 [P] Author local OpenTelemetry Collector config `deploy/otel/otel-collector.yaml` (refs: ADR-0006, FR-OBS-001) (depends: T272)
- [x] T287 Author local smoke script `deploy/scripts/smoke-local.sh` checking `/live`, `/ready`, non-root user, migrate-before-app, catalogue bootstrap order, and onboarding feature seed migration presence (refs: quickstart §2) (depends: T285, T275)
- [x] T288 Author Compose recovery profile and restore-test script `deploy/scripts/restore-test.sh` plus `deploy/compose.recovery.yaml` (refs: Migration Requirements, quickstart §11) (depends: T285)
- [x] T289 Implement backup/restore integration test `backend/crates/lewo_tests/tests/capacity_backup_restore.rs` with `retention_*` test function `retention_backup_restore_rpo_rto_hooks` that executes exact command `deploy/scripts/restore-test.sh` against an isolated database and asserts RPO≤24h and RTO≤4h measurement hooks (refs: quickstart §11, fixture migration/rollback-restore) (depends: T026, T288)
- [x] T290 [P] Author migration rollback test tooling `deploy/scripts/migration-rollback-rehearsal.sh` and `backend/crates/lewo_tests/tests/profile_migration_rollback.rs` with `profile_postgres_*` test functions preserving accepted versions/operations/assignments/exposures (refs: FR-SCR-010, Migration Requirements) (depends: T026, T053, T285)
- [x] T291 [P] Author k6 scenario file `deploy/k6/onboarding_capacity.js` for 25 concurrent onboarding sessions (refs: SC-007, FR-COST-002, quickstart §10) (depends: T285)
- [x] T292 Author Compose load profile / wrapper `deploy/scripts/run-k6.sh` invoking the k6 scenario against the local topology (refs: quickstart §10) (depends: T291, T285)
- [x] T293 [P] Author capacity result parser `deploy/scripts/parse-k6-thresholds.py` failing only when measured load/latency thresholds are exceeded (p95 interactive ≥2s or p99 save ≥2s); it MUST NOT decide monthly cost or AI/media absence (refs: SC-007, FR-COST-002, RISK-014) (depends: T291)
- [x] T294 [P] Author versioned cost-input file `deploy/cost/feature-cost-inputs.yaml` accounting for VPS, PostgreSQL storage, off-host backups, DNS/TLS where applicable, telemetry sinks, and browser-provider cost where applicable (refs: FR-COST-001, RISK-014) (depends: T001)
- [x] T295 Author cost validator `deploy/scripts/validate-feature-cost.py` that fails when the approved total in `deploy/cost/feature-cost-inputs.yaml` exceeds USD 100/month (refs: FR-COST-001, RISK-014) (depends: T294)
- [x] T296 Author zero-AI/media evidence checker `deploy/scripts/verify-zero-ai-media.py` verifying no AI/media dependency or provider configuration was added, no AI/media request metric or recorded invocation exists in the capacity run, and the cost report records zero paid per-request AI/media operations (refs: FR-COST-001, scope controls) (depends: T292, T295)
- [x] T297 Build the non-root application image, record the immutable image digest in `artifacts/security/image-digest.txt`, and run local/staging smoke validation via `deploy/scripts/smoke-local.sh` (refs: ADR-0006, quickstart §2) (validation: docker-compose-build-app; record-image-digest; smoke-local-up) (profile: container-smoke-v1) (depends: T284, T287)

**Checkpoint**: Compose bring-up, recovery profile, k6 scenario, cost validator, and zero-AI checks are invocable; immutable image digest can be recorded.

---
