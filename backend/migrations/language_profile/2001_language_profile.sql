-- language_profile initial schema (feature 031 FR-007): owning schema and logical tables.
-- Version band: 2xxx. Role grants follow in _roles.
-- Bounded limits:
--   BCP47 language/script/region: 8; tag: 35; localization keys: 128; autonym: 256;
--   rule/key versions: 128/64; jsonb payload/details: 8 KiB; digests/HMACs: 32 bytes.
-- No catalogue, feature, or experiment seed rows.
--
-- account_binding_id is the stable server-issued account binding (ADR-0007). It has no
-- DEFAULT: the application issues it at profile head initialization and never derives it
-- from product_user_id.

CREATE SCHEMA language_profile;

COMMENT ON SCHEMA language_profile IS
  'Owns catalogue revisions, language sets, profile operations, outbox, and audits.';

CREATE TABLE language_profile.language_catalogue_versions (
    catalogue_version bigint NOT NULL,
    status text NOT NULL,
    published_at timestamptz NULL,
    content_digest bytea NOT NULL,
    CONSTRAINT language_catalogue_versions_pkey PRIMARY KEY (catalogue_version),
    CONSTRAINT language_catalogue_versions_content_digest_key UNIQUE (content_digest),
    CONSTRAINT language_catalogue_versions_positive_chk CHECK (catalogue_version > 0),
    CONSTRAINT language_catalogue_versions_status_chk CHECK (
        status IN ('draft', 'active', 'retired')
    ),
    CONSTRAINT language_catalogue_versions_digest_len_chk CHECK (
        octet_length(content_digest) = 32
    ),
    CONSTRAINT language_catalogue_versions_published_chk CHECK (
        (status = 'draft' AND published_at IS NULL)
        OR (status IN ('active', 'retired') AND published_at IS NOT NULL)
    )
);

CREATE UNIQUE INDEX language_catalogue_versions_one_active_uidx
    ON language_profile.language_catalogue_versions (status)
    WHERE status = 'active';

CREATE TABLE language_profile.language_option_revisions (
    catalogue_version bigint NOT NULL,
    language_option_id uuid NOT NULL,
    language_subtag text NOT NULL,
    script_subtag text NULL,
    region_subtag text NULL,
    bcp47_tag text NOT NULL,
    direction text NOT NULL,
    native_supported boolean NOT NULL,
    learning_supported boolean NOT NULL,
    target_supported boolean NOT NULL,
    requires_script_selection boolean NOT NULL,
    localized_name_key text NOT NULL,
    autonym_nfc text NOT NULL,
    CONSTRAINT language_option_revisions_pkey
        PRIMARY KEY (catalogue_version, language_option_id),
    CONSTRAINT language_option_revisions_catalogue_fkey
        FOREIGN KEY (catalogue_version)
        REFERENCES language_profile.language_catalogue_versions (catalogue_version)
        ON DELETE RESTRICT,
    CONSTRAINT language_option_revisions_direction_chk CHECK (
        direction IN ('ltr', 'rtl')
    ),
    CONSTRAINT language_option_revisions_language_subtag_len_chk CHECK (
        char_length(language_subtag) BETWEEN 2 AND 8
    ),
    CONSTRAINT language_option_revisions_script_subtag_len_chk CHECK (
        script_subtag IS NULL OR char_length(script_subtag) BETWEEN 4 AND 8
    ),
    CONSTRAINT language_option_revisions_region_subtag_len_chk CHECK (
        region_subtag IS NULL OR char_length(region_subtag) BETWEEN 2 AND 8
    ),
    CONSTRAINT language_option_revisions_bcp47_tag_len_chk CHECK (
        char_length(bcp47_tag) BETWEEN 2 AND 35
    ),
    CONSTRAINT language_option_revisions_localized_name_key_len_chk CHECK (
        char_length(localized_name_key) BETWEEN 1 AND 128
    ),
    CONSTRAINT language_option_revisions_autonym_nfc_len_chk CHECK (
        char_length(autonym_nfc) BETWEEN 1 AND 256
    )
);

CREATE TABLE language_profile.language_profiles (
    product_user_id uuid NOT NULL,
    account_binding_id uuid NOT NULL,
    active_language_set_id uuid NULL,
    active_version bigint NOT NULL,
    updated_at timestamptz NOT NULL,
    CONSTRAINT language_profiles_pkey PRIMARY KEY (product_user_id),
    CONSTRAINT language_profiles_account_binding_id_key UNIQUE (account_binding_id),
    CONSTRAINT language_profiles_active_language_set_key UNIQUE (active_language_set_id),
    CONSTRAINT language_profiles_active_version_chk CHECK (active_version >= 0),
    CONSTRAINT language_profiles_active_consistency_chk CHECK (
        (active_language_set_id IS NULL AND active_version = 0)
        OR (active_language_set_id IS NOT NULL AND active_version > 0)
    )
);

CREATE TABLE language_profile.language_sets (
    language_set_id uuid NOT NULL,
    product_user_id uuid NOT NULL,
    version bigint NOT NULL,
    native_option_id uuid NOT NULL,
    learning_option_id uuid NOT NULL,
    catalogue_version bigint NOT NULL,
    normalization_rule_version text NOT NULL,
    accepted_operation_id uuid NOT NULL,
    created_at timestamptz NOT NULL,
    CONSTRAINT language_sets_pkey PRIMARY KEY (language_set_id),
    CONSTRAINT language_sets_owner_version_key UNIQUE (product_user_id, version),
    CONSTRAINT language_sets_owner_set_key UNIQUE (product_user_id, language_set_id),
    CONSTRAINT language_sets_accepted_operation_key UNIQUE (accepted_operation_id),
    CONSTRAINT language_sets_catalogue_fkey
        FOREIGN KEY (catalogue_version)
        REFERENCES language_profile.language_catalogue_versions (catalogue_version)
        ON DELETE RESTRICT,
    CONSTRAINT language_sets_native_option_fkey
        FOREIGN KEY (catalogue_version, native_option_id)
        REFERENCES language_profile.language_option_revisions (catalogue_version, language_option_id)
        ON DELETE RESTRICT,
    CONSTRAINT language_sets_learning_option_fkey
        FOREIGN KEY (catalogue_version, learning_option_id)
        REFERENCES language_profile.language_option_revisions (catalogue_version, language_option_id)
        ON DELETE RESTRICT,
    CONSTRAINT language_sets_version_positive_chk CHECK (version > 0),
    CONSTRAINT language_sets_normalization_rule_version_len_chk CHECK (
        char_length(normalization_rule_version) BETWEEN 1 AND 128
    )
);

CREATE INDEX language_sets_product_user_idx
    ON language_profile.language_sets (product_user_id);

-- Composite FK ties the active set both to its identity and to the owning
-- product_user_id, so a profile can never point at another owner's set.
ALTER TABLE language_profile.language_profiles
    ADD CONSTRAINT language_profiles_active_set_fkey
    FOREIGN KEY (product_user_id, active_language_set_id)
    REFERENCES language_profile.language_sets (product_user_id, language_set_id)
    ON DELETE RESTRICT;

CREATE TABLE language_profile.language_set_targets (
    language_set_id uuid NOT NULL,
    target_option_id uuid NOT NULL,
    CONSTRAINT language_set_targets_pkey PRIMARY KEY (language_set_id, target_option_id),
    CONSTRAINT language_set_targets_set_fkey
        FOREIGN KEY (language_set_id)
        REFERENCES language_profile.language_sets (language_set_id)
        ON DELETE CASCADE
);

-- Defense-in-depth: 1..5 targets, native exclusion, and catalogue membership
-- (without full domain validation). Deferred so that a set and its targets
-- can be inserted in either order within the same transaction, and so that a
-- cascading DELETE of language_sets (which removes language_set_targets rows
-- via ON DELETE CASCADE) does not spuriously fail once the parent is gone.
CREATE OR REPLACE FUNCTION language_profile.enforce_language_set_target_invariants()
RETURNS trigger
LANGUAGE plpgsql
AS $$
DECLARE
    v_language_set_id uuid;
    v_native_option_id uuid;
    v_catalogue_version bigint;
    v_target_count integer;
BEGIN
    v_language_set_id := COALESCE(NEW.language_set_id, OLD.language_set_id);

    SELECT native_option_id, catalogue_version
      INTO v_native_option_id, v_catalogue_version
      FROM language_profile.language_sets
     WHERE language_set_id = v_language_set_id;

    IF NOT FOUND THEN
        -- Parent language_sets row no longer exists (cascade delete already
        -- removed it in this transaction); nothing left to validate.
        RETURN NULL;
    END IF;

    SELECT COUNT(*)::integer
      INTO v_target_count
      FROM language_profile.language_set_targets
     WHERE language_set_id = v_language_set_id;

    IF v_target_count < 1 OR v_target_count > 5 THEN
        RAISE EXCEPTION
            'language_set_targets must contain between 1 and 5 rows for language_set_id %',
            v_language_set_id;
    END IF;

    IF EXISTS (
        SELECT 1
          FROM language_profile.language_set_targets t
         WHERE t.language_set_id = v_language_set_id
           AND t.target_option_id = v_native_option_id
    ) THEN
        RAISE EXCEPTION
            'native option cannot be a target for language_set_id %', v_language_set_id;
    END IF;

    IF EXISTS (
        SELECT 1
          FROM language_profile.language_set_targets t
         WHERE t.language_set_id = v_language_set_id
           AND NOT EXISTS (
               SELECT 1
                 FROM language_profile.language_option_revisions r
                WHERE r.catalogue_version = v_catalogue_version
                  AND r.language_option_id = t.target_option_id
           )
    ) THEN
        RAISE EXCEPTION
            'target_option_id not found in catalogue_version % for language_set_id %',
            v_catalogue_version, v_language_set_id;
    END IF;

    RETURN NULL;
END;
$$;

CREATE CONSTRAINT TRIGGER language_sets_target_invariants_trg
    AFTER INSERT OR UPDATE ON language_profile.language_sets
    DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW
    EXECUTE PROCEDURE language_profile.enforce_language_set_target_invariants();

CREATE CONSTRAINT TRIGGER language_set_targets_invariants_trg
    AFTER INSERT OR UPDATE OR DELETE ON language_profile.language_set_targets
    DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW
    EXECUTE PROCEDURE language_profile.enforce_language_set_target_invariants();

-- Catalogue versions must be inserted as draft with published_at NULL so the
-- publication state machine (and monotonic activation check) cannot be bypassed.
CREATE OR REPLACE FUNCTION language_profile.enforce_language_catalogue_versions_insert_draft()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    IF NEW.status IS DISTINCT FROM 'draft' OR NEW.published_at IS NOT NULL THEN
        RAISE EXCEPTION
            'language_catalogue_versions must be inserted as draft with published_at NULL (catalogue_version %)',
            NEW.catalogue_version;
    END IF;
    RETURN NEW;
END;
$$;

CREATE TRIGGER language_catalogue_versions_insert_draft_trg
    BEFORE INSERT ON language_profile.language_catalogue_versions
    FOR EACH ROW
    EXECUTE PROCEDURE language_profile.enforce_language_catalogue_versions_insert_draft();

-- Catalogue state machine: draft → draft|active; active → active|retired;
-- retired → retired. catalogue_version and content_digest are always
-- immutable on UPDATE; published_at is frozen once the row leaves draft.
CREATE OR REPLACE FUNCTION language_profile.enforce_language_catalogue_versions_immutability()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    IF NEW.catalogue_version <> OLD.catalogue_version THEN
        RAISE EXCEPTION
            'catalogue_version is immutable on UPDATE (catalogue_version %)',
            OLD.catalogue_version;
    END IF;

    IF NEW.content_digest <> OLD.content_digest THEN
        RAISE EXCEPTION
            'content_digest is immutable after insertion (catalogue_version %)',
            OLD.catalogue_version;
    END IF;

    IF OLD.status = 'active' AND NEW.status = 'draft' THEN
        RAISE EXCEPTION
            'cannot transition active catalogue_version % to draft',
            OLD.catalogue_version;
    END IF;

    IF OLD.status = 'retired' AND NEW.status = 'draft' THEN
        RAISE EXCEPTION
            'cannot transition retired catalogue_version % to draft',
            OLD.catalogue_version;
    END IF;

    IF OLD.status = 'retired' AND NEW.status = 'active' THEN
        RAISE EXCEPTION
            'cannot transition retired catalogue_version % to active',
            OLD.catalogue_version;
    END IF;

    IF OLD.status <> 'draft' THEN
        IF NEW.published_at IS DISTINCT FROM OLD.published_at THEN
            RAISE EXCEPTION
                'published_at is immutable once catalogue_version % leaves draft',
                OLD.catalogue_version;
        END IF;

        IF NEW.published_at IS NULL THEN
            RAISE EXCEPTION
                'published_at must remain non-null once catalogue_version % leaves draft',
                OLD.catalogue_version;
        END IF;
    END IF;

    IF OLD.status = 'draft' AND NEW.status = 'active' THEN
        IF EXISTS (
            SELECT 1
              FROM language_profile.language_catalogue_versions
             WHERE status IN ('active', 'retired')
               AND catalogue_version >= NEW.catalogue_version
        ) THEN
            RAISE EXCEPTION
                'catalogue_version % must be strictly greater than every already published version when activating',
                NEW.catalogue_version;
        END IF;
    END IF;

    RETURN NEW;
END;
$$;

CREATE TRIGGER language_catalogue_versions_immutability_trg
    BEFORE UPDATE ON language_profile.language_catalogue_versions
    FOR EACH ROW
    EXECUTE PROCEDURE language_profile.enforce_language_catalogue_versions_immutability();

-- Option revisions may only be inserted, updated, or deleted while their
-- catalogue is still a draft. Published (active/retired) catalogues are
-- immutable snapshots; option rows cannot move between catalogue versions.
CREATE OR REPLACE FUNCTION language_profile.enforce_language_option_revisions_immutability()
RETURNS trigger
LANGUAGE plpgsql
AS $$
DECLARE
    v_old_status text;
    v_new_status text;
BEGIN
    IF TG_OP = 'INSERT' THEN
        SELECT status
          INTO v_new_status
          FROM language_profile.language_catalogue_versions
         WHERE catalogue_version = NEW.catalogue_version;

        IF v_new_status IS DISTINCT FROM 'draft' THEN
            RAISE EXCEPTION
                'language_option_revisions may only be inserted while catalogue_version % is draft (status %)',
                NEW.catalogue_version, v_new_status;
        END IF;
        RETURN NEW;
    END IF;

    IF TG_OP = 'UPDATE' THEN
        IF NEW.catalogue_version IS DISTINCT FROM OLD.catalogue_version
            OR NEW.language_option_id IS DISTINCT FROM OLD.language_option_id
        THEN
            RAISE EXCEPTION
                'language_option_revisions catalogue_version and language_option_id are immutable';
        END IF;

        SELECT status
          INTO v_old_status
          FROM language_profile.language_catalogue_versions
         WHERE catalogue_version = OLD.catalogue_version;

        IF v_old_status IS DISTINCT FROM 'draft' THEN
            RAISE EXCEPTION
                'language_option_revisions rows are immutable once catalogue_version % is %',
                OLD.catalogue_version, v_old_status;
        END IF;
        RETURN NEW;
    END IF;

    -- DELETE
    SELECT status
      INTO v_old_status
      FROM language_profile.language_catalogue_versions
     WHERE catalogue_version = OLD.catalogue_version;

    IF v_old_status IS DISTINCT FROM 'draft' THEN
        RAISE EXCEPTION
            'language_option_revisions rows are immutable once catalogue_version % is %',
            OLD.catalogue_version, v_old_status;
    END IF;
    RETURN OLD;
END;
$$;

CREATE TRIGGER language_option_revisions_immutability_trg
    BEFORE INSERT OR UPDATE OR DELETE ON language_profile.language_option_revisions
    FOR EACH ROW
    EXECUTE PROCEDURE language_profile.enforce_language_option_revisions_immutability();

-- language_sets rows reject UPDATE; DELETE is permitted for migration owner /
-- future retention workflows.
CREATE OR REPLACE FUNCTION language_profile.forbid_language_sets_mutation()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    RAISE EXCEPTION 'language_sets rows are immutable; UPDATE is not permitted';
END;
$$;

CREATE TRIGGER language_sets_immutable_trg
    BEFORE UPDATE ON language_profile.language_sets
    FOR EACH ROW
    EXECUTE PROCEDURE language_profile.forbid_language_sets_mutation();

-- language_set_targets rows are never updated. Direct DELETE is rejected
-- while the parent language_sets row exists; cascade deletes after the
-- parent is removed are allowed.
CREATE OR REPLACE FUNCTION language_profile.forbid_language_set_targets_mutation()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    IF TG_OP = 'UPDATE' THEN
        RAISE EXCEPTION 'language_set_targets rows may not be updated';
    END IF;

    IF EXISTS (
        SELECT 1
          FROM language_profile.language_sets
         WHERE language_set_id = OLD.language_set_id
    ) THEN
        RAISE EXCEPTION
            'language_set_targets rows may not be deleted while the parent language_sets row exists';
    END IF;

    RETURN OLD;
END;
$$;

CREATE TRIGGER language_set_targets_immutable_trg
    BEFORE UPDATE OR DELETE ON language_profile.language_set_targets
    FOR EACH ROW
    EXECUTE PROCEDURE language_profile.forbid_language_set_targets_mutation();

CREATE TABLE language_profile.profile_operations (
    operation_id uuid NOT NULL,
    product_user_id uuid NOT NULL,
    account_binding_id uuid NOT NULL,
    onboarding_session_id uuid NOT NULL,
    document_id uuid NOT NULL,
    correlation_id uuid NOT NULL,
    authorized_at timestamptz NOT NULL,
    expires_at timestamptz NOT NULL,
    state text NOT NULL,
    canonical_payload_hmac bytea NULL,
    payload_hmac_key_id text NULL,
    hash_rule_version text NULL,
    observed_version bigint NULL,
    result_kind text NULL,
    error_code text NULL,
    resulting_language_set_id uuid NULL,
    resulting_version bigint NULL,
    current_version bigint NULL,
    result_details jsonb NULL,
    result_contract_major smallint NULL,
    completed_at timestamptz NULL,
    CONSTRAINT profile_operations_pkey PRIMARY KEY (operation_id),
    CONSTRAINT profile_operations_state_chk CHECK (
        state IN ('authorized', 'terminal')
    ),
    CONSTRAINT profile_operations_expiry_chk CHECK (expires_at > authorized_at),
    CONSTRAINT profile_operations_hmac_len_chk CHECK (
        canonical_payload_hmac IS NULL
        OR octet_length(canonical_payload_hmac) = 32
    ),
    CONSTRAINT profile_operations_hmac_trio_chk CHECK (
        (
            canonical_payload_hmac IS NULL
            AND payload_hmac_key_id IS NULL
            AND hash_rule_version IS NULL
        )
        OR (
            canonical_payload_hmac IS NOT NULL
            AND payload_hmac_key_id IS NOT NULL
            AND hash_rule_version IS NOT NULL
        )
    ),
    CONSTRAINT profile_operations_payload_hmac_key_id_len_chk CHECK (
        payload_hmac_key_id IS NULL
        OR char_length(payload_hmac_key_id) BETWEEN 1 AND 64
    ),
    CONSTRAINT profile_operations_hash_rule_version_len_chk CHECK (
        hash_rule_version IS NULL
        OR char_length(hash_rule_version) BETWEEN 1 AND 128
    ),
    CONSTRAINT profile_operations_result_kind_chk CHECK (
        result_kind IS NULL
        OR result_kind IN (
            'accepted',
            'unchanged',
            'conflict',
            'validation_failed'
        )
    ),
    CONSTRAINT profile_operations_error_code_len_chk CHECK (
        error_code IS NULL OR char_length(error_code) BETWEEN 1 AND 64
    ),
    CONSTRAINT profile_operations_result_details_bound_chk CHECK (
        result_details IS NULL OR pg_column_size(result_details) <= 8192
    ),
    CONSTRAINT profile_operations_terminal_consistency_chk CHECK (
        (state = 'authorized' AND completed_at IS NULL AND result_kind IS NULL)
        OR (state = 'terminal' AND completed_at IS NOT NULL AND result_kind IS NOT NULL)
    ),
    CONSTRAINT profile_operations_resulting_set_fkey
        FOREIGN KEY (resulting_language_set_id)
        REFERENCES language_profile.language_sets (language_set_id)
        ON DELETE RESTRICT
);

CREATE INDEX profile_operations_owner_operation_idx
    ON language_profile.profile_operations (product_user_id, operation_id);

CREATE INDEX profile_operations_expires_at_idx
    ON language_profile.profile_operations (expires_at);

CREATE INDEX profile_operations_owner_state_idx
    ON language_profile.profile_operations (product_user_id, state);

CREATE TABLE language_profile.operation_nonreuse_tombstones (
    operation_id uuid NOT NULL,
    product_user_id uuid NOT NULL,
    expired_at timestamptz NOT NULL,
    CONSTRAINT operation_nonreuse_tombstones_pkey PRIMARY KEY (operation_id)
);

CREATE INDEX operation_nonreuse_tombstones_product_user_idx
    ON language_profile.operation_nonreuse_tombstones (product_user_id);

CREATE TABLE language_profile.profile_outbox (
    event_id uuid NOT NULL,
    event_type text NOT NULL,
    event_version integer NOT NULL,
    aggregate_id uuid NOT NULL,
    product_user_id uuid NOT NULL,
    occurred_at timestamptz NOT NULL,
    payload jsonb NOT NULL,
    available_at timestamptz NOT NULL,
    attempt_count integer NOT NULL,
    processed_at timestamptz NULL,
    last_error_code text NULL,
    CONSTRAINT profile_outbox_pkey PRIMARY KEY (event_id),
    CONSTRAINT profile_outbox_event_type_chk CHECK (
        event_type IN ('FirstLanguageSetAcceptedV1')
    ),
    CONSTRAINT profile_outbox_event_version_chk CHECK (event_version > 0),
    CONSTRAINT profile_outbox_attempt_count_chk CHECK (attempt_count >= 0),
    CONSTRAINT profile_outbox_payload_bound_chk CHECK (
        pg_column_size(payload) <= 8192
    ),
    CONSTRAINT profile_outbox_last_error_code_len_chk CHECK (
        last_error_code IS NULL
        OR char_length(last_error_code) BETWEEN 1 AND 64
    ),
    CONSTRAINT profile_outbox_processed_ordering_chk CHECK (
        processed_at IS NULL OR processed_at >= available_at
    )
);

CREATE INDEX profile_outbox_worker_poll_idx
    ON language_profile.profile_outbox (available_at, processed_at)
    WHERE processed_at IS NULL;

CREATE INDEX profile_outbox_product_user_idx
    ON language_profile.profile_outbox (product_user_id);

CREATE TABLE language_profile.profile_audit_records (
    audit_id uuid NOT NULL,
    occurred_at timestamptz NOT NULL,
    category text NOT NULL,
    outcome text NOT NULL,
    reason text NOT NULL,
    product_user_id uuid NULL,
    operation_id uuid NULL,
    correlation_id uuid NULL,
    rule_version text NOT NULL,
    details jsonb NOT NULL,
    CONSTRAINT profile_audit_records_pkey PRIMARY KEY (audit_id),
    CONSTRAINT profile_audit_records_category_len_chk CHECK (
        char_length(category) BETWEEN 1 AND 64
    ),
    CONSTRAINT profile_audit_records_outcome_len_chk CHECK (
        char_length(outcome) BETWEEN 1 AND 64
    ),
    CONSTRAINT profile_audit_records_reason_len_chk CHECK (
        char_length(reason) BETWEEN 1 AND 64
    ),
    CONSTRAINT profile_audit_records_rule_version_len_chk CHECK (
        char_length(rule_version) BETWEEN 1 AND 128
    ),
    CONSTRAINT profile_audit_records_details_bound_chk CHECK (
        pg_column_size(details) <= 8192
    )
);

CREATE INDEX profile_audit_records_product_user_idx
    ON language_profile.profile_audit_records (product_user_id);

CREATE INDEX profile_audit_records_operation_idx
    ON language_profile.profile_audit_records (operation_id);

CREATE INDEX profile_audit_records_correlation_idx
    ON language_profile.profile_audit_records (correlation_id);

CREATE INDEX profile_audit_records_occurred_at_idx
    ON language_profile.profile_audit_records (occurred_at);
