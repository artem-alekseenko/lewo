# Language profile

Prefix `LPR`. This module describes the language catalogue, the learner's language set with its versions, the operations that change it,
and the module and storage boundaries of the backend that the language profile introduced. Coverage:
[`001.md`](../../specs/031-current-state-baseline/coverage/001.md) (rows with `LS`, the `DM` rows, ADR-0001, ADR-0002) and
[`030.md`](../../specs/031-current-state-baseline/coverage/030.md) (the catalogue rules and the ADR of 030).

The backend code is in `backend/crates/language_profile`; its tables are in the schema `language_profile`
(`backend/migrations/language_profile`). The onboarding screen that shows the catalogue belongs to onboarding; the account binding of the
profile head is IDA-017.

## Catalogue

- **LPR-001**: The product languages are English, Russian and Serbian. They are read from one reviewed file,
  `backend/bootstrap/language-catalogue/catalogue.json`, with schema version 1 and catalogue version 2. It holds five options: `en`, `ru`,
  `sr`, `sr-Cyrl` and `sr-Latn`. Every option is left-to-right, has no region and supports the native, learning and target roles. `sr`
  requires a script selection; Serbian is ekavian in both scripts. No other part keeps its own list of languages: the dictionary takes its
  declared languages from this file, and the dictionary rules and the web language names are compared with it by tests.
- **LPR-002**: The identity of an option never changes. `en` is `1d58cb8a-8e79-4a42-9e51-8ce19019b980`, `ru` is
  `5e3a8df3-4fc2-46b8-ae5d-2d4c91a66e70`, `sr` is `67a6f6bf-c311-41ac-89df-c11b0f04e6d8`, `sr-Cyrl` is
  `7a2a1dc6-12ce-4e8f-b932-21c8a8a985d5` and `sr-Latn` is `8d13dd39-3f3c-43c9-a807-94d5c9858b95`, the identifiers of version 1. A later
  version that gives an identifier another tag, or gives an existing tag a new identifier, is refused.
- **LPR-003**: The file states its `contentDigest`: SHA-256 of the projection `lewo-language-catalogue-digest-v1` described in the README of
  its directory. The schema and the catalogue are embedded into the image at compile time; no runtime path, environment variable or setting
  changes the published source. A file whose options are not unique, not canonical BCP 47, not NFC, whose script variants are missing or
  whose digest disagrees is refused before publication.
- **LPR-004**: The catalogue step runs after the migrations and publishes the embedded catalogue in one transaction, so that exactly one
  version is active and the previous one is retired. Migrations alone add no catalogue row. Publishing the same version with the same
  digest again changes nothing. A lower version, the same version with another digest and a digest already used by another version are
  refused. A failed publication rolls back and leaves the previous version active. A published version accepts no new option.
- **LPR-005**: After version 2 is published, the catalogue step of an earlier image refuses its version 1 as lower, so that image does not
  start. A rollback is a new release with a higher catalogue version. A database that had version 1 keeps it, with its 14 options, as
  retired history that no learner sees.
- **LPR-006**: Readiness fails while no catalogue is active or while the digest of the active snapshot disagrees with its options.

## Language set

- **LPR-007**: A language set holds one native option, one learning option and from one to five target options. The learning option may also
  be a target and may equal the native option. Because the native option cannot be a target and `sr` needs a script, a learner can choose
  at most three targets from the current catalogue.
- **LPR-008**: A save is checked in this order and the first failure is returned: an option unknown to the catalogue or not supported for
  its role returns `unsupported_language`; an option that requires a script returns `writing_system_required`; no target returns
  `target_language_required`; more than five targets return `target_language_limit_exceeded`; a repeated target returns
  `duplicate_target_language`; the native option among the targets returns `native_language_is_target`. A refused save changes nothing.
- **LPR-009**: A new save is checked against the active published catalogue. An option outside it, including every option that version 2
  removed, is refused in each role with `unsupported_language`.
- **LPR-010**: Targets are compared as a set: their input order changes neither equality, versioning nor idempotency. They are stored sorted
  by option identifier.
- **LPR-011**: Each option keeps its direction, script and region, and options that differ only in script or region stay distinct. The
  current catalogue has no right-to-left or regional option; this rule is tested on fixture catalogues.

## Versions

- **LPR-012**: The first valid save creates version 1 and the profile head. Each changed save inserts exactly the next version and moves the
  head to it in the same transaction. The head is the only mark of the active version: a user has at most one active language set, and no
  version carries an active flag of its own. The transaction locks the operation row and then the head row, and takes the time from the
  database after the locks.
- **LPR-013**: A save whose normalized selection equals the active one returns the active version with `changed=false` and creates no
  version.
- **LPR-014**: A changed save carries the active version the client observed. A stale value returns `language_set_version_conflict` and
  changes nothing. Of two changed saves from the same version, exactly one is accepted.
- **LPR-015**: A stored version is immutable: its native, learning and target options, its catalogue version and its normalization rule
  version are never rewritten. The runtime role cannot update these columns.
- **LPR-016**: When an option leaves the active catalogue or loses support for a role, stored versions stay unchanged and readable against
  the catalogue version they were accepted under. A read marks each stored option with its current support. A new save must replace or
  remove such an option.
- **LPR-017**: A learning unit stores the language set and the version it was created under. Saving a word with a version that is no longer
  active returns `language_set_changed`. The runtime role cannot update a learning unit, so a later change of the profile does not rewrite
  its version.

## Operations

- **LPR-018**: Every profile mutation uses an `OperationId` authorized when the screen document is issued, bound to the product user, the
  session and the document, and expiring seven days after issue. Before expiry one user, operation and canonical payload give one result:
  an exact retry, also 100 concurrent ones, replays it, and a changed payload returns `operation_identifier_reused`. The canonical payload
  includes the server-resolved `AccountBindingId` and never `ProductUserId` or a binding from the client. At or after expiry every payload
  returns `operation_expired`.
- **LPR-019**: The canonical payload is stored as a versioned HMAC-SHA-256 with its key identifier. Full operation rows are kept for 90 days
  and then compacted, idempotently, to a tombstone that holds only the operation identifier, the owner and the expiry. An identifier with a
  tombstone is never accepted as a new operation.
- **LPR-020**: Creating version 1 appends `FirstLanguageSetAcceptedV1` to the profile outbox in the same transaction; when the append fails,
  no version is created. The event carries no language values. A worker claims events with `SKIP LOCKED`; acknowledgement is idempotent, and
  a failure is retried until the attempts are exhausted.

## Onboarding experiment invariants

The onboarding experiment measures how learners reach their first language set; its flow belongs to onboarding.

- **LPR-023**: One product user and experiment version have at most one assignment and at most one counted exposure. A repeated
  assignment or exposure returns the stored row and does not overwrite it.
- **LPR-024**: One counted exposure has at most one outcome: a completion when the first language set is accepted less than 24 hours after
  the canonical exposure time, otherwise an abandonment once that window has passed. Completion and abandonment exclude each other, and an
  `onboarding_exited` event is never an outcome of its own: repeated exits give no second abandonment.

## Module and storage boundaries

- **LPR-021**: The backend is one Rust process. Each domain module is its own crate (`identity_access`, `account_policy`,
  `language_profile`, `onboarding`, `knowledge`, `learning`) with the namespaces `domain`, `application`, `infrastructure` and `interface`.
  `api_runtime` composes them and owns no business data; `shared_kernel` holds only product identifiers and server time. Domain code uses no
  Axum, SQLx, Serde wire, Firebase or OpenTelemetry types, and application code holds no SQL. Modules interact through application ports or
  versioned events, and the composition does not import a module's infrastructure.
- **LPR-022**: PostgreSQL is the only durable store, accessed through SQLx 0.9. Each module owns one schema; its runtime role uses only that
  schema, and no foreign key crosses schemas. A separate migration role applies the migrations in their own step before the catalogue step.
