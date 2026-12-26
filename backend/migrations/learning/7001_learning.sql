-- Initial learning schema (feature 031, FR-007): the present form of feature 018.
-- Owning schema, personal vocabulary tables, the lewo_learning role and its grants.
-- Version band: 7xxx. All objects are schema-qualified. There are no foreign keys to
-- other schemas (ADR 0002): concept_id and sense_id are opaque knowledge identifiers and
-- product_user_id is the owner ProductUserId (data-model.md, module learning).
-- Typed forms are never stored here (FR-025). No seed rows. Role grants follow the tables.

CREATE SCHEMA learning;

COMMENT ON SCHEMA learning IS
  'Owns personal LearningUnits, their selections, vocabulary operations, audit and outbox.';

-- LearningUnit (DM-002..DM-004). One unit per owner and Concept (Edge Cases).
CREATE TABLE learning.learning_units (
    unit_id uuid NOT NULL,
    product_user_id uuid NOT NULL,
    concept_id uuid NOT NULL,
    language_set_id uuid NOT NULL,
    language_set_version bigint NOT NULL,
    typed_lang text COLLATE "C" NOT NULL,
    created_at timestamptz NOT NULL,
    CONSTRAINT learning_units_pkey PRIMARY KEY (unit_id),
    CONSTRAINT learning_units_owner_concept_key UNIQUE (product_user_id, concept_id),
    CONSTRAINT learning_units_language_set_version_chk CHECK (language_set_version > 0),
    CONSTRAINT learning_units_typed_lang_len_chk CHECK (
        char_length(typed_lang) BETWEEN 2 AND 35
    )
);

-- Owner list in server creation order and the per-owner 10,000 limit (FR-010).
CREATE INDEX learning_units_owner_created_idx
    ON learning.learning_units (product_user_id, created_at, unit_id);

-- Selected Sense per language of the LanguageSet version. Status is derived (DM-003).
CREATE TABLE learning.unit_selections (
    unit_id uuid NOT NULL,
    lang text COLLATE "C" NOT NULL,
    sense_id uuid NOT NULL,
    CONSTRAINT unit_selections_pkey PRIMARY KEY (unit_id, lang),
    CONSTRAINT unit_selections_unit_fkey
        FOREIGN KEY (unit_id)
        REFERENCES learning.learning_units (unit_id)
        ON DELETE CASCADE,
    CONSTRAINT unit_selections_lang_len_chk CHECK (char_length(lang) BETWEEN 2 AND 35)
);

-- VocabularyOperation: idempotent client operations kept for 7 days (FR-006, CL-002).
CREATE TABLE learning.vocabulary_operations (
    product_user_id uuid NOT NULL,
    operation_id uuid NOT NULL,
    kind text NOT NULL,
    payload_digest bytea NOT NULL,
    result jsonb NOT NULL,
    created_at timestamptz NOT NULL,
    expires_at timestamptz NOT NULL,
    CONSTRAINT vocabulary_operations_pkey PRIMARY KEY (product_user_id, operation_id),
    CONSTRAINT vocabulary_operations_kind_chk CHECK (kind IN ('save', 'confirm', 'delete')),
    CONSTRAINT vocabulary_operations_payload_digest_len_chk CHECK (
        octet_length(payload_digest) = 32
    ),
    CONSTRAINT vocabulary_operations_result_bound_chk CHECK (
        pg_column_size(result) <= 8192
    ),
    CONSTRAINT vocabulary_operations_expiry_chk CHECK (expires_at > created_at)
);

CREATE INDEX vocabulary_operations_expires_at_idx
    ON learning.vocabulary_operations (expires_at);

-- One record per accepted mutation (FR-025). No typed forms. The owner link is cleared
-- by the deletion contribution (FR-022), so product_user_id is nullable.
CREATE TABLE learning.learning_audit_records (
    audit_id uuid NOT NULL,
    occurred_at timestamptz NOT NULL,
    kind text NOT NULL,
    product_user_id uuid NULL,
    operation_id uuid NULL,
    unit_id uuid NULL,
    CONSTRAINT learning_audit_records_pkey PRIMARY KEY (audit_id),
    CONSTRAINT learning_audit_records_kind_chk CHECK (kind IN ('save', 'confirm', 'delete'))
);

CREATE INDEX learning_audit_records_product_user_idx
    ON learning.learning_audit_records (product_user_id);

CREATE INDEX learning_audit_records_occurred_at_idx
    ON learning.learning_audit_records (occurred_at);

-- Outbox for knowledge reference counts (research R8). Payload is {unit_id, sense_ids},
-- for a confirmed sense {unit_id, sense_id} (032 FR-001), and carries no user id;
-- deleted-unit events outlive the owner's account deletion.
CREATE TABLE learning.learning_outbox (
    event_id uuid NOT NULL,
    event_type text NOT NULL,
    event_version integer NOT NULL,
    unit_id uuid NOT NULL,
    occurred_at timestamptz NOT NULL,
    payload jsonb NOT NULL,
    available_at timestamptz NOT NULL,
    attempt_count integer NOT NULL,
    processed_at timestamptz NULL,
    last_error_code text NULL,
    CONSTRAINT learning_outbox_pkey PRIMARY KEY (event_id),
    CONSTRAINT learning_outbox_event_type_chk CHECK (
        event_type IN (
            'LearningUnitCreatedV1', 'LearningUnitSenseConfirmedV1', 'LearningUnitDeletedV1'
        )
    ),
    CONSTRAINT learning_outbox_event_version_chk CHECK (event_version > 0),
    CONSTRAINT learning_outbox_attempt_count_chk CHECK (attempt_count >= 0),
    CONSTRAINT learning_outbox_payload_bound_chk CHECK (pg_column_size(payload) <= 8192),
    CONSTRAINT learning_outbox_last_error_code_len_chk CHECK (
        last_error_code IS NULL OR char_length(last_error_code) BETWEEN 1 AND 64
    ),
    CONSTRAINT learning_outbox_processed_ordering_chk CHECK (
        processed_at IS NULL OR processed_at >= available_at
    )
);

CREATE INDEX learning_outbox_worker_poll_idx
    ON learning.learning_outbox (available_at, processed_at)
    WHERE processed_at IS NULL;

-- learning capability role and per-table grants, after every learning table exists.
-- lewo_learning is a cluster-wide NOLOGIN capability; LOGIN membership and credentials
-- stay outside reviewed SQL. The migration owner keeps table ownership (data-model.md:
-- CRUD on its own tables, with deletion and retention privileges as in the other modules).
--
-- Every grant is explicit, per table and per verb. There is no schema-wide grant and no
-- default privilege, so a new learning table needs its own grants.
-- lewo_learning holds nothing in schema knowledge: learning reaches knowledge only
-- through the Rust port and the outbox (ADR 0002, research R8).

DO $$
BEGIN
    IF NOT EXISTS (
        SELECT 1
          FROM pg_catalog.pg_roles
         WHERE rolname = 'lewo_learning'
    ) THEN
        CREATE ROLE lewo_learning NOLOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE
            NOREPLICATION NOBYPASSRLS;
    END IF;

    IF EXISTS (
        SELECT 1
          FROM pg_catalog.pg_roles
         WHERE rolname = 'lewo_learning'
           AND (rolcanlogin OR rolsuper OR rolcreatedb OR rolcreaterole
                OR rolreplication OR rolbypassrls)
    ) THEN
        RAISE EXCEPTION 'lewo_learning has unsafe role attributes';
    END IF;
END
$$;

REVOKE ALL ON SCHEMA learning FROM PUBLIC;
REVOKE ALL ON ALL TABLES IN SCHEMA learning FROM PUBLIC;
GRANT USAGE ON SCHEMA learning TO lewo_learning;

-- Units are immutable; delete removes the unit and cascades to its selections.
GRANT SELECT, INSERT, DELETE ON learning.learning_units TO lewo_learning;
-- confirm adds a selection; deletion removes them with the unit.
GRANT SELECT, INSERT, DELETE ON learning.unit_selections TO lewo_learning;
-- Operations are written once with their result; expired rows and deleted accounts
-- remove them.
GRANT SELECT, INSERT, DELETE ON learning.vocabulary_operations TO lewo_learning;
-- Audit is append-only apart from unlinking the owner on deletion and time retention.
GRANT SELECT, INSERT, DELETE ON learning.learning_audit_records TO lewo_learning;
GRANT UPDATE (product_user_id) ON learning.learning_audit_records TO lewo_learning;
-- Outbox: the worker updates delivery state and compacts processed rows.
GRANT SELECT, INSERT, DELETE ON learning.learning_outbox TO lewo_learning;
GRANT UPDATE (available_at, attempt_count, processed_at, last_error_code)
    ON learning.learning_outbox TO lewo_learning;

ALTER ROLE lewo_learning SET search_path TO learning, pg_catalog;

-- Cross-schema isolation: no other capability shares learning SQL, and lewo_learning
-- holds nothing in the other schemas, knowledge included, even when the role pre-exists.
REVOKE ALL ON SCHEMA learning FROM lewo_identity_access, lewo_language_profile,
  lewo_onboarding, lewo_catalogue_publisher, lewo_account_policy_runtime,
  lewo_account_policy_admin, lewo_account_policy_migration, lewo_knowledge,
  lewo_knowledge_import;
REVOKE ALL ON ALL TABLES IN SCHEMA learning FROM lewo_identity_access,
  lewo_language_profile, lewo_onboarding, lewo_catalogue_publisher,
  lewo_account_policy_runtime, lewo_account_policy_admin, lewo_account_policy_migration,
  lewo_knowledge, lewo_knowledge_import;
REVOKE ALL ON SCHEMA identity_access, language_profile, onboarding, account_policy,
  knowledge FROM lewo_learning;
REVOKE ALL ON ALL TABLES IN SCHEMA identity_access, language_profile, onboarding,
  account_policy, knowledge FROM lewo_learning;

DO $$
BEGIN
    IF pg_catalog.to_regclass('public._sqlx_migrations') IS NOT NULL THEN
        EXECUTE 'REVOKE ALL ON TABLE public._sqlx_migrations FROM lewo_learning';
    END IF;
END
$$;
