# L0 measurement on the pinned file

- Task: LEWO-018-T066
- Status: **CANCELLED BEFORE MERGE** (owner decision, 2026-12-21). Nothing was measured.

## Why

The executor had no network, Docker or stand access. The only isolated stand is
test.lewo.app, which is updated through a push to `test`. The owner cancelled the task as a
merge condition. `LEWO_VOCABULARY_ENABLED` is false by default, and nothing is imported
until an operator follows `deploy/ansible/knowledge-import-runbook.md`, so the release is
safe without these numbers.

## What is still owed, and when

Record here at the first import of the pinned file on the isolated stand, before the flag
is enabled on production:

| Measure | Limit | Result |
| --- | --- | --- |
| Import duration | ≤ 60 min (R5) | open |
| Peak resident memory of `knowledge_import` | record | open |
| L0 rows and bytes per language | ≤ 3 GiB in total (R5) | open |
| Dropped rows per reason | record | open |
| SC-003: 1,000 most frequent English words, set en, ru, fr | ≥ 90% | open |

SC-003 is the important one. By decision D8 the dictionary is the only source of
translations, so low coverage means many Draft entries. Below 90%, stop and ask the owner
before enabling the flag. No tool for the SC-003 measurement exists yet.
