# Multi-source lifecycle findings

Found on 2026-12-23 while checking how a second dictionary source would fit. Read from code at `64e0015`, not reproduced by a test. With one
source none of them affects users. Settle them before a second `KnowledgeSource` is activated.

| # | Finding | Where | Effect with a second source |
|---|---|---|---|
| 1 | Activation confirms a source's entries only on concepts that this source created, and deletes the rest of its entries | `knowledge/src/infrastructure/revalidation_store.rs`, `application/revalidate.rs` | A translation that only the second source gave inside a Wiktionary concept becomes `withdrawn` until the word is looked up again |
| 2 | Import and activation name Wiktionary in code; the command takes no source | `knowledge/src/interface/snapshot_import.rs` | A second snapshot cannot be imported |
| 3 | Attribution and metric labels list Wiktionary only | `api_runtime/src/composition/vocabulary.rs`, `api_runtime/src/observability/signals.rs` | Missing attribution, unlabelled metrics |
| 4 | Meaning ranks are read only for concepts created by Wiktionary | `knowledge/src/infrastructure/lookup_store.rs` | Concepts of the second source have no rank |
| 5 | An ambiguous match creates a new concept (ADR 0003 section 4, "no forced merge") | `knowledge/src/application/combine.rs` | Repeated meanings on the page; about 40% of the translated Wikidata senses in a simulation |

Finding 5 is an accepted rule, not a defect; the owner decides whether it suits a second source.
