# SQLx / PostgreSQL 18.4 Dependency Gate

**Feature**: `001-language-profile-onboarding`
**Task**: T015 / T016
**Date**: 2026-11-28 (revalidated for 009-ci-repair)
**Status**: **Accepted — SQLx 0.9.1**

## Environment

| Item | Value |
|------|-------|
| PostgreSQL | 18.4 (`PostgreSQL 18.4 (Debian 18.4-1.pgdg13+1)`) |
| Container image | `postgres:18.4` |
| Image digest | `sha256:3a82e1f56c8f0f5616a11103ac3d47e632c3938698946a7ad26da0df1334744a` |
| Default URL | `postgres://probe:probe@127.0.0.1:55432/probe` |
| SQLx candidate | **=0.9.1** (exact requirement) |
| Probe workspace | `backend/dependency-probes/` (excluded from production workspace) |

## Clean database creation / reset

Example using the local probe container (adjust host/port as needed):

```bash
DOCKER='/mnt/c/Program Files/Docker/Docker/resources/bin/docker.exe'
# Container created with POSTGRES_USER=probe (superuser); there is no `postgres` role.
"$DOCKER" exec -e PGPASSWORD=probe lewo-pg18-probe \
  psql -U probe -d postgres -v ON_ERROR_STOP=1 -c \
  "SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = 'probe' AND pid <> pg_backend_pid();"
"$DOCKER" exec -e PGPASSWORD=probe lewo-pg18-probe \
  psql -U probe -d postgres -v ON_ERROR_STOP=1 -c "DROP DATABASE IF EXISTS probe;"
"$DOCKER" exec -e PGPASSWORD=probe lewo-pg18-probe \
  psql -U probe -d postgres -v ON_ERROR_STOP=1 -c "CREATE DATABASE probe OWNER probe;"
```

Then remove previously compiled probe artifacts so macro metadata cannot hide a missing
bootstrap:

```bash
rm -rf backend/dependency-probes/target
```

## Exact clean-bootstrap sequence

```bash
export DATABASE_URL='postgres://probe:probe@127.0.0.1:55432/probe'

cargo run --locked \
  --manifest-path backend/dependency-probes/Cargo.toml \
  --bin sqlx_pg18_prepare

cargo run --locked \
  --manifest-path backend/dependency-probes/Cargo.toml \
  --bin sqlx_pg18
```

### Prepare binary (`sqlx_pg18_prepare`)

Runtime-only. Contains **no** `query!` / `query_as!` macros. Connects, asserts PostgreSQL
18.4, applies `backend/dependency-probes/migrations/`, and re-applies idempotently.

**Prepare result: PASS** (`sqlx_pg18_prepare: PASS`)

### Macro probe binary (`sqlx_pg18`)

Compiles against the prepared schema (`DATABASE_URL` required at compile time), then runs
runtime and compile-time macro cases.

## Runtime cases and results

| Case | Result |
|------|--------|
| Connection establishment | pass |
| PostgreSQL 18.4 version assertion | pass |
| Migrations (apply + idempotent re-apply) | pass |
| Nullable column, enum, array, typed decode | pass |
| Transaction commit / rollback | pass |
| `FOR UPDATE` / `FOR UPDATE SKIP LOCKED` | pass |

**Runtime behavior: PASS**

## Compile-time macro cases and results

| Case | Result |
|------|--------|
| `query!` insert with typed parameters, nullable note, enum cast, array, typed `RETURNING` | pass |
| `query_as!` select with typed parameters and typed returned columns | pass |

**Compile-time macros: PASS**

Overall: `sqlx_pg18: PASS`

## Decision

**Selected version: `sqlx` =0.9.1**

Clean-database prepare + clean compilation + runtime + compile-time macros all passed.
No SQLx offline metadata is checked into the repository. Fallback 0.8.6 was not used.
The 009 upgrade preserves the PostgreSQL feature set and permits `libsqlite3-sys 0.39.0` in both lockfiles, resolving `RUSTSEC-2026-0459`.

## Deviations

- Local gate evidence may use Windows `docker.exe` when the WSL Docker CLI mount fails.
- Production crates must not depend on `lewo_dependency_probes`.
