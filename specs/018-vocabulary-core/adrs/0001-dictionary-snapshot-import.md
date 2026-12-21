# ADR 0001 (feature 018): Dictionary Snapshot Import

- **Status**: Accepted (2026-12-20)
- **Date**: 2026-12-20
- **Related**: [ADR 0003](../../../docs/adr/0003-storage-first-acquisition-and-provenance.md),
  [ADR 0004](../../../docs/adr/0004-first-dictionary-source.md), [research](../research.md)
  R1, R5

## Requirement

ADR 0004 needs an operator import of a pinned 2.9 GB gzip file of JSON lines into L0. The
target is a single VPS with no spare 25 GB of disk, and the import must take at most 60
minutes (spec Cost Budget).

## Decision

1. **Binary.** A new one-shot binary `knowledge_import` in `api_runtime`, modelled on
   `import_catalogue`. It has two subcommands:
   - `import --file <path> --sha256 <digest> --version-label <label>`;
   - `activate --version-label <label>`.
   It starts no HTTP server and loads only its own database URL.
2. **Database role.** A new NOLOGIN capability role `lewo_knowledge_import` may write L0
   tables and run revalidation. The runtime role `lewo_knowledge` can only read L0 and
   write L1, L2 and the quota ledger.
3. **Decompression.** Streaming gzip with the `flate2` crate (pure-Rust `miniz_oxide`
   backend). This adds one production dependency.
4. **Loading.** Data is loaded in batches into a new `source_version` in status
   `imported`. Activation flips status in one transaction. Revalidation and cleanup of the
   previous version run as a resumable job.

## Alternatives

- Decompress outside the importer: needs 25 GB of temporary disk.
- Shell pipe into stdin: the digest no longer covers the artifact that the operator pinned.
- Import in a separate container image: a new deployment unit without need.

## Consequences

- `deny.toml` admits `flate2` and `miniz_oxide`.
- The production runbook gains import and activation steps, which run only after separate
  owner approval.
- Reversal removes one binary and one dependency. No data migration is needed.
