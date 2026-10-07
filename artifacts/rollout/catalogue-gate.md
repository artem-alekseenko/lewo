# Approved active catalogue rollout gate

**Feature**: `001-language-profile-onboarding`
**Task**: T326
**Date**: 2026-10-07
**Status**: **reviewed source amended with French and Italian — new RC evidence pending — gate `closed`**

This file records the Phase 26 rollout-gate status for the **approved active language
catalogue**. Spec Assumptions require a versioned language catalogue as product input;
catalogue administration remains outside this feature. T326 does **not** implement a
catalogue-admin UI, a new catalogue version, or public onboarding enablement.

T063 proved bounded bootstrap, digest, matrix, exactly-one-active publication, and
catalogue-aware readiness. T324 archived that autonomous evidence and left Phase 26 gate
files to neighboring-task authority. T325 independently keeps production guided onboarding
blocked until access/consent evidence is reliable.

## Gate status

| Field | Value |
|-------|--------|
| Handoff / gate-record status | `source_amended_rc_pending` (French and Italian added after T297; new RC required) |
| This catalogue gate | **`closed` on any mismatch** |
| Production guided onboarding | **not enabled by this file** (T325 remains blocking) |
| Catalogue administration | **absent** (out of scope) |
| Allowed close-as-passed condition | A live environment that would enable guided onboarding has **exactly one** valid active catalogue whose `catalogueVersion` and `contentDigest` equal the bound reviewed source, whose language-option matrix still covers required native / learning / target roles, reviewed script/region variants, and required LTR/RTL metadata, and whose catalogue-aware readiness remains in release evidence |

Any of the following **keeps this gate closed** and **MUST NOT** be treated as an
open-onboarding claim: zero or more than one active catalogue; missing, incomplete, or
corrupt snapshot; version or digest drift from the bound source; incomplete role, script,
region, or direction matrix; or catalogue-aware readiness absent from release evidence.
This record itself is not a pass that enables guided onboarding.

```json
{
  "schema_version": "catalogue-gate/1",
  "task": "T326",
  "handoff_status": "source_amended_rc_pending",
  "production_gate": "closed",
  "production_guided_onboarding": "blocked",
  "mismatch_keeps_gate_closed": true,
  "catalogue_admin_implemented": false,
  "exactly_one_active": "evidenced_by_t063_not_a_live_production_snapshot",
  "reviewed_source_ref": "backend/bootstrap/language-catalogue/v1.json",
  "reviewed_schema_ref": "backend/bootstrap/language-catalogue/schema.json",
  "catalogue_schema_version": 1,
  "catalogue_version": 1,
  "content_digest": "600bd8935c75057b72be7cc41d62a959018cf3a2a1f9d0f42e0d350cc7fc9d08",
  "digest_algorithm": "lewo-language-catalogue-digest-v1",
  "option_count": 14,
  "language_option_matrix": "matched",
  "catalogue_aware_readiness_in_release_evidence": true,
  "acceptance_record_ref": "artifacts/acceptance/record.md",
  "rc_image_digest_ref": "artifacts/security/image-digest.txt",
  "predecessor_rc_image_digest": "sha256:10a35ca109ef0e93514c0d5780e1204f3417afd14c4e96252defbabc8daf58e3",
  "new_rc_required": true,
  "t063_provider": "backend/crates/lewo_tests/tests/profile_catalogue_bootstrap.rs"
}
```

## Bound reviewed release source

The production importer embeds `schema.json` and `v1.json` at compile time
(`backend/bootstrap/language-catalogue/README.md`). Runtime source-path override is
forbidden. Updating the approved catalogue requires a reviewed source change, digest
update, recompilation, tests, and a new artifact.

| Binding | Value |
|---------|--------|
| Schema | `backend/bootstrap/language-catalogue/schema.json` (Draft 2020-12, `$id` `language-catalogue.schema.json`) |
| Source | `backend/bootstrap/language-catalogue/v1.json` |
| `schemaVersion` | `1` |
| `catalogueVersion` | `1` |
| Declared `contentDigest` | `600bd8935c75057b72be7cc41d62a959018cf3a2a1f9d0f42e0d350cc7fc9d08` (lowercase hex SHA-256, no `sha256:` prefix; `lewo-language-catalogue-digest-v1`) |
| Predecessor T297 RC image digest | `sha256:10a35ca109ef0e93514c0d5780e1204f3417afd14c4e96252defbabc8daf58e3`; it predates the French/Italian amendment and is not evidence for the amended source |

T063 `profile_postgres_catalogue_source_matches_schema` and
`profile_postgres_catalogue_source_digest_matches` require the embedded source to satisfy
the reviewed schema and to recompute to that declared digest. A live snapshot whose
version or digest differs from this binding is a mismatch.

## Exactly one valid active catalogue

Data-model `language_profile.language_catalogue_versions` allows `draft` / `active` /
`retired` and requires **exactly one** active row through the owned publication
transaction. Migrations alone seed no catalogue rows.

T063 evidence that publication yields one valid active v1 matching the reviewed source:

| Test | What it proves |
|------|----------------|
| `profile_postgres_catalogue_migrations_alone_add_no_seed_rows` | No active catalogue exists until import |
| `profile_postgres_catalogue_initial_bootstrap_publishes_one_active` | Approved import publishes catalogue version 1 only |
| `profile_postgres_catalogue_exact_reload_is_noop` | Exact reload stays one active v1 |
| `profile_postgres_catalogue_concurrent_different_versions_leave_one_active` | Concurrent distinct versions still leave one active |
| `assert_active_approved_v1` helper | Active count is 1; stored digest and loaded snapshot equal approved v1 |

This gate does **not** observe a live production database. Autonomous T063 / T310 /
T307 runs are release evidence of importer behavior, not a substitute production snapshot.
Zero active rows, more than one active row, or a snapshot that fails domain validation
**keeps this gate closed**.

## Approved product language-option matrix

T063 `profile_postgres_catalogue_source_has_required_rtl_script_region_coverage` plus
`ValidatedCatalogue::has_required_role_coverage` require the reviewed v1 matrix below.
Every listed option currently supports native, learning, and target roles.

| `bcp47Tag` | Roles (native / learning / target) | Script / region | Direction |
|------------|-------------------------------------|-----------------|-----------|
| `ar` | all three | — | `rtl` |
| `en` | all three | — | `ltr` |
| `fr` | all three | — | `ltr` |
| `he` | all three | — | `rtl` |
| `it` | all three | — | `ltr` |
| `pt-BR` | all three | region `BR` | `ltr` |
| `pt-PT` | all three | region `PT` | `ltr` |
| `ru` | all three | — | `ltr` |
| `sr` | all three | script selection required (no script subtag) | `ltr` |
| `sr-Cyrl` | all three | script `Cyrl` | `ltr` |
| `sr-Latn` | all three | script `Latn` | `ltr` |
| `zh` | all three | script selection required (no script subtag) | `ltr` |
| `zh-Hans` | all three | script `Hans` | `ltr` |
| `zh-Hant` | all three | script `Hant` | `ltr` |

Required coverage encoded by that test:

- native, learning, and target roles each have at least one supported option;
- reviewed script variants `sr` / `sr-Cyrl` / `sr-Latn` and `zh` / `zh-Hans` / `zh-Hant`;
- reviewed region variants `pt-BR` and `pt-PT`;
- required RTL metadata on `ar` and `he`, plus at least one LTR option.

A published catalogue that drops required role coverage is valid history but **cannot**
make runtime ready (`profile_postgres_readiness_succeeds_with_valid_active_catalogue`).
That incomplete matrix **keeps this gate closed**.

## Catalogue-aware readiness in release evidence

Spec Assumptions (catalogue required) and ADR-0006 readiness map missing, unavailable,
incomplete, or corrupt catalogue state to one bounded `language_catalogue_unavailable`
reason. Digest drift fails closed.

| Evidence | Path / identity |
|----------|-----------------|
| T063 readiness + digest-drift tests | `profile_postgres_readiness_fails_without_catalogue`, `profile_postgres_readiness_succeeds_with_valid_active_catalogue`, `profile_postgres_catalogue_readiness_preserves_existing_not_ready_reason`, `profile_postgres_readiness_fails_for_digest_drift` |
| T064 / T275 constructor | `backend/crates/api_runtime/src/http/health.rs` (`REASON_LANGUAGE_CATALOGUE_UNAVAILABLE`); T141 wires guided readiness; T275 includes active catalogue in full readiness |
| Module facade | `CatalogueRuntime::catalogue_health` requires a complete active snapshot **and** `has_required_role_coverage` |
| T310 integration | `artifacts/integration/report.txt` (`profile_postgres_` exit 0, overall PASS) |
| T307 quickstart filters | `artifacts/tests/quickstart-filter-run.txt` (`profile_postgres_` members include the T063 catalogue tests; 23-filter run completed) |
| T324 archive | `artifacts/acceptance/record.md` links `artifacts/tests/` and `artifacts/integration/` |

Catalogue-aware readiness is therefore **included** in the archived release evidence.
Absence of that evidence, or a live `/ready` that ignores catalogue mismatch, **keeps
this gate closed**.

## Fail-closed mismatch rules

Before guided onboarding is enabled, **all** of the following MUST hold. Any failure
keeps this gate **closed**:

1. Exactly one valid active catalogue exists.
2. That catalogue's `catalogueVersion` and `contentDigest` equal the bound reviewed
   source (`1` / `600bd8935c75057b72be7cc41d62a959018cf3a2a1f9d0f42e0d350cc7fc9d08`).
3. The approved product language-option matrix covers required native, learning, and
   target roles, reviewed script/region variants, and required LTR/RTL metadata.
4. Catalogue-aware readiness remains part of release evidence and continues to fail
   closed on missing, incomplete, corrupt, or digest-drifted catalogue state.

Do not invent a production catalogue version, digest, or admin interface here.

## Bound prior evidence

| Binding | Path / identity |
|---------|-----------------|
| Spec assumption | `specs/001-language-profile-onboarding/spec.md` Assumptions (versioned catalogue required; administration out of scope) |
| Data-model exactly-one-active | `specs/001-language-profile-onboarding/data-model.md` `language_catalogue_versions` |
| T063 bootstrap provider | `backend/crates/lewo_tests/tests/profile_catalogue_bootstrap.rs` |
| T324 acceptance record | `artifacts/acceptance/record.md` (Phase 26 gate files not written there) |
| T325 onboarding block | `artifacts/rollout/policy-principal-gate.md` (access/consent gate independently closed) |

## Non-claims

- T326 did **not** implement catalogue administration or a new catalogue version.
- This file is **not** passing evidence that production guided onboarding is enabled.
- Neighboring T325 policy-principal, T327 Ansible sinks, T328 browser matrix, T329
  Firebase privacy, T330 experiment activation, T331 early-dependency index, and T332 RC
  summary are out of scope.
- Secrets, tokens, credentials, issuer/subject values, and environment dumps are not
  recorded here.
