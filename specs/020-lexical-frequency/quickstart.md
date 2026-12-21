# Quickstart: Validation

1. `cd backend && cargo test --locked --package lewo_tests --test knowledge_normalization --test knowledge_serbian --test knowledge_serbian_import --test knowledge_identity_preservation --test knowledge_frequency --test knowledge_frequency_import --test knowledge_coverage --test knowledge_meaning_order`
2. Export the frequency files with `deploy/scripts/export_frequency.py` as the runbook describes, and note both digests.
3. On a workstation database: `import` and `activate` the pinned dictionary, then `frequency` twice, `rank`, `queue --limit 20`,
   `coverage --top 1000,3000`.
4. Look up `собака`, `замок`, `живот`, `mleko` and `run`.

## Acceptance on the pinned file

After the campaign, before the release, the coordinating agent measures SC-001 to SC-005 on the workstation or the test stand and writes
`evidence/pinned-file.md`. This is not a task of the campaign, because the 2.9 GB file is not part of the repository. If a criterion fails, the
owner decides. Production import and activation need separate approval.
