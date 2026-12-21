# Quickstart: Vocabulary Core (018)

Validation guide. Contracts: [contracts/README.md](contracts/README.md). Model:
[data-model.md](data-model.md).

## Prerequisites

- The local stack from the repository root README: PostgreSQL 19 through Compose, the
  Rust toolchain from `rust-toolchain`, and Node from `.nvmrc`.
- Migrations applied: `cargo run -p api_runtime --bin migrate`.
- The test snapshot fixture `backend/crates/lewo_tests/fixtures/wiktextract/v1.jsonl.gz`
  and its digest file. Both are created by the fixture task. The real pinned file is not
  needed locally.

## Import and activate the fixture

```bash
LEWO_DATABASE_KNOWLEDGE_IMPORT_URL=... \
  cargo run -p api_runtime --bin knowledge_import -- import \
  --file backend/crates/lewo_tests/fixtures/wiktextract/v1.jsonl.gz \
  --sha256 "$(cat backend/crates/lewo_tests/fixtures/wiktextract/v1.sha256)" \
  --version-label fixture-v1
cargo run -p api_runtime --bin knowledge_import -- activate --version-label fixture-v1
```

Expected: a per-language report, then `activated fixture-v1`.

## Run with the flag on

```bash
LEWO_VOCABULARY_ENABLED=true cargo run -p api_runtime
npm --prefix web run dev
```

Expected end to end, with a seeded account whose set is ru native, en learning and fr target:

1. Look up `dog` in English. The result shows the animal meaning with cue «собака», the
   English gloss on a second line, and preselected translations ru and fr, each with a
   Wiktionary attribution link.
2. Save. The list shows one `Ready` entry.
3. With set {en, ru, he} and fixture word `fixture-no-he`, saving gives a `Draft` entry
   with `he` missing.
4. Import and activate `fixture-v2`. The Draft entry offers the Hebrew sense. Confirm it,
   and the entry becomes `Ready`.
5. "About the data" shows Wiktionary, `fixture-v2`, CC BY-SA 4.0 and the change notice.

## Checks

```bash
cargo test -p lewo_tests          # domain, integration, architecture, migration tests
bash scripts/contracts/verify-generated.sh
npm --prefix web run test:unit && npm --prefix web run test:e2e
```

## Measurement on the pinned file (isolated stand only)

Run the import on `raw-wiktextract-data.jsonl.gz` with its digest. Record rows, bytes,
duration and peak memory in `evidence/l0-measurement.md` (research R5). Do not run this
against production without separate owner approval.
