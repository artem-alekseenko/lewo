# Database migrations policy

## Purpose

Operationalize migration safety, fail-closed preconditions, ordering, privileges,
and test evidence for schema/data transitions. Rules are general; they do not
encode a single concrete migration's DDL.

## Scope

Applies when a task adds, modifies, or reviews SQL migrations, migration runner
behavior, role grants, or migration tests.

## Normative rules

### RV-MIG-001 — Preconditions before schema change

Documented preconditions (for example empty-table or inventory checks required by
the task/ADR) MUST be evaluated before DDL that depends on them.

**Evidence**: Migration SQL/test coverage shows precondition before altering
schema.
**Blocking**: yes → `changes_required`.

### RV-MIG-002 — Failed precondition fails closed

When a precondition fails, the migration MUST error, leave the schema unchanged,
and emit a bounded diagnostic that does not leak user identifiers.

**Evidence**: Fail-closed test path and migration control flow.
**Blocking**: yes → `changes_required`.

### RV-MIG-003 — No invented authoritative identifiers

Migrations MUST NOT invent authoritative identity, ownership, or security
bindings that the application/security model requires to be created through
defined runtime paths.

**Evidence**: Absence of synthetic backfill for such values; task/ADR citation
when generation is explicitly allowed.
**Blocking**: yes → `changes_required`.

### RV-MIG-004 — No unjustified backfill of non-derivable values

Values that cannot be correctly derived from existing durable data MUST NOT be
backfilled unless a normative source explicitly authorizes the derivation rule.

**Evidence**: Migration text and tests; deviation otherwise blocked.
**Blocking**: yes → `changes_required`.

### RV-MIG-005 — Atomicity of DDL and data transition

DDL and required data transitions MUST follow the atomicity expectations stated
by the task/ADR (single transaction where required; explicit staging otherwise).

**Evidence**: Migration structure and tests for partial-failure behavior.
**Blocking**: yes → `changes_required`.

### RV-MIG-006 — Retry and rerun semantics are defined

Re-running a migration or migrate binary MUST have defined semantics (idempotent
success, no-op, or deterministic rejection) consistent with the repository
migration runner rules.

**Evidence**: Tests for first-run vs rerun / checksum behavior as required by
task.
**Blocking**: yes → `changes_required`.

### RV-MIG-007 — Ordering and dependencies are explicit

Migration versions, directory ownership bands, and dependencies on prior ledger
entries MUST be explicit and conflict-free.

**Evidence**: Version numbers and runner rejection of duplicates as applicable.
**Blocking**: yes → `changes_required`.

### RV-MIG-008 — Permanent DEFAULT is not a hidden identity generator

A permanent column `DEFAULT` MUST NOT be used as a hidden mechanism to generate
authoritative identity or security bindings when the normative model requires
application/repository issuance.

**Evidence**: Schema review of DEFAULT clauses on identity/binding columns.
**Blocking**: yes → `changes_required`.

### RV-MIG-009 — Reviewer checks constraints, nullability, roles, permissions

The reviewer MUST check constraints, nullability, role grants/revokes, and
least-privilege alignment with schema ownership.

**Evidence**: Review findings or explicit confirmation in summary for migration
tasks.
**Blocking**: yes → `changes_required` when unreviewed.

### RV-MIG-010 — Reviewer checks compatibility with existing rows

The reviewer MUST check whether existing rows (including empty, legacy, and
representative fixtures) remain valid under the new schema and constraints.

**Evidence**: Compatibility reasoning and tests.
**Blocking**: yes → `changes_required`.

### RV-MIG-011 — Destructive migration needs normative basis and restore evidence

Dropping data, columns, or tables, or other destructive steps, requires an
explicit normative basis and rollback/restore evidence as required by the feature
migration requirements.

**Evidence**: Citations plus restore/rollback evidence paths or blockers.
**Blocking**: yes → `changes_required` or `blocked` if evidence cannot be
produced safely.

### RV-MIG-012 — Migration tests cover success and fail-closed paths

Migration tests MUST exercise both the successful apply path and the fail-closed
precondition/error path when preconditions exist.

**Evidence**: Test functions/commands in the report.
**Blocking**: yes → `changes_required`.

## Blocking conditions

- Preconditions missing or not fail-closed
- Synthetic issuance of bindings/identities in SQL without authority
- Destructive change without restore/rollback evidence

## Relationship to existing sources

- Constitution XII and specification Migration Requirements
- ADR-0002: PostgreSQL persistence, roles, and migration ownership
- Phase 7 checkpoint and quickstart migration gates: executable evidence patterns
- Feature data-model: logical invariants; reviewed SQL remains physical authority

## Non-goals

- Duplicating a specific upcoming migration's full specification
- Managing production LOGIN credentials or Ansible secret distribution
- Auto-migrating at application startup
