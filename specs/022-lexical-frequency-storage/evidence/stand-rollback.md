# Rollback rehearsal on the test stand

Performed on 2026-12-22 on `test.lewo.app` with the owner's approval, following the
[020 quickstart](../../020-lexical-frequency/quickstart.md#rollback-rehearsal-on-the-test-stand) and the runbook section
"Запуск прошлого образа без `migrate`". Production was not touched. Logs: `/srv/lewo-knowledge/rehearsal-022/` on the host.

## Steps and results

| Step | Image | Result |
|---|---|---|
| State before | `febc0080…` (commit `8028672`, 018) | 78 lexemes, 239 concepts, 322 senses, 3 learning units, L0 1,947,241 / 946,496, migrations up to 6007 |
| Deploy 022 (`test` at `a661852`, workflow run 51141893058) | `1f0896ed…` | Migrations up to 6011, `/live` and `/ready` 200 |
| `import` of the pinned file, label `enwiktionary-2026-10-01-lewo022` | 022 | 425 s; report equal to the workstation (`sr_ekavian_pair` 2,003, `sr_derived_latin` 563, `duplicates` 4,208) |
| `activate` right after import | 022 | 7 s |
| `frequency` Wordfreq and WordNet | 022 | 10 s and 6 s; 321,180 and 206,941 rows |
| `rank` | 022 | **Stopped** by the memory guard after 57 s: host free memory fell under 250 MB (see finding 1) |
| Previous image without `migrate` (`compose-step.sh up -d --no-deps app`) | `febc0080…` | `/live` 200, site 200, API answers (401 without session); `/ready` 503 `migration_version_mismatch` (finding 2) |
| `import` with the previous image, label `enwiktionary-2026-10-01-r018` | 018 | 400 s, report equal to the 018 import |
| `ANALYZE` of L0 by hand, then `activate` | 018 | 2 s |
| Check | | No lexeme, concept, sense or learning unit lost; learning units byte-equal to the state before; L0 rows of every version kept |
| Redeploy 022 by rerunning the workflow | `10ac60a5…` (rebuild of the same commit) | `/ready` 200 |
| `import` and `activate`, label `enwiktionary-2026-10-01-lewo022-r2` | 022 | 412 s and 8 s; no identifier lost, no status change, learning units byte-equal |

Saving a word through the interface was not part of the rehearsal: it needs an interactive Google sign-in. The three existing learning
units were checked instead.

The database is 5,026 MB after four imports; superseded versions are deleted by retention.

## Findings

1. **`rank` does not fit the host.** Peak resident memory of `rank` is 1.45 GB on the workstation (coverage: 83 MB), plus PostgreSQL
   work for 1.49 million inserted units. The stand host has 3.9 GB, about 1.9 GB available, and also runs production. The queue has to
   be built in bounded parts before `rank` can run on the server.
2. **The previous image reports not ready.** Its readiness check expects exactly its reviewed migration ledger, so after rollback
   `/ready` answers 503 `migration_version_mismatch` while the app serves requests. Monitoring and any check that waits for `/ready`
   treat it as failed. The runbook rollback section does not say so.
3. **The previous image does not analyse before activation.** On the stand the activation took 2 s after a manual `ANALYZE`; without
   it, the 018 activation can stall as in the 020 evidence. The runbook should say to run `ANALYZE` as the migration owner first.
