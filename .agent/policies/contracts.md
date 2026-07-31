# Contracts policy

## Purpose

Operationalize contract-first rules for TypeSpec sources, generated artifacts,
compatibility, and fixture evidence without restating the full wire contract.

## Scope

Applies when a task creates, modifies, or consumes external wire contracts,
generated OpenAPI/JSON Schema trees, contract fixtures, or consumer contract
suites.

## Normative rules

### RV-CONTRACT-001 — TypeSpec source is canonical for external contracts

TypeSpec under the feature `contracts/` directory is the canonical source for
external wire contracts unless an accepted ADR names a different canonical
format for a specific surface.

**Evidence**: Contract edits occur in TypeSpec (or the ADR-named exception
format), not only in derived outputs.
**Blocking**: yes → `changes_required`.

### RV-CONTRACT-002 — Generated contracts are not hand-edited

OpenAPI, JSON Schema, SDK inputs, and documentation under `contracts/generated/`
(and analogous derived outputs) MUST NOT be edited manually to satisfy checks.

**Evidence**: Diff shows generator-driven updates only; hand edits are findings.
**Blocking**: yes → `changes_required`.

### RV-CONTRACT-003 — Regeneration and drift verification on TypeSpec change

Any TypeSpec source change MUST be followed by the authoritative regeneration
and drift verification gate (`bash scripts/contracts/verify-generated.sh` for
feature `001-language-profile-onboarding`).

**Evidence**: Command record with `passed` and `output_ref`.
**Blocking**: yes → `changes_required` if skipped while runnable; `blocked` if
the gate cannot run for environmental reasons.

### RV-CONTRACT-004 — Reviewer checks backward compatibility

The reviewer MUST check whether the change is compatible with the stated version
policy (including prior-major support obligations when a breaking change is
claimed) and that breaking changes have explicit version and migration guidance
as required by constitution/ADR.

**Evidence**: Finding or explicit residual-risk note addressing compatibility.
**Blocking**: yes for unexplained breaks → `changes_required`.

### RV-CONTRACT-005 — Reviewer checks error surface and required shape

The reviewer MUST check typed errors, required fields, enums/allowlists, and
negative fixtures impacted by the change.

**Evidence**: Findings or confirmation in `summary`/`commands_reviewed` tied to
fixture or schema suites.
**Blocking**: yes → `changes_required` when impacted surfaces lack evidence.

### RV-CONTRACT-006 — Schema-valid application-invalid cases stay separate

When contracts or fixtures distinguish schema-valid but application-invalid
cases, those cases MUST remain covered by the appropriate application/negative
suite and MUST NOT be “fixed” by weakening schema validation alone.

**Evidence**: Fixture classification preserved; mapping cites the application
suite when touched.
**Blocking**: yes → `changes_required`.

### RV-CONTRACT-007 — Generated output change without source change is blocking

A change to generated contract artifacts without a corresponding canonical
source (and tooling/config) change is a blocking violation.

**Evidence**: Diff pairing source vs generated; finding otherwise.
**Blocking**: yes → `changes_required`.

### RV-CONTRACT-008 — Source/generated divergence is blocking

After the required generator gate, divergence between TypeSpec source and
committed generated artifacts is a blocking violation.

**Evidence**: `verify-generated.sh` (or successor authoritative gate) `passed`.
**Blocking**: yes → `changes_required`.

## Blocking conditions

- Hand-edited generated trees
- Skipped regeneration after TypeSpec edits
- Unpublished compatibility break without version/migration evidence

## Relationship to existing sources

- Constitution II: contract-first TypeSpec rules
- ADR-0003: TypeSpec v1 and semantic screens
- `contracts/README.md` and `scripts/contracts/verify-generated.sh`: executable
  regeneration gate
- Quickstart §1: contract reproducibility and consumer suites

## Non-goals

- Restating every TypeSpec definition or fixture
- Authoring CI workflows
- Making TypeSpec authoritative for database schemas or UI implementation details
