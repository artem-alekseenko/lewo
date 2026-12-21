# Implementation Plan: Vocabulary Core

**Branch**: `018-vocabulary-core` | **Date**: 2026-12-20 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `specs/018-vocabulary-core/spec.md`

## Summary

An adult user looks up a word in one language of their `LanguageSet`, chooses a meaning
found in a locally imported English-Wiktionary snapshot, and creates a personal
`LearningUnit` (US1, US4). Lookups are storage-first: the shared knowledge base is reused
across users (US2). Every result carries provenance and CC BY-SA attribution (US6).

The design adds:

- two modules, `knowledge` and `learning`, under ADR 0002;
- the provider mechanism of ADR 0003: port, declarations, registry, quota guard and
  deterministic combining;
- an operator import binary (feature ADR 0001);
- one TypeSpec v1 contract;
- a web vocabulary feature behind `LEWO_VOCABULARY_ENABLED`.

## Technical Context

**Language/Version**:

- Rust 1.100.1, edition 2024;
- TypeScript and Vue 3 for web;
- TypeSpec 1.14.0 and Node from `.nvmrc`.

**Primary Dependencies**:

- Existing pins: SQLx 0.9.1, Axum and Tokio, `unicode-normalization` 0.1.26,
  `serde_json`, `sha2`.
- New: `flate2` with the `miniz_oxide` backend (feature ADR 0001).

**Storage**: PostgreSQL 19. New schemas `knowledge` (migrations 6xxx) and `learning` (7xxx),
plus role grants in each band after its tables (knowledge/6004, learning/7002), both bands registered in the reviewed migrator. No new store (D5).

**Testing**:

- Rust unit and property tests;
- `lewo_tests` database integration, architecture, migration and fault tests;
- contract fixtures;
- web unit tests, Playwright e2e and axe;
- the k6 load test for SC-002.

**Affected Platforms**: Backend and web. Android and iOS get only the shared contract, and
their native UI is out of scope by the spec.

**Project Type**: Modular monolith (Rust workspace) with a Vue web client.

**Performance Goals**: SC-002. At 25 concurrent users over 5 minutes with half of the
lookups hitting stored knowledge, p95 is under 500 ms for lookup and save, with errors
under 0.5%. Import takes at most 60 minutes on the pinned file (research R5).

**Constraints**:

- no outgoing network call on lookup (FR-018);
- no AI;
- free quota only;
- typed text never in logs or metrics;
- 10,000 entries per user;
- CL-002 rate limits.

**Scale/Scope**:

- about 1,000 first-year users;
- L0 at most 3 GiB (to be measured);
- 7 HTTP operations;
- 1 web feature with list, lookup, detail and "About the data" views.

**Module Boundaries**:

- `knowledge` owns L0–L2, provenance, quota and references.
- `learning` owns `LearningUnit`s and operations.
- `language_profile` is read through its public interface.
- `api_runtime` composes routes, workers and binaries.
- No cross-schema SQL.

**External Contracts**: `specs/018-vocabulary-core/contracts` ([README](contracts/README.md)),
consumed by web now and native clients later. Major version v1.

**Offline and Time Rules**:

- Client UUID operation ids with a 7-day replay window.
- Lookup is online only; save, confirm and delete can be queued.
- Every deadline (60 days, 5 days, 7 days, quota periods) uses PostgreSQL server time.

**Security and Privacy**:

- Firebase principal and account policy, as in the existing APIs.
- Ownership on every entry operation.
- Separate database roles, including the operator import role.
- No user id in `knowledge`.
- L1 is kept 60 days; L3 follows the CL-001 deletion deadlines.
- No child data.

**Observability**: Spec metrics with bounded labels (`operation`, `outcome`, `source`,
`result`), structured logs without typed text, spans per source call, and the CL-002 alert
thresholds plus quota and no-active-version alerts.

**AI and Cost**: No AI. Paid calls are impossible because of the quota guard. Disk use is
at most 3 GiB. Spending stays within the USD 100 per month envelope.

**Compatibility and Migration**:

- Additive schemas and API.
- The flag is off by default.
- Rollback to the previous image leaves the new schemas unused.
- The snapshot is loaded by the operator command, not by migrations.

**Delivery**:

- Same non-root image; the new `knowledge_import` binary is in the image.
- Compose gets `LEWO_DATABASE_KNOWLEDGE_IMPORT_URL` for the operator.
- Readiness is unchanged. A missing active version degrades lookup to
  `source_unavailable` (FM-008) and does not fail readiness.

**Accessibility and Localization**:

- Keyboard radio groups.
- `lang` and `dir` on every form, including RTL `ar` and `he`.
- The native-language cue, with the English gloss marked `lang="en"`.
- i18n strings in all UI locales.
- WCAG 2.2 AA.

## Constitution Check

Pre-research and post-design results (constitution 2.0.0):

| Principle Area | Gate | Status | Evidence |
|----------------|------|--------|----------|
| Domain model | Canonical concepts separate; Ready covers set; subject types | PASS / PASS | data-model.md; spec DM-001..009; `grammar_pattern` in the model, not produced |
| TypeSpec contracts | TypeSpec first, pinned, stable, CI drift check | PASS / PASS | contracts/README.md; verify-generated.sh gains this project |
| Backend-driven UI | Semantic, allowlisted screen data | N/A / N/A | The spec uses a client-owned screen over a data API; there is no screen document |
| Experiments | Flags separate from experiments | PASS / PASS | Flag only, no experiment (research R9) |
| Modular architecture | Enforceable boundaries | PASS / PASS | ADR 0002; architecture tests extended to the new crates |
| Learning core | Reproducible scheduling | N/A / N/A | No scheduling or evaluation, which is feature 019; status is derived deterministically (DM-003) |
| AI dependency | Provider-neutral AI with records | N/A / N/A | No AI; `machine_learned` sources cannot be registered |
| Offline and idempotency | Operation ids, sync, caches, time | PASS / PASS | Spec Offline Behavior; data-model `VocabularyOperation` |
| Security and child safety | Least privilege, limits, rights | PASS / PASS | Roles in data-model.md; spec Security section; adult-only |
| Observability and cost | Bounded labels, attribution | PASS / PASS | Spec Observability and Cost; no paid operation |
| Risk-based testing | Tests mapped to risks | PASS / PASS | Test strategy below |
| Container delivery | Non-root image, migrations, Compose | PASS / PASS | Delivery above; feature ADR 0001 |
| Accessibility and localization | Platforms, text, direction | PASS / PASS | Spec A11y and L10n; research R3, R4 |
| Simplicity and ADRs | ADR per trigger | PASS / PASS | docs/adr/0001–0004; feature [adrs/0001](adrs/0001-dictionary-snapshot-import.md) for the import binary, role and `flate2` |

No violations. Complexity Tracking is empty.

## Design and Verification

**Architecture decisions**: The plan reuses ADR 0001–0004 and adds feature ADR 0001.

- The provider port lives in `knowledge::application::ports::KnowledgeSource`.
- The registry is configuration under `LEWO_KNOWLEDGE_SOURCES`, with
  `wiktionary-en-wiktextract` as the default list.
- Test sources implement the same port inside `lewo_tests`. A test source with a declared
  quota exercises the guard.
- No online adapter ships in 018.

**Domain and failure behavior**: See [data-model.md](data-model.md). Failure handling
follows spec FM-001..FM-014:

- Adapter timeouts are 2 s (FM-010).
- Quota refusal skips the source (FM-009).
- Activation is a resumable job with an atomic switch (FM-012).
- Concurrency uses an advisory lock plus natural-key upserts (research R6).

**Contract pipeline**: See [contracts/README.md](contracts/README.md).

- The project uses the same pins and emitter options as 004.
- Output goes to `generated/`.
- `verify-generated.sh` is extended.
- Fixtures are classified in `manifest.json`.
- Backend validates requests with the existing `jsonschema` against the generated JSON
  Schema, as the existing routes do.
- Web uses the generated types with ajv in `web/src/shared/contracts`.

**Compatibility and rollout**: The release goes in this order:

1. Merge with the flag off.
2. The image runs migrations 6xxx and 7xxx and the role grants.
3. After separate owner approval, the operator imports the pinned snapshot and activates
   it on production.
4. The operator turns on `LEWO_VOCABULARY_ENABLED`.

Rollback switches the flag off or redeploys the previous image. Schemas remain in place
and are harmless.

**Trust and privacy**:

- The actors are an authenticated adult and the operator (CLI only).
- Cross-user access is denied as `not_found`.
- Inputs are limited: 16 KiB body, 100 scalars per form, at most 7 languages, import lines
  of at most 1 MiB.
- Audit covers save, confirm, delete, import and activation.
- Export and deletion are contributed by `learning` only.
- Knowledge holds no user id.
- The L1 record has no user id and is kept 60 days. The privacy notice text is a
  documentation task.

**Offline recovery**: Spec Offline Behavior. The web queue replays in creation order.
`language_set_changed` and `knowledge_changed` route the item back to the lookup.

**AI quality and spend**: N/A, because there is no AI. Combining is deterministic and
versioned (`knowledge-combining/1`). The quota guard makes paid overage impossible
(SC-005).

**Signals and performance**:

- SC-002 is measured with k6 in the isolated stand on the fixture snapshot at 50% hit rate.
- Metrics and alerts are as in the spec.
- `observability_metric_label_prohibition` is extended to the new metric names.

**Experiments**: N/A. Only the flag `LEWO_VOCABULARY_ENABLED` is used.

**Platform matrix**:

- Web on the latest two Chrome, Edge, Firefox and Safari (CL-002).
- Fixture languages cover every catalogue tag, including RTL `ar` and `he`, `sr`
  Cyrl/Latn and `zh` Hans/Hant.
- Pronunciation is out of scope.

**Operations**:

- A runbook section in `deploy/` documents the import and activation commands.
- The new database URL is supplied by environment only; there are no secrets in the
  image.
- The pinned file is downloaded by the operator.

### Risk-based test strategy

| Story, FR/AC/DM/FM/SC or risk | Level and rationale | Fixture, dataset or matrix | Observable pass/fail evidence |
|---|---|---|---|
| DM-001..009 | Domain unit and property tests: invariants are pure logic | Generated units, 2–7 languages | All properties hold |
| DM-005, R4 | Unit tests per language: normalization errors split lookups | NFC/NFD, case, tashkeel and niqqud, sr Cyrl/Latn | Keys equal or differ as specified |
| FR-017, R2, R3 | Mapping tests: source shape is the main data risk | `wiktextract/v1.jsonl.gz` excerpt for all catalogue tags | Expected `Concept`s, `Sense`s and tags; dropped-row counts |
| FR-003, US2, AC-US2-001/002 | Database integration and concurrency | Counting test source; 50 × 3 forms and sets; 100 parallel runs | Call counts; identical identifiers |
| FR-011 quota, FM-009, SC-005 | Property and integration tests | Quota 10, 50 concurrent reservations, 429 replies | Never above margin; exhaustion until reset |
| FR-011 combining, DM-008 | Property tests | Two test sources: agreeing, partial, conflicting | Stable output; support counts |
| FR-015/016, US5, FM-011/012 | Integration tests | Fixture v1 and v2, corrupt file, interrupted activation | AC-US5-001/002 |
| Retention FR-014/016 | Integration with controlled clock | 59/61 days; 4/6 days | Exact deletion |
| FR-004/005/019, US4 | Integration tests | Fixture without `he`, then v2 | Draft then Ready |
| FR-006, AC-US1-002 | Integration tests | 100 retries; conflict | One entry |
| FR-009, FR-022, AC-US3-001/002 | Integration tests | Two owners, 120 entries | Isolation; export; knowledge digest unchanged |
| FR-018, FR-021 | Architecture tests | Crate and SQL inventory | No cross-schema SQL; no HTTP client in `knowledge` lookup path |
| FR-023 | Contract generation and fixtures | `fixtures/v1` | Reproducible; fixtures classified correctly |
| FR-020, FR-024, A11y | Web unit, e2e and axe | ru/en/fr and en/ru/he sets; keyboard flow | Tests and axe pass |
| Migrations | Migration replay | Empty database; database with 001/004 data | Forward replay; unique versions |
| SC-002 | k6 load test | 25 users, 5 min, fixture snapshot | Thresholds met |
| R5 | Measurement on pinned file | Real file, isolated stand | `evidence/l0-measurement.md` within limits, or stop |

The spec states its omitted types: AI evaluation, A/A, real third-party sources and extra
backup/restore. CI checks: contract drift, architecture boundaries, migration
uniqueness, `cargo deny` with `flate2`, and secret scanning.

## Project Structure

### Documentation (this feature)

```text
specs/018-vocabulary-core/
├── spec.md, plan.md, research.md, data-model.md, quickstart.md
├── contracts/ (README.md now; TypeSpec, fixtures and generated/ from tasks)
├── adrs/0001-dictionary-snapshot-import.md
├── evidence/ (measurement outputs from tasks)
└── tasks.md (speckit.tasks)
```

### Source Code (repository root)

```text
backend/crates/knowledge/src/{domain,application,infrastructure,interface}
backend/crates/learning/src/{domain,application,infrastructure,interface}
backend/migrations/knowledge/6xxx_*.sql
backend/migrations/learning/7xxx_*.sql
backend/migrations/knowledge/6004_knowledge_roles.sql
backend/migrations/learning/7002_learning_roles.sql
backend/crates/api_runtime/src/http/routes/vocabulary.rs
backend/crates/api_runtime/src/bin/knowledge_import.rs
backend/crates/api_runtime/src/workers/ (learning outbox → knowledge references; retention)
backend/crates/lewo_tests/{tests,fixtures/wiktextract}
specs/018-vocabulary-core/contracts/
web/src/features/vocabulary/{domain,application,infrastructure,interface}
deploy/ (compose env, runbook section)
```

**Structure Decision**: Two new crates follow the existing four-layer module pattern. They
expose only application ports. `api_runtime` composes HTTP, workers and the operator
binary.

## Complexity Tracking

None.
