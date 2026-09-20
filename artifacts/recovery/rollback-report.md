# Migration rollback rehearsal evidence

- Task: T316
- Feature: `001-language-profile-onboarding`
- Refs: FR-SCR-010, Migration Requirements (Rollback), T290 harness
  `deploy/scripts/migration-rollback-rehearsal.sh` and
  `backend/crates/lewo_tests/tests/profile_migration_rollback.rs`
- Correction: reviewer F001 (rehearsal claimed without a trusted required-command
  record) and F002 (generated task aggregate modified without generator/verifier
  evidence). This session executed the exact command string
  `deploy/scripts/migration-rollback-rehearsal.sh` (exit 0, captured stdout)
  against isolated PostgreSQL 18.4, then ran the authoritative generator,
  generator `--check`, and task verifier as exact command strings.
- Recorded_at: 2026-09-20T18:42:06Z
- Working_directory: `/home/artem/.local/share/lewo-agent-orchestration/cap/workspaces/runs/5TYRKDL4JZGJYIREMABL3HEL36AQDQ3AXOPLW3YFM54UWIDWGXTA/workspaces/wt0`
- Docker: Docker 29.8.0
- rustc: rustc 1.97.1 (8bab26f4f 2026-07-14)
- cargo: cargo 1.97.1 (c980f4866 2026-06-30)
- Host: Linux 6.18.33.2-microsoft-standard-WSL2 x86_64
- Executor hostname: `Artem-MSI`

Backup/restore RPO/RTO evidence at `artifacts/recovery/restore-report.md` is T315
authority and was not re-executed. Acceptance-record assembly is T324 authority
and was not written.

## Normative claims proven

FR-SCR-010: a breaking screen or API contract change uses a new major version,
migration guidance, and consumer compatibility tests. Current TypeSpec remains
`/api/v1` with no unguided `v2` surface. The rehearsal simulated an unreadable
prior-runtime contract major `2`, paused profile writes, rolled the marker back
to major `1`, and only then resumed writes.

Migration Requirements (Rollback): accepted `LanguageSet` versions, idempotent
operation outcomes, assignments, and exposures were fingerprinted before the
incompatibility probe and matched after rollback. Pending outbox rows were
included in that preservation check. Writes paused before rollback because the
prior runtime could not read accepted state.

T290 write-pause control is a `BEFORE INSERT` trigger on
`language_profile.language_sets` (the profile mutation insert path), not an
independent `default_transaction_read_only` session probe.

## Isolated target

The rehearsal did **not** use Compose application Postgres
`lewo-language-profile-onboarding-postgres-1` or named volume
`lewo-language-profile-onboarding_postgres-data`.

| Role | Value | Same host volume as application Postgres? |
| --- | --- | --- |
| Application Postgres | Compose `postgres` (healthy throughout) | n/a (untouched) |
| Application volume | `lewo-language-profile-onboarding_postgres-data` created `2026-09-20T11:43:56Z` before and after | n/a (unchanged) |
| Rehearsal Postgres | container `lewo-t316-rollback-rehearsal`, image pin `postgres:18.4@sha256:3a82e1f56c8f0f5616a11103ac3d47e632c3938698946a7ad26da0df1334744a`, published `127.0.0.1:55432` | no (ephemeral container filesystem) |

Reviewed migrations were applied with the T052 `migrate` binary into that
isolated database (`newly applied 25 of 25 reviewed migrations`) before the
rehearsal script. A synthetic in-process password authenticated the isolated
instance; secrets, tokens, and connection URLs are omitted.

## Thresholds

| Check | Expected | Measured | Verdict |
| --- | --- | --- | --- |
| Result | pass | pass | pass |
| PostgreSQL major | 18 | 18 | pass |
| Contract major (FR-SCR-010) | 1 | 1 | pass |
| Empty-database compatible | true | true | pass |
| Accepted state preserved | true | true | pass |
| Writes paused before rollback | true | true | pass |
| Isolated target | true | true | pass |

**Overall: PASS** — empty-database compatibility, accepted-state preservation,
write-pause before rollback, rollback to readable major `1`, and write resume
after preservation evidence.

## Command — exact live rehearsal script (F001)

Waited until `SELECT 1` succeeded on isolated database `lewo` (not only
`pg_isready`). Applied reviewed migrations, then executed the T290 script
against `127.0.0.1:55432` with `LEWO_ROLLBACK_REPORT_PATH` pointing at a
session-temp JSON file (not committed).

Exact required command string (F001): `deploy/scripts/migration-rollback-rehearsal.sh`

Supporting isolated-only libpq settings (`LEWO_ROLLBACK_PGHOST=127.0.0.1`,
`LEWO_ROLLBACK_PGPORT=55432`, `LEWO_ROLLBACK_PGUSER=lewo_migrate`,
`LEWO_ROLLBACK_PGDATABASE=lewo`) were exported in-process before that exact
invocation. Password and migration URL are omitted.

- isolated container created_at: 2026-09-20T18:40:59.615699813Z
- migrate command: `backend/target/debug/migrate`
- migrate result: `migrate ok: newly applied 25 of 25 reviewed migrations`
- migrate_exit_status: 0
- script_started_at: 2026-09-20T18:41:22Z
- script_duration_ms: 44043
- script_exit_status: 0
- result: passed

```text
migration-rollback-rehearsal OK: FR-SCR-010 current contract major is v1 with no unguided v2 surface
migration-rollback-rehearsal OK: compose migrate one-shot and PostgreSQL 18.4 pin are present
migration-rollback-rehearsal OK: optional report emission requires LEWO_ROLLBACK_REPORT_PATH
migration-rollback-rehearsal OK: write-pause control is attached to the profile language_sets write path
migration-rollback-rehearsal OK: rehearsal order policy rejects seed-before-empty and rollback-before-pause
migration-rollback-rehearsal OK: rehearsal pauses writes before rollback and verifies accepted-state preservation
migration-rollback-rehearsal OK: empty-database migration compatibility
migration-rollback-rehearsal OK: seeded accepted versions, operations, assignments, exposures, and pending outbox
migration-rollback-rehearsal OK: captured accepted-state fingerprints
migration-rollback-rehearsal OK: accepted LanguageSet rows reject rewrite
migration-rollback-rehearsal OK: accepted LanguageSet versions, operations, assignments, and exposures preserved
migration-rollback-rehearsal OK: prior runtime cannot read simulated breaking contract major
migration-rollback-rehearsal OK: writes paused before rollback because prior runtime cannot read accepted state
migration-rollback-rehearsal OK: paused profile writes fail closed via language_sets write-pause control (profile writes are paused because prior runtime cannot read accepted state)
migration-rollback-rehearsal OK: accepted LanguageSet versions, operations, assignments, and exposures preserved
migration-rollback-rehearsal OK: rolled back unreadable marker to FR-SCR-010 major 1
migration-rollback-rehearsal OK: accepted LanguageSet versions, operations, assignments, and exposures preserved
migration-rollback-rehearsal OK: resumed writes after compatibility evidence passed
migration-rollback-rehearsal OK: profile writes resume through the open language_sets write-pause control
ROLLBACK_REHEARSAL_HOOK result=pass
ROLLBACK_REHEARSAL_HOOK postgres_major=18
ROLLBACK_REHEARSAL_HOOK contract_major=1
ROLLBACK_REHEARSAL_HOOK empty_compatible=true
ROLLBACK_REHEARSAL_HOOK accepted_state_preserved=true
ROLLBACK_REHEARSAL_HOOK writes_paused_before_rollback=true
ROLLBACK_REHEARSAL_HOOK versions_digest=f35165c210f10f9ecd29a6631b9ad291
ROLLBACK_REHEARSAL_HOOK operations_digest=918f413ea5ec1c1bee4b9b219beeec08
ROLLBACK_REHEARSAL_HOOK assignments_digest=816398c6d07e446247f634d40a3eb555
ROLLBACK_REHEARSAL_HOOK exposures_digest=cf129c1e50f5d71b497ada6ceb1e01fc
ROLLBACK_REHEARSAL_HOOK pending_outbox_digest=446975437e5b2b32371dc5f3155ed11c
migration-rollback-rehearsal OK: rollback rehearsal complete
```

## Machine-readable harness report

Copied from the rehearsal JSON written under `LEWO_ROLLBACK_REPORT_PATH`
(`schemaVersion` `lewo-language-profile-rollback-rehearsal/v1`). Digests are
MD5 fingerprints of the synthetic accepted-state fixture rows, not credentials.

```json
{
  "schemaVersion": "lewo-language-profile-rollback-rehearsal/v1",
  "result": "pass",
  "postgresMajor": 18,
  "contractMajor": 1,
  "emptyDatabaseCompatible": true,
  "acceptedStatePreserved": true,
  "writesPausedBeforeRollback": true,
  "versionsDigest": "f35165c210f10f9ecd29a6631b9ad291",
  "operationsDigest": "918f413ea5ec1c1bee4b9b219beeec08",
  "assignmentsDigest": "816398c6d07e446247f634d40a3eb555",
  "exposuresDigest": "cf129c1e50f5d71b497ada6ceb1e01fc",
  "pendingOutboxDigest": "446975437e5b2b32371dc5f3155ed11c"
}
```

## Cleanup

Container `lewo-t316-rollback-rehearsal` was removed after evidence capture.
Application Compose Postgres remained `running`. Application volume
`lewo-language-profile-onboarding_postgres-data` remained
`2026-09-20T11:43:56Z`. No secret material is stored under `artifacts/`.
