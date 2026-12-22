# Quickstart: Validation

## Tests

`cd backend && cargo test --locked --package lewo_tests --test knowledge_normalization --test knowledge_serbian --test knowledge_serbian_import --test knowledge_identity_preservation --test knowledge_previous_image --test knowledge_frequency --test knowledge_frequency_files --test knowledge_frequency_import --test knowledge_frequency_queue --test knowledge_frequency_currency --test knowledge_wordnet_link --test knowledge_coverage --test knowledge_meaning_order`

Changed existing targets: `knowledge_wiktextract_mapping`, `knowledge_snapshot_import`, `knowledge_lookup`, `knowledge_combining`,
`knowledge_revalidation_retention`, `knowledge_storage_first_reuse`, `knowledge_domain`, `vocabulary_http`, `knowledge_migrations`,
`profile_migration_smoke`, `knowledge_role_grants`; the whole suite runs as `cargo test --locked --workspace`.

## Workstation run

1. Get `large_en.msgpack.gz` from the Wordfreq 3.1.1 package and `WNdb-3.0.tar.gz`; check the digests in [research.md](research.md) R4 and R5.
2. `import` and `activate` the pinned dictionary, then `frequency` for both sources, `rank`, `queue --limit 20`, `coverage --top 1000,3000`.
3. Look up `собака`, `замок`, `живот`, `mleko` and `run`. Import one source again: `unchanged`, and `queue` still works.

## Acceptance on the pinned file

After the campaign, before any release, the coordinating agent measures on the workstation and writes `evidence/pinned-file.md`. This
is not a campaign task, because the 2.9 GB file is not part of the repository. If a criterion fails, the owner decides.

**Pinned list**: `content/2018/en/en_50k.txt` of `hermitdave/FrequencyWords`, commit `072bbed282316a23651aa7068c7173aa7898cf80`, SHA-256
`5351ff405b1126ef555791dd4d9798a48e3e9a501a9fc481a9da957752cfb458`. First 1,000 words matching `[a-z]+`, one per line with a final newline:
SHA-256 `be4f6ba54bad1e99c8078b7d93f86324567458003e3b57341617660ac5546014`. 018 did not store its list; this is its documented method.

| Measure | Method | Limit |
|---|---|---|
| Lookup correctness (SC-001) | For each word of the list, every `ru`, `sr-Cyrl`, `sr-Latn` translation without marks is looked up in its language; it counts when the meaning is returned | ≥ 99% |
| Serbian scripts (SC-002) | Meanings with a row per script in the active version | `sr-Latn` ≥ `sr-Cyrl` |
| 018 measure (SC-003) | Method of 018 `evidence/l0-measurement.md` on the list | ≥ 95% |
| p95 lookup (SC-004) | 8 parallel repeated lookups of the list, `en`, `ru`, `sr-Cyrl`, before and after; first lookups recorded too | ≤ +20% |
| Identity (SC-005) | Identifiers of lexemes, concepts, senses and units before and after activation | Equal except counted withdrawals |
| Durations (SC-006) | Wall time of `import`, `activate`, both `frequency` runs, `rank` | 60 / record / 10 / 10 min |
| Storage (SC-007) | `pg_database_size` and per-table sizes before and after | ≤ +200 MB |
| Coverage | `coverage --top 1000,3000,10000` | Recorded |

## Rollback rehearsal on the test stand

With owner approval for the stand: migrate and import with the new image, then deploy the previous image, which is the image deployed on
the stand before this feature (record its commit and digest). Look up and save a word, run
`import` and `activate` of the pinned file with the previous image, and check that no L0 row and no user entry is lost. Then deploy the
new image again. Production steps need separate owner approval, and a release keeps the existing `production-candidate/readiness` check
and release procedure unchanged.
