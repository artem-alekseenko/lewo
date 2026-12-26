-- identity_access initial schema (feature 031 FR-007): owning schema and logical tables.
-- Version band: 1xxx. All objects are schema-qualified. Role grants follow in _roles.
-- Bounded limits (conservative explicit CHECKs where the model says "bounded"):
--   issuer/subject: 512 (COLLATE "C"); versions/keys: 128/64; audit enums: 64;
--   jsonb details: 8 KiB; HMAC digests: exactly 32 bytes.

CREATE SCHEMA identity_access;

COMMENT ON SCHEMA identity_access IS
  'Owns product users, policy principals, mappings, tombstones, and identity audits.';

CREATE TABLE identity_access.policy_principals (
    policy_principal_id uuid NOT NULL,
    issuer text COLLATE "C" NOT NULL,
    subject text COLLATE "C" NOT NULL,
    source_version text NOT NULL,
    created_at timestamptz NOT NULL,
    updated_at timestamptz NOT NULL,
    CONSTRAINT policy_principals_pkey PRIMARY KEY (policy_principal_id),
    CONSTRAINT policy_principals_issuer_subject_key UNIQUE (issuer, subject),
    CONSTRAINT policy_principals_issuer_len_chk CHECK (
        char_length(issuer) BETWEEN 1 AND 512
    ),
    CONSTRAINT policy_principals_subject_len_chk CHECK (
        char_length(subject) BETWEEN 1 AND 512
    ),
    CONSTRAINT policy_principals_source_version_len_chk CHECK (
        char_length(source_version) BETWEEN 1 AND 128
    ),
    CONSTRAINT policy_principals_timestamps_chk CHECK (updated_at >= created_at)
);

CREATE TABLE identity_access.account_policy_states (
    policy_principal_id uuid NOT NULL,
    lifecycle_status text NOT NULL,
    product_access text NOT NULL,
    required_consent text NOT NULL,
    adult_experiment_eligibility text NOT NULL,
    adult_evidence_kind text NULL,
    adult_evidence_version text NULL,
    policy_version text NOT NULL,
    decided_at timestamptz NOT NULL,
    valid_until timestamptz NOT NULL,
    updated_at timestamptz NOT NULL,
    CONSTRAINT account_policy_states_pkey PRIMARY KEY (policy_principal_id),
    CONSTRAINT account_policy_states_principal_fkey
        FOREIGN KEY (policy_principal_id)
        REFERENCES identity_access.policy_principals (policy_principal_id)
        ON DELETE RESTRICT,
    CONSTRAINT account_policy_states_lifecycle_chk CHECK (
        lifecycle_status IN ('active', 'disabled', 'deletion_pending', 'deleted')
    ),
    CONSTRAINT account_policy_states_product_access_chk CHECK (
        product_access IN ('allowed', 'denied', 'unknown', 'unavailable')
    ),
    CONSTRAINT account_policy_states_required_consent_chk CHECK (
        required_consent IN ('satisfied', 'unsatisfied', 'unknown', 'unavailable')
    ),
    CONSTRAINT account_policy_states_adult_eligibility_chk CHECK (
        adult_experiment_eligibility IN (
            'confirmed', 'ineligible', 'unknown', 'unavailable'
        )
    ),
    CONSTRAINT account_policy_states_adult_evidence_kind_len_chk CHECK (
        adult_evidence_kind IS NULL
        OR char_length(adult_evidence_kind) BETWEEN 1 AND 64
    ),
    CONSTRAINT account_policy_states_adult_evidence_version_len_chk CHECK (
        adult_evidence_version IS NULL
        OR char_length(adult_evidence_version) BETWEEN 1 AND 128
    ),
    CONSTRAINT account_policy_states_adult_evidence_consistency_chk CHECK (
        (
            adult_experiment_eligibility IN ('confirmed', 'ineligible')
            AND adult_evidence_kind IS NOT NULL
            AND adult_evidence_version IS NOT NULL
        )
        OR (
            adult_experiment_eligibility IN ('unknown', 'unavailable')
            AND adult_evidence_kind IS NULL
            AND adult_evidence_version IS NULL
        )
    ),
    CONSTRAINT account_policy_states_policy_version_len_chk CHECK (
        char_length(policy_version) BETWEEN 1 AND 128
    ),
    CONSTRAINT account_policy_states_validity_chk CHECK (valid_until >= decided_at),
    CONSTRAINT account_policy_states_updated_chk CHECK (updated_at >= decided_at)
);

CREATE TABLE identity_access.product_users (
    product_user_id uuid NOT NULL,
    created_at timestamptz NOT NULL,
    CONSTRAINT product_users_pkey PRIMARY KEY (product_user_id)
);

CREATE TABLE identity_access.external_identity_mappings (
    mapping_id uuid NOT NULL,
    policy_principal_id uuid NOT NULL,
    product_user_id uuid NOT NULL,
    created_at timestamptz NOT NULL,
    mapping_rule_version text NOT NULL,
    CONSTRAINT external_identity_mappings_pkey PRIMARY KEY (mapping_id),
    CONSTRAINT external_identity_mappings_principal_key UNIQUE (policy_principal_id),
    CONSTRAINT external_identity_mappings_principal_fkey
        FOREIGN KEY (policy_principal_id)
        REFERENCES identity_access.policy_principals (policy_principal_id)
        ON DELETE RESTRICT,
    CONSTRAINT external_identity_mappings_product_user_fkey
        FOREIGN KEY (product_user_id)
        REFERENCES identity_access.product_users (product_user_id)
        ON DELETE RESTRICT,
    CONSTRAINT external_identity_mappings_rule_version_len_chk CHECK (
        char_length(mapping_rule_version) BETWEEN 1 AND 128
    )
);

CREATE INDEX external_identity_mappings_product_user_idx
    ON identity_access.external_identity_mappings (product_user_id);

CREATE TABLE identity_access.deleted_identity_tombstones (
    identity_digest bytea NOT NULL,
    digest_key_id text NOT NULL,
    blocked_until timestamptz NOT NULL,
    created_at timestamptz NOT NULL,
    CONSTRAINT deleted_identity_tombstones_pkey PRIMARY KEY (identity_digest),
    CONSTRAINT deleted_identity_tombstones_digest_len_chk CHECK (
        octet_length(identity_digest) = 32
    ),
    CONSTRAINT deleted_identity_tombstones_key_id_len_chk CHECK (
        char_length(digest_key_id) BETWEEN 1 AND 64
    ),
    CONSTRAINT deleted_identity_tombstones_blocked_until_chk CHECK (
        blocked_until >= created_at
    )
);

CREATE INDEX deleted_identity_tombstones_blocked_until_idx
    ON identity_access.deleted_identity_tombstones (blocked_until);

CREATE TABLE identity_access.identity_audit_records (
    audit_id uuid NOT NULL,
    occurred_at timestamptz NOT NULL,
    category text NOT NULL,
    outcome text NOT NULL,
    reason text NOT NULL,
    product_user_id uuid NULL,
    correlation_id uuid NULL,
    actor_kind text NOT NULL,
    rule_version text NOT NULL,
    details jsonb NOT NULL,
    CONSTRAINT identity_audit_records_pkey PRIMARY KEY (audit_id),
    CONSTRAINT identity_audit_records_category_len_chk CHECK (
        char_length(category) BETWEEN 1 AND 64
    ),
    CONSTRAINT identity_audit_records_outcome_len_chk CHECK (
        char_length(outcome) BETWEEN 1 AND 64
    ),
    CONSTRAINT identity_audit_records_reason_len_chk CHECK (
        char_length(reason) BETWEEN 1 AND 64
    ),
    CONSTRAINT identity_audit_records_actor_kind_len_chk CHECK (
        char_length(actor_kind) BETWEEN 1 AND 64
    ),
    CONSTRAINT identity_audit_records_rule_version_len_chk CHECK (
        char_length(rule_version) BETWEEN 1 AND 128
    ),
    CONSTRAINT identity_audit_records_details_bound_chk CHECK (
        pg_column_size(details) <= 8192
    )
);

CREATE INDEX identity_audit_records_product_user_idx
    ON identity_access.identity_audit_records (product_user_id);

CREATE INDEX identity_audit_records_correlation_idx
    ON identity_access.identity_audit_records (correlation_id);

CREATE INDEX identity_audit_records_category_outcome_idx
    ON identity_access.identity_audit_records (category, outcome);

CREATE INDEX identity_audit_records_occurred_at_idx
    ON identity_access.identity_audit_records (occurred_at);
