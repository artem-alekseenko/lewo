## Phase 8: Language Catalogue Bootstrap (Repository Before Import)

**Purpose**: Dependency-correct catalogue bootstrap with executable import binary.

- [x] T054 Define catalogue bootstrap schema in `backend/bootstrap/language-catalogue/schema.json` and digest rules in `backend/bootstrap/language-catalogue/README.md` (refs: spec Assumptions versioned catalogue) (depends: T001)
- [x] T055 Author approved catalogue source `backend/bootstrap/language-catalogue/v1.json` with stable option IDs, role support, BCP 47 tags, script/region/direction, and NFC text (refs: FR-LS-009..012, FR-A11Y-006..008) (depends: T054)
- [x] T056 Implement catalogue domain validation in `backend/crates/language_profile/src/domain/catalogue.rs` (refs: FR-LS-009..012, FR-A11Y-007) (depends: T036, T055)
- [x] T057 Define catalogue repository port in `backend/crates/language_profile/src/application/ports/catalogue_repository.rs` (refs: data-model language_catalogue_versions, ADR-0001) (depends: T036)
- [x] T058 Implement SQLx catalogue repository in `backend/crates/language_profile/src/infrastructure/repositories/catalogue_repository.rs` and the globally ordered reviewed migration `backend/migrations/_roles/4002_catalogue_publisher_role.sql` creating the NOLOGIN `lewo_catalogue_publisher` capability with only the catalogue read/insert and reviewed publication-state update privileges required by the SQLx adapter, denying cross-schema access, migration-ledger writes, ownership, CREATE, and TEMPORARY, while leaving LOGIN-role creation, CONNECT grants, and credentials to deployment/test setup (refs: ADR-0002) (depends: T048, T042, T057, T056)
- [x] T059 Register catalogue repository in `backend/crates/language_profile/src/infrastructure/repositories/mod.rs` (refs: ADR-0001) (depends: T058)
- [x] T060 Implement catalogue import application service in `backend/crates/language_profile/src/application/import_catalogue.rs` publishing exactly one active catalogue version through the catalogue repository port (refs: data-model language_catalogue_versions) (depends: T058, T056)
- [x] T061 Create executable catalogue import binary `backend/crates/api_runtime/src/bin/import_catalogue.rs` and register `[[bin]] name="import_catalogue"` in `backend/crates/api_runtime/Cargo.toml`; the binary loads only `LEWO_DATABASE_CATALOGUE_PUBLISH_URL`, uses the compile-time embedded reviewed source through the module-owned catalogue interface, performs no runtime source-path lookup, starts no migrations, HTTP server, workers, Firebase, static assets, or generic application composition, and emits credential-safe bounded results (refs: ADR-0006, quickstart §2) (depends: T060, T052)
- [x] T062 Wire Compose-facing wrapper `deploy/scripts/import-catalogue.sh` that accepts absolute executable override paths only, verifies both migrate and import binaries are regular executable files before execution, executes migrate first, stops if migrate fails, replaces itself with the importer only after successful migration, and quotes paths without evaluating shell content (refs: ADR-0006) (depends: T061)
- [x] T063 Implement `backend/crates/lewo_tests/tests/profile_catalogue_bootstrap.rs` as the Phase 8 catalogue bootstrap acceptance provider for the authoritative `profile_postgres_*` family, covering at a bounded level reviewed schema/source and digest, domain rejection cases, initial publication, exact reload, version/digest/stable-identity conflicts, unsupported-option evolution with immutable history, publication rollback, concurrent publication, publisher least privilege and live search path, importer binary, wrapper sequencing and executable preflight, and catalogue readiness and digest-drift failure (refs: AC-US2-004 catalogue-layer evidence, FR-LS-012) (depends: T026, T058, T061, T053). Phase 8 provides catalogue-layer evidence for AC-US2-004: unsupported catalogue evolution must not rewrite published catalogue history. Full evidence through the profile mutation/read path is provided by T117 in Phase 12.
- [x] T064 Extend readiness checks in `backend/crates/api_runtime/src/http/health.rs` with a catalogue-aware health-router constructor that preserves an existing not-ready reason, validates the complete active snapshot through the module-owned public facade, maps missing, unavailable, incomplete, or corrupt catalogue state to one bounded `language_catalogue_unavailable` reason, and remains unwired from `main.rs`; T141 wires catalogue-aware guided readiness and T275 completes full readiness (refs: spec Assumptions catalogue required, ADR-0006) (depends: T058, T046)

**Checkpoint**:

Requires a running Docker-compatible container runtime.
PostgreSQL 18.4 is started through Testcontainers.

```bash
cd backend
cargo test --locked -p lewo_tests \
  --test profile_catalogue_bootstrap \
  profile_postgres_ \
  -- --nocapture
```

Phase 8 provides catalogue-layer evidence for AC-US2-004:
unsupported catalogue evolution must not rewrite published catalogue history.

Full evidence through the profile mutation/read path is provided by T117
in Phase 12.

The phase-local suite proves reviewed embedded source validation and deterministic digest,
repository-before-import publication, exactly one valid active catalogue, idempotent exact
reload, conflict and rollback behavior, least-privileged publisher capability,
migrate-before-import wrapper behavior, importer binary operation, and catalogue-aware
readiness behavior.

It does not prove guided server wiring, full application readiness, Compose one-shot
execution, Phase 12 current-support annotations and mutation behavior, or production
rollout approval. Those remain later tasks.

---

