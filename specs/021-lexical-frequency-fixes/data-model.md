# Data Model: Lexical Frequency Follow-up Fixes

## Migration 6010

`backend/migrations/knowledge/6010_l0_maintain.sql`:

```sql
GRANT MAINTAIN ON knowledge.l0_entry_senses, knowledge.l0_translations TO lewo_knowledge_import;
```

No table, column, index or key changes.

## Rows

- `l0_translations.variant_tags` of Serbian rows hold, in this order, script tags (`Latin`, `Roman`) and then the labels `Ekavian`,
  `Serbia`, `Serbian` that the source gave. At most 16 tags, as checked today.
- `provenance_entries` of new senses name `wiktextract-mapping/3`.

## Rules

- Ekavian pairs: as 020 data-model, but the rows of one meaning are those of all lines of the snapshot with that concept key.
- Derived Latin rows are made after pairs are dropped, as in 020.
