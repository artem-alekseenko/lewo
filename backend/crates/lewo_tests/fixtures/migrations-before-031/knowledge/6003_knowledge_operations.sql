-- knowledge operational tables: L1 lookup records, quota ledger, sense references and
-- the event inbox (018 / T007). No user identifier columns (DM-006, FR-014) and no
-- foreign keys to other schemas (ADR 0003 section 9). Identifiers and timestamps are
-- written by the runtime with PostgreSQL server time; no column DEFAULT issues them.

-- L1 lookup record (FR-014, ADR 0003 section 7). The source is reached through its
-- version. Outcomes are the v1 LookupOutcome values. Deleted 60 days after creation.
CREATE TABLE knowledge.lookup_records (
    lookup_record_id uuid NOT NULL,
    source_version_id uuid NOT NULL,
    lang text COLLATE "C" NOT NULL,
    lookup_key text NOT NULL,
    requested_langs text[] NOT NULL,
    outcome text NOT NULL,
    created_at timestamptz NOT NULL,
    CONSTRAINT lookup_records_pkey PRIMARY KEY (lookup_record_id),
    CONSTRAINT lookup_records_version_fkey
        FOREIGN KEY (source_version_id)
        REFERENCES knowledge.source_versions (source_version_id)
        ON DELETE RESTRICT,
    CONSTRAINT lookup_records_lang_len_chk CHECK (char_length(lang) BETWEEN 2 AND 35),
    CONSTRAINT lookup_records_lookup_key_len_chk CHECK (
        char_length(lookup_key) BETWEEN 1 AND 512
    ),
    CONSTRAINT lookup_records_requested_langs_chk CHECK (
        cardinality(requested_langs) BETWEEN 1 AND 64
        AND array_position(requested_langs, NULL) IS NULL
    ),
    CONSTRAINT lookup_records_outcome_chk CHECK (
        outcome IN ('found', 'partial', 'not_found', 'source_unavailable')
    )
);

CREATE INDEX lookup_records_key_idx
    ON knowledge.lookup_records (source_version_id, lang, lookup_key);

CREATE INDEX lookup_records_created_at_idx ON knowledge.lookup_records (created_at);

-- L1q quota ledger (research R7). Reservation and settlement are single conditional
-- updates; the limit and margin come from the source declaration.
CREATE TABLE knowledge.source_quota_ledger (
    source_id text COLLATE "C" NOT NULL,
    period_start timestamptz NOT NULL,
    used bigint NOT NULL,
    reserved bigint NOT NULL,
    exhausted_until timestamptz NULL,
    CONSTRAINT source_quota_ledger_pkey PRIMARY KEY (source_id, period_start),
    CONSTRAINT source_quota_ledger_source_id_chk CHECK (
        source_id ~ '^[a-z0-9]+(-[a-z0-9]+)*$' AND char_length(source_id) <= 64
    ),
    CONSTRAINT source_quota_ledger_used_chk CHECK (used >= 0),
    CONSTRAINT source_quota_ledger_reserved_chk CHECK (reserved >= 0),
    CONSTRAINT source_quota_ledger_exhausted_chk CHECK (
        exhausted_until IS NULL OR exhausted_until > period_start
    )
);

-- Sense references from learning outbox events (research R8). unit_id is an opaque
-- LearningUnit id, not a user id. There is no foreign key to senses: learning tolerates
-- a removed referenced candidate (ADR 0002), so delivery must not fail on it.
CREATE TABLE knowledge.sense_references (
    sense_id uuid NOT NULL,
    unit_id uuid NOT NULL,
    CONSTRAINT sense_references_pkey PRIMARY KEY (sense_id, unit_id)
);

CREATE INDEX sense_references_unit_idx ON knowledge.sense_references (unit_id);

-- Processed inbound event ids, so that redelivered events are consumed once (R8).
CREATE TABLE knowledge.inbox_processed_events (
    event_id uuid NOT NULL,
    processed_at timestamptz NOT NULL,
    CONSTRAINT inbox_processed_events_pkey PRIMARY KEY (event_id)
);
