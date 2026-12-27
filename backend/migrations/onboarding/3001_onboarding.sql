-- onboarding initial schema (feature 031 FR-007): owning schema, logical tables, triggers
-- and the reviewed feature and experiment rows. Version band: 3xxx. Role grants follow in
-- _roles.
-- Bounded limits:
--   keys/versions: 128; enums: 64; locale: 35; platform: 32; app version: 64;
--   jsonb: 8 KiB; digests/HMACs: 32 bytes; weights total exactly 10000 bps.
-- No catalogue or user rows. No AccountBindingId is created here (ADR-0007).

CREATE SCHEMA onboarding;

COMMENT ON SCHEMA onboarding IS
  'Owns sessions, screen resolutions, experiment/feature config, events, and analytics.';

CREATE TABLE onboarding.onboarding_feature_configurations (
    feature_key text NOT NULL,
    enabled boolean NOT NULL,
    default_behavior text NOT NULL,
    configuration_version text NOT NULL,
    updated_at timestamptz NOT NULL,
    CONSTRAINT onboarding_feature_configurations_pkey PRIMARY KEY (feature_key),
    CONSTRAINT onboarding_feature_configurations_feature_key_len_chk CHECK (
        char_length(feature_key) BETWEEN 1 AND 128
    ),
    CONSTRAINT onboarding_feature_configurations_feature_key_chk CHECK (
        feature_key = 'language-profile-onboarding-enabled'
    ),
    CONSTRAINT onboarding_feature_configurations_default_behavior_chk CHECK (
        default_behavior IN ('guided')
    ),
    CONSTRAINT onboarding_feature_configurations_configuration_version_len_chk CHECK (
        char_length(configuration_version) BETWEEN 1 AND 128
    )
);

CREATE TABLE onboarding.onboarding_sessions (
    onboarding_session_id uuid NOT NULL,
    product_user_id uuid NOT NULL,
    correlation_id uuid NOT NULL,
    status text NOT NULL,
    created_at timestamptz NOT NULL,
    expires_at timestamptz NOT NULL,
    completed_at timestamptz NULL,
    last_exit_at timestamptz NULL,
    CONSTRAINT onboarding_sessions_pkey PRIMARY KEY (onboarding_session_id),
    CONSTRAINT onboarding_sessions_identity_key
        UNIQUE (onboarding_session_id, product_user_id, correlation_id),
    CONSTRAINT onboarding_sessions_status_chk CHECK (
        status IN ('open', 'completed', 'exited', 'expired')
    ),
    CONSTRAINT onboarding_sessions_expiry_chk CHECK (expires_at > created_at),
    CONSTRAINT onboarding_sessions_completed_chk CHECK (
        completed_at IS NULL OR completed_at >= created_at
    ),
    CONSTRAINT onboarding_sessions_exit_chk CHECK (
        last_exit_at IS NULL OR last_exit_at >= created_at
    )
);

CREATE INDEX onboarding_sessions_product_user_idx
    ON onboarding.onboarding_sessions (product_user_id);

CREATE INDEX onboarding_sessions_expires_at_idx
    ON onboarding.onboarding_sessions (expires_at);

CREATE TABLE onboarding.screen_document_resolutions (
    document_id uuid NOT NULL,
    onboarding_session_id uuid NOT NULL,
    product_user_id uuid NOT NULL,
    account_binding_id uuid NULL,
    operation_id uuid NOT NULL,
    correlation_id uuid NOT NULL,
    capabilities_digest bytea NOT NULL,
    capability_rule_version text NOT NULL,
    resolution_state text NOT NULL,
    failure_reason text NULL,
    schema_version text NULL,
    document_version integer NULL,
    catalogue_version bigint NULL,
    presentation_locale text NULL,
    direction text NULL,
    required_component_manifest jsonb NULL,
    document_digest bytea NULL,
    assignment_id uuid NULL,
    experiment_version integer NULL,
    variant text NULL,
    created_at timestamptz NOT NULL,
    issued_at timestamptz NULL,
    expires_at timestamptz NULL,
    timing_anchor_id uuid NULL,
    timing_anchor_key_id text NULL,
    timing_anchor_at timestamptz NULL,
    CONSTRAINT screen_document_resolutions_pkey PRIMARY KEY (document_id),
    CONSTRAINT screen_document_resolutions_operation_key UNIQUE (operation_id),
    CONSTRAINT screen_document_resolutions_event_binding_key
        UNIQUE (document_id, onboarding_session_id, product_user_id, correlation_id),
    -- Document identity plus optional assignment binding. MATCH SIMPLE on the
    -- event FK allows unassigned events (NULL assignment columns) while still
    -- requiring assigned events to match the resolved document assignment.
    CONSTRAINT screen_document_resolutions_assignment_binding_key
        UNIQUE (
            document_id,
            onboarding_session_id,
            product_user_id,
            correlation_id,
            assignment_id,
            experiment_version
        ),
    CONSTRAINT screen_document_resolutions_session_fkey
        FOREIGN KEY (onboarding_session_id, product_user_id, correlation_id)
        REFERENCES onboarding.onboarding_sessions (
            onboarding_session_id, product_user_id, correlation_id
        )
        ON DELETE RESTRICT,
    CONSTRAINT screen_document_resolutions_capabilities_digest_len_chk CHECK (
        octet_length(capabilities_digest) = 32
    ),
    CONSTRAINT screen_document_resolutions_capability_rule_version_len_chk CHECK (
        char_length(capability_rule_version) BETWEEN 1 AND 128
    ),
    CONSTRAINT screen_document_resolutions_state_chk CHECK (
        resolution_state IN ('draft', 'issued', 'compatibility_unavailable')
    ),
    CONSTRAINT screen_document_resolutions_failure_reason_len_chk CHECK (
        failure_reason IS NULL OR char_length(failure_reason) BETWEEN 1 AND 64
    ),
    CONSTRAINT screen_document_resolutions_failure_consistency_chk CHECK (
        (
            resolution_state = 'compatibility_unavailable'
            AND failure_reason IS NOT NULL
        )
        OR (
            resolution_state <> 'compatibility_unavailable'
            AND failure_reason IS NULL
        )
    ),
    CONSTRAINT screen_document_resolutions_issued_fields_chk CHECK (
        (
            resolution_state = 'issued'
            AND schema_version IS NOT NULL
            AND document_version IS NOT NULL
            AND catalogue_version IS NOT NULL
            AND presentation_locale IS NOT NULL
            AND direction IS NOT NULL
            AND required_component_manifest IS NOT NULL
            AND document_digest IS NOT NULL
            AND issued_at IS NOT NULL
            AND expires_at IS NOT NULL
        )
        OR (
            resolution_state <> 'issued'
            AND schema_version IS NULL
            AND document_version IS NULL
            AND catalogue_version IS NULL
            AND presentation_locale IS NULL
            AND direction IS NULL
            AND required_component_manifest IS NULL
            AND document_digest IS NULL
            AND issued_at IS NULL
            AND expires_at IS NULL
        )
    ),
    CONSTRAINT screen_document_resolutions_catalogue_version_chk CHECK (
        catalogue_version IS NULL OR catalogue_version > 0
    ),
    CONSTRAINT screen_document_resolutions_schema_version_len_chk CHECK (
        schema_version IS NULL OR char_length(schema_version) BETWEEN 1 AND 32
    ),
    CONSTRAINT screen_document_resolutions_document_version_chk CHECK (
        document_version IS NULL OR document_version > 0
    ),
    CONSTRAINT screen_document_resolutions_locale_len_chk CHECK (
        presentation_locale IS NULL
        OR char_length(presentation_locale) BETWEEN 2 AND 35
    ),
    CONSTRAINT screen_document_resolutions_direction_chk CHECK (
        direction IS NULL OR direction IN ('ltr', 'rtl')
    ),
    CONSTRAINT screen_document_resolutions_manifest_bound_chk CHECK (
        required_component_manifest IS NULL
        OR pg_column_size(required_component_manifest) <= 8192
    ),
    CONSTRAINT screen_document_resolutions_document_digest_len_chk CHECK (
        document_digest IS NULL OR octet_length(document_digest) = 32
    ),
    CONSTRAINT screen_document_resolutions_variant_chk CHECK (
        variant IS NULL OR variant IN ('guided', 'compact')
    ),
    CONSTRAINT screen_document_resolutions_issued_expiry_chk CHECK (
        expires_at IS NULL
        OR (issued_at IS NOT NULL AND expires_at > issued_at)
    ),
    CONSTRAINT screen_document_resolutions_cache_window_chk CHECK (
        expires_at IS NULL
        OR issued_at IS NULL
        OR expires_at <= issued_at + INTERVAL '24 hours'
    ),
    CONSTRAINT screen_document_resolutions_assignment_bundle_chk CHECK (
        (
            assignment_id IS NULL
            AND experiment_version IS NULL
            AND variant IS NULL
            AND timing_anchor_id IS NULL
            AND timing_anchor_key_id IS NULL
            AND timing_anchor_at IS NULL
        )
        OR (
            resolution_state = 'issued'
            AND assignment_id IS NOT NULL
            AND experiment_version IS NOT NULL
            AND variant IS NOT NULL
            AND timing_anchor_id IS NOT NULL
            AND timing_anchor_key_id IS NOT NULL
            AND timing_anchor_at IS NOT NULL
        )
    ),
    CONSTRAINT screen_document_resolutions_timing_key_id_len_chk CHECK (
        timing_anchor_key_id IS NULL
        OR char_length(timing_anchor_key_id) BETWEEN 1 AND 64
    ),
    -- Copied AccountBindingId (ADR-0007): set in the same UPDATE that moves draft to
    -- issued, never stored on compatibility failure, never generated here.
    CONSTRAINT screen_document_resolutions_account_binding_state_chk CHECK (
        (
            resolution_state IN ('draft', 'compatibility_unavailable')
            AND account_binding_id IS NULL
        )
        OR (
            resolution_state = 'issued'
            AND account_binding_id IS NOT NULL
        )
    )
);

CREATE INDEX screen_document_resolutions_session_idx
    ON onboarding.screen_document_resolutions (onboarding_session_id);

CREATE INDEX screen_document_resolutions_product_user_idx
    ON onboarding.screen_document_resolutions (product_user_id);

CREATE INDEX screen_document_resolutions_expires_at_idx
    ON onboarding.screen_document_resolutions (expires_at);

CREATE TABLE onboarding.experiment_configurations (
    experiment_id text NOT NULL,
    experiment_version integer NOT NULL,
    status text NOT NULL,
    guided_weight_bps integer NOT NULL,
    compact_weight_bps integer NOT NULL,
    assignment_rule_version text NOT NULL,
    outcome_window interval NOT NULL,
    review_window interval NOT NULL,
    started_at timestamptz NULL,
    stopped_at timestamptz NULL,
    stop_reason text NULL,
    updated_at timestamptz NOT NULL,
    CONSTRAINT experiment_configurations_pkey
        PRIMARY KEY (experiment_id, experiment_version),
    CONSTRAINT experiment_configurations_experiment_id_len_chk CHECK (
        char_length(experiment_id) BETWEEN 1 AND 128
    ),
    CONSTRAINT experiment_configurations_experiment_id_chk CHECK (
        experiment_id = 'language-profile-onboarding-layout'
    ),
    CONSTRAINT experiment_configurations_version_chk CHECK (experiment_version > 0),
    CONSTRAINT experiment_configurations_status_chk CHECK (
        status IN ('draft', 'active', 'stopped', 'ended')
    ),
    CONSTRAINT experiment_configurations_weights_chk CHECK (
        guided_weight_bps >= 0
        AND compact_weight_bps >= 0
        AND guided_weight_bps + compact_weight_bps = 10000
    ),
    CONSTRAINT experiment_configurations_assignment_rule_version_len_chk CHECK (
        char_length(assignment_rule_version) BETWEEN 1 AND 128
    ),
    CONSTRAINT experiment_configurations_stop_reason_len_chk CHECK (
        stop_reason IS NULL OR char_length(stop_reason) BETWEEN 1 AND 64
    ),
    CONSTRAINT experiment_configurations_outcome_window_chk CHECK (
        outcome_window > INTERVAL '0'
    ),
    CONSTRAINT experiment_configurations_review_window_chk CHECK (
        review_window > INTERVAL '0'
    ),
    CONSTRAINT experiment_configurations_review_ge_outcome_chk CHECK (
        review_window >= outcome_window
    ),
    CONSTRAINT experiment_configurations_time_coherence_chk CHECK (
        stopped_at IS NULL
        OR (started_at IS NOT NULL AND stopped_at >= started_at)
    ),
    CONSTRAINT experiment_configurations_state_chk CHECK (
        (
            status = 'draft'
            AND started_at IS NULL
            AND stopped_at IS NULL
            AND stop_reason IS NULL
        )
        OR (
            status = 'active'
            AND started_at IS NOT NULL
            AND stopped_at IS NULL
            AND stop_reason IS NULL
        )
        OR (
            status = 'stopped'
            AND started_at IS NOT NULL
            AND stopped_at IS NOT NULL
            AND stop_reason IS NOT NULL
        )
        OR (
            status = 'ended'
            AND started_at IS NOT NULL
            AND stopped_at IS NOT NULL
            AND stop_reason IS NULL
        )
    )
);

CREATE UNIQUE INDEX experiment_configurations_one_active_uidx
    ON onboarding.experiment_configurations (status)
    WHERE status = 'active';

CREATE TABLE onboarding.experiment_assignments (
    assignment_id uuid NOT NULL,
    product_user_id uuid NOT NULL,
    experiment_id text NOT NULL,
    experiment_version integer NOT NULL,
    variant text NOT NULL,
    bucket integer NOT NULL,
    assignment_rule_version text NOT NULL,
    eligibility_policy_version text NOT NULL,
    assigned_at timestamptz NOT NULL,
    CONSTRAINT experiment_assignments_pkey PRIMARY KEY (assignment_id),
    CONSTRAINT experiment_assignments_sticky_key
        UNIQUE (product_user_id, experiment_id, experiment_version),
    CONSTRAINT experiment_assignments_bundle_key
        UNIQUE (assignment_id, product_user_id, experiment_id, experiment_version, variant),
    CONSTRAINT experiment_assignments_resolution_binding_key
        UNIQUE (assignment_id, product_user_id, experiment_version, variant),
    CONSTRAINT experiment_assignments_event_binding_key
        UNIQUE (assignment_id, product_user_id, experiment_id, experiment_version),
    CONSTRAINT experiment_assignments_experiment_fkey
        FOREIGN KEY (experiment_id, experiment_version)
        REFERENCES onboarding.experiment_configurations (experiment_id, experiment_version)
        ON DELETE RESTRICT,
    CONSTRAINT experiment_assignments_variant_chk CHECK (
        variant IN ('guided', 'compact')
    ),
    CONSTRAINT experiment_assignments_bucket_chk CHECK (
        bucket >= 0 AND bucket <= 9999
    ),
    CONSTRAINT experiment_assignments_assignment_rule_version_len_chk CHECK (
        char_length(assignment_rule_version) BETWEEN 1 AND 128
    ),
    CONSTRAINT experiment_assignments_eligibility_policy_version_len_chk CHECK (
        char_length(eligibility_policy_version) BETWEEN 1 AND 128
    )
);

CREATE INDEX experiment_assignments_product_user_idx
    ON onboarding.experiment_assignments (product_user_id);

ALTER TABLE onboarding.screen_document_resolutions
    ADD CONSTRAINT screen_document_resolutions_assignment_fkey
    FOREIGN KEY (assignment_id, product_user_id, experiment_version, variant)
    REFERENCES onboarding.experiment_assignments (
        assignment_id, product_user_id, experiment_version, variant
    )
    ON DELETE RESTRICT;

CREATE TABLE onboarding.onboarding_event_ingestions (
    event_id uuid NOT NULL,
    product_user_id uuid NOT NULL,
    onboarding_session_id uuid NOT NULL,
    document_id uuid NOT NULL,
    event_type text NOT NULL,
    schema_version integer NOT NULL,
    correlation_id uuid NOT NULL,
    platform text NOT NULL,
    application_version text NOT NULL,
    canonical_payload_hmac bytea NOT NULL,
    payload_hmac_key_id text NOT NULL,
    hash_rule_version text NOT NULL,
    occurred_at timestamptz NOT NULL,
    received_at timestamptz NOT NULL,
    operation_id uuid NULL,
    assignment_id uuid NULL,
    experiment_id text NULL,
    experiment_version integer NULL,
    payload_projection jsonb NULL,
    timing_evidence_digest bytea NULL,
    elapsed_milliseconds bigint NULL,
    ingestion_result text NOT NULL,
    diagnostic_reason text NULL,
    canonical_exposure_at timestamptz NULL,
    created_at timestamptz NOT NULL,
    CONSTRAINT onboarding_event_ingestions_pkey PRIMARY KEY (event_id),
    CONSTRAINT onboarding_event_ingestions_counted_exposure_binding_key
        UNIQUE (
            event_id, product_user_id, onboarding_session_id, document_id,
            assignment_id, experiment_id, experiment_version, canonical_exposure_at
        ),
    CONSTRAINT onboarding_event_ingestions_document_fkey
        FOREIGN KEY (document_id, onboarding_session_id, product_user_id, correlation_id)
        REFERENCES onboarding.screen_document_resolutions (
            document_id, onboarding_session_id, product_user_id, correlation_id
        )
        ON DELETE RESTRICT,
    CONSTRAINT onboarding_event_ingestions_assignment_bundle_chk CHECK (
        (
            assignment_id IS NULL
            AND experiment_id IS NULL
            AND experiment_version IS NULL
        )
        OR (
            assignment_id IS NOT NULL
            AND experiment_id IS NOT NULL
            AND experiment_version IS NOT NULL
        )
    ),
    CONSTRAINT onboarding_event_ingestions_event_type_chk CHECK (
        event_type IN (
            'onboarding_started',
            'experiment_variant_rendered',
            'validation_error',
            'onboarding_completed',
            'onboarding_exited',
            'safe_fallback_rendered',
            'synchronization_failed'
        )
    ),
    CONSTRAINT onboarding_event_ingestions_schema_version_chk CHECK (
        schema_version > 0
    ),
    CONSTRAINT onboarding_event_ingestions_platform_len_chk CHECK (
        char_length(platform) BETWEEN 1 AND 32
    ),
    CONSTRAINT onboarding_event_ingestions_application_version_len_chk CHECK (
        char_length(application_version) BETWEEN 1 AND 64
    ),
    CONSTRAINT onboarding_event_ingestions_hmac_len_chk CHECK (
        octet_length(canonical_payload_hmac) = 32
    ),
    CONSTRAINT onboarding_event_ingestions_payload_hmac_key_id_len_chk CHECK (
        char_length(payload_hmac_key_id) BETWEEN 1 AND 64
    ),
    CONSTRAINT onboarding_event_ingestions_hash_rule_version_len_chk CHECK (
        char_length(hash_rule_version) BETWEEN 1 AND 128
    ),
    CONSTRAINT onboarding_event_ingestions_payload_projection_bound_chk CHECK (
        payload_projection IS NULL OR pg_column_size(payload_projection) <= 8192
    ),
    CONSTRAINT onboarding_event_ingestions_timing_digest_len_chk CHECK (
        timing_evidence_digest IS NULL
        OR octet_length(timing_evidence_digest) = 32
    ),
    CONSTRAINT onboarding_event_ingestions_elapsed_chk CHECK (
        elapsed_milliseconds IS NULL OR elapsed_milliseconds >= 0
    ),
    CONSTRAINT onboarding_event_ingestions_result_chk CHECK (
        ingestion_result IN ('recorded', 'counted', 'diagnostic_only')
    ),
    CONSTRAINT onboarding_event_ingestions_diagnostic_consistency_chk CHECK (
        (
            ingestion_result = 'diagnostic_only'
            AND diagnostic_reason IS NOT NULL
        )
        OR (
            ingestion_result <> 'diagnostic_only'
            AND diagnostic_reason IS NULL
        )
    ),
    CONSTRAINT onboarding_event_ingestions_diagnostic_reason_len_chk CHECK (
        diagnostic_reason IS NULL
        OR char_length(diagnostic_reason) BETWEEN 1 AND 64
    ),
    CONSTRAINT onboarding_event_ingestions_counted_exposure_chk CHECK (
        (
            ingestion_result = 'counted'
            AND canonical_exposure_at IS NOT NULL
            AND assignment_id IS NOT NULL
            AND experiment_id IS NOT NULL
            AND experiment_version IS NOT NULL
        )
        OR (
            ingestion_result <> 'counted'
            AND canonical_exposure_at IS NULL
        )
    )
);

CREATE INDEX onboarding_event_ingestions_product_user_idx
    ON onboarding.onboarding_event_ingestions (product_user_id);

CREATE INDEX onboarding_event_ingestions_session_idx
    ON onboarding.onboarding_event_ingestions (onboarding_session_id);

CREATE INDEX onboarding_event_ingestions_event_type_idx
    ON onboarding.onboarding_event_ingestions (event_type);

CREATE INDEX onboarding_event_ingestions_received_at_idx
    ON onboarding.onboarding_event_ingestions (received_at);

CREATE INDEX onboarding_event_ingestions_created_at_idx
    ON onboarding.onboarding_event_ingestions (created_at);

ALTER TABLE onboarding.onboarding_event_ingestions
    ADD CONSTRAINT onboarding_event_ingestions_assignment_fkey
    FOREIGN KEY (assignment_id, product_user_id, experiment_id, experiment_version)
    REFERENCES onboarding.experiment_assignments (
        assignment_id, product_user_id, experiment_id, experiment_version
    )
    ON DELETE RESTRICT;

-- Assigned events must reference the same assignment the resolved document
-- carries. Unassigned events (NULL assignment columns) skip this FK via
-- MATCH SIMPLE while remaining bound through document_fkey.
ALTER TABLE onboarding.onboarding_event_ingestions
    ADD CONSTRAINT onboarding_event_ingestions_document_assignment_fkey
    FOREIGN KEY (
        document_id,
        onboarding_session_id,
        product_user_id,
        correlation_id,
        assignment_id,
        experiment_version
    )
    REFERENCES onboarding.screen_document_resolutions (
        document_id,
        onboarding_session_id,
        product_user_id,
        correlation_id,
        assignment_id,
        experiment_version
    )
    ON DELETE RESTRICT;

CREATE TABLE onboarding.onboarding_product_facts (
    fact_id uuid NOT NULL,
    fact_type text NOT NULL,
    natural_key_digest bytea NOT NULL,
    product_user_id uuid NOT NULL,
    event_id uuid NOT NULL,
    onboarding_session_id uuid NULL,
    document_id uuid NULL,
    operation_id uuid NULL,
    occurred_at timestamptz NOT NULL,
    received_at timestamptz NOT NULL,
    bounded_reason text NULL,
    CONSTRAINT onboarding_product_facts_pkey PRIMARY KEY (fact_id),
    CONSTRAINT onboarding_product_facts_natural_key UNIQUE (fact_type, natural_key_digest),
    CONSTRAINT onboarding_product_facts_start_exit_session_chk CHECK (
        fact_type NOT IN ('start', 'exit') OR onboarding_session_id IS NOT NULL
    ),
    CONSTRAINT onboarding_product_facts_event_fkey
        FOREIGN KEY (event_id)
        REFERENCES onboarding.onboarding_event_ingestions (event_id)
        ON DELETE RESTRICT,
    CONSTRAINT onboarding_product_facts_session_fkey
        FOREIGN KEY (onboarding_session_id)
        REFERENCES onboarding.onboarding_sessions (onboarding_session_id)
        ON DELETE RESTRICT,
    CONSTRAINT onboarding_product_facts_fact_type_chk CHECK (
        fact_type IN (
            'start',
            'exit',
            'validation',
            'fallback',
            'sync_failure'
        )
    ),
    CONSTRAINT onboarding_product_facts_digest_len_chk CHECK (
        octet_length(natural_key_digest) = 32
    ),
    CONSTRAINT onboarding_product_facts_bounded_reason_len_chk CHECK (
        bounded_reason IS NULL OR char_length(bounded_reason) BETWEEN 1 AND 64
    )
);

CREATE INDEX onboarding_product_facts_product_user_idx
    ON onboarding.onboarding_product_facts (product_user_id);

CREATE INDEX onboarding_product_facts_event_idx
    ON onboarding.onboarding_product_facts (event_id);

CREATE INDEX onboarding_product_facts_received_at_idx
    ON onboarding.onboarding_product_facts (received_at);

CREATE UNIQUE INDEX onboarding_product_facts_session_start_uidx
    ON onboarding.onboarding_product_facts (onboarding_session_id)
    WHERE fact_type = 'start' AND onboarding_session_id IS NOT NULL;

CREATE UNIQUE INDEX onboarding_product_facts_session_exit_uidx
    ON onboarding.onboarding_product_facts (onboarding_session_id)
    WHERE fact_type = 'exit' AND onboarding_session_id IS NOT NULL;

CREATE TABLE onboarding.counted_exposures (
    counted_exposure_id uuid NOT NULL,
    product_user_id uuid NOT NULL,
    experiment_id text NOT NULL,
    experiment_version integer NOT NULL,
    assignment_id uuid NOT NULL,
    event_id uuid NOT NULL,
    onboarding_session_id uuid NOT NULL,
    document_id uuid NOT NULL,
    variant text NOT NULL,
    canonical_exposure_at timestamptz NOT NULL,
    received_at timestamptz NOT NULL,
    timing_mode text NOT NULL,
    timing_rule_version text NOT NULL,
    CONSTRAINT counted_exposures_pkey PRIMARY KEY (counted_exposure_id),
    CONSTRAINT counted_exposures_sticky_key
        UNIQUE (product_user_id, experiment_id, experiment_version),
    CONSTRAINT counted_exposures_assignment_key UNIQUE (assignment_id),
    CONSTRAINT counted_exposures_session_document_key
        UNIQUE (onboarding_session_id, document_id),
    CONSTRAINT counted_exposures_assignment_bundle_fkey
        FOREIGN KEY (assignment_id, product_user_id, experiment_id, experiment_version, variant)
        REFERENCES onboarding.experiment_assignments (
            assignment_id, product_user_id, experiment_id, experiment_version, variant
        )
        ON DELETE RESTRICT,
    CONSTRAINT counted_exposures_event_fkey
        FOREIGN KEY (
            event_id, product_user_id, onboarding_session_id, document_id,
            assignment_id, experiment_id, experiment_version, canonical_exposure_at
        )
        REFERENCES onboarding.onboarding_event_ingestions (
            event_id, product_user_id, onboarding_session_id, document_id,
            assignment_id, experiment_id, experiment_version, canonical_exposure_at
        )
        ON DELETE RESTRICT
        DEFERRABLE INITIALLY DEFERRED,
    CONSTRAINT counted_exposures_session_fkey
        FOREIGN KEY (onboarding_session_id)
        REFERENCES onboarding.onboarding_sessions (onboarding_session_id)
        ON DELETE RESTRICT,
    CONSTRAINT counted_exposures_variant_chk CHECK (
        variant IN ('guided', 'compact')
    ),
    CONSTRAINT counted_exposures_timing_mode_chk CHECK (
        timing_mode IN ('online_received', 'offline_anchored')
    ),
    CONSTRAINT counted_exposures_timing_rule_version_len_chk CHECK (
        char_length(timing_rule_version) BETWEEN 1 AND 128
    )
);

CREATE INDEX counted_exposures_canonical_exposure_at_idx
    ON onboarding.counted_exposures (canonical_exposure_at);

CREATE INDEX counted_exposures_product_user_idx
    ON onboarding.counted_exposures (product_user_id);

CREATE TABLE onboarding.profile_completion_projections (
    language_set_id uuid NOT NULL,
    source_event_id uuid NOT NULL,
    product_user_id uuid NOT NULL,
    operation_id uuid NOT NULL,
    onboarding_session_id uuid NOT NULL,
    document_id uuid NOT NULL,
    accepted_at timestamptz NOT NULL,
    consumed_at timestamptz NOT NULL,
    CONSTRAINT profile_completion_projections_pkey PRIMARY KEY (language_set_id),
    CONSTRAINT profile_completion_projections_source_event_key UNIQUE (source_event_id),
    CONSTRAINT profile_completion_projections_consumed_chk CHECK (
        consumed_at >= accepted_at
    )
);

CREATE INDEX profile_completion_projections_product_user_idx
    ON onboarding.profile_completion_projections (product_user_id);

CREATE INDEX profile_completion_projections_accepted_at_idx
    ON onboarding.profile_completion_projections (accepted_at);

CREATE TABLE onboarding.onboarding_audit_records (
    audit_id uuid NOT NULL,
    occurred_at timestamptz NOT NULL,
    category text NOT NULL,
    outcome text NOT NULL,
    reason text NOT NULL,
    product_user_id uuid NULL,
    document_id uuid NULL,
    assignment_id uuid NULL,
    correlation_id uuid NULL,
    rule_version text NOT NULL,
    details jsonb NOT NULL,
    CONSTRAINT onboarding_audit_records_pkey PRIMARY KEY (audit_id),
    CONSTRAINT onboarding_audit_records_category_len_chk CHECK (
        char_length(category) BETWEEN 1 AND 64
    ),
    CONSTRAINT onboarding_audit_records_outcome_len_chk CHECK (
        char_length(outcome) BETWEEN 1 AND 64
    ),
    CONSTRAINT onboarding_audit_records_reason_len_chk CHECK (
        char_length(reason) BETWEEN 1 AND 64
    ),
    CONSTRAINT onboarding_audit_records_rule_version_len_chk CHECK (
        char_length(rule_version) BETWEEN 1 AND 128
    ),
    CONSTRAINT onboarding_audit_records_details_bound_chk CHECK (
        pg_column_size(details) <= 8192
    )
);

CREATE INDEX onboarding_audit_records_product_user_idx
    ON onboarding.onboarding_audit_records (product_user_id);

CREATE INDEX onboarding_audit_records_document_idx
    ON onboarding.onboarding_audit_records (document_id);

CREATE INDEX onboarding_audit_records_correlation_idx
    ON onboarding.onboarding_audit_records (correlation_id);

CREATE INDEX onboarding_audit_records_occurred_at_idx
    ON onboarding.onboarding_audit_records (occurred_at);

CREATE TABLE onboarding.experiment_analysis_snapshots (
    analysis_snapshot_id uuid NOT NULL,
    experiment_id text NOT NULL,
    experiment_version integer NOT NULL,
    analysis_cutoff timestamptz NOT NULL,
    configuration_digest bytea NOT NULL,
    input_watermark jsonb NOT NULL,
    outcome_rule_version text NOT NULL,
    interval_algorithm_version text NOT NULL,
    guided_exposures bigint NOT NULL,
    guided_completions bigint NOT NULL,
    compact_exposures bigint NOT NULL,
    compact_completions bigint NOT NULL,
    guardrail_counts jsonb NOT NULL,
    effect_point numeric(12, 8) NOT NULL,
    effect_lower numeric(12, 8) NOT NULL,
    effect_upper numeric(12, 8) NOT NULL,
    decision text NOT NULL,
    decision_reason text NOT NULL,
    created_at timestamptz NOT NULL,
    expires_at timestamptz NOT NULL,
    CONSTRAINT experiment_analysis_snapshots_pkey PRIMARY KEY (analysis_snapshot_id),
    CONSTRAINT experiment_analysis_snapshots_cutoff_key
        UNIQUE (experiment_id, experiment_version, analysis_cutoff),
    CONSTRAINT experiment_analysis_snapshots_experiment_fkey
        FOREIGN KEY (experiment_id, experiment_version)
        REFERENCES onboarding.experiment_configurations (experiment_id, experiment_version)
        ON DELETE RESTRICT,
    CONSTRAINT experiment_analysis_snapshots_configuration_digest_len_chk CHECK (
        octet_length(configuration_digest) = 32
    ),
    CONSTRAINT experiment_analysis_snapshots_input_watermark_bound_chk CHECK (
        pg_column_size(input_watermark) <= 8192
    ),
    CONSTRAINT experiment_analysis_snapshots_outcome_rule_version_len_chk CHECK (
        char_length(outcome_rule_version) BETWEEN 1 AND 128
    ),
    CONSTRAINT experiment_analysis_snapshots_interval_algorithm_version_len_chk CHECK (
        char_length(interval_algorithm_version) BETWEEN 1 AND 128
    ),
    CONSTRAINT experiment_analysis_snapshots_counts_chk CHECK (
        guided_exposures >= 0
        AND guided_completions >= 0
        AND compact_exposures >= 0
        AND compact_completions >= 0
        AND guided_completions <= guided_exposures
        AND compact_completions <= compact_exposures
    ),
    CONSTRAINT experiment_analysis_snapshots_guardrail_counts_bound_chk CHECK (
        pg_column_size(guardrail_counts) <= 8192
    ),
    CONSTRAINT experiment_analysis_snapshots_decision_chk CHECK (
        decision IN ('compact_winner', 'inconclusive', 'safety_stopped')
    ),
    CONSTRAINT experiment_analysis_snapshots_decision_reason_len_chk CHECK (
        char_length(decision_reason) BETWEEN 1 AND 64
    ),
    CONSTRAINT experiment_analysis_snapshots_retention_chk CHECK (
        expires_at > created_at
    )
);

CREATE INDEX experiment_analysis_snapshots_expires_at_idx
    ON onboarding.experiment_analysis_snapshots (expires_at);

-- Append-only immutability: these tables record facts/events/history and are
-- never corrected in place via UPDATE. DELETE is not blocked here; runtime
-- roles lack DELETE grants and retention jobs use the migration owner.
-- onboarding_sessions and screen_document_resolutions are intentionally
-- excluded (their state machines require in-place UPDATE);
-- experiment_assignments allows the same exception below but restricted to
-- forbidding UPDATE only.
CREATE OR REPLACE FUNCTION onboarding.forbid_append_only_mutation()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    RAISE EXCEPTION '% rows are append-only; UPDATE is not permitted', TG_TABLE_NAME;
END;
$$;

CREATE TRIGGER onboarding_event_ingestions_append_only_trg
    BEFORE UPDATE ON onboarding.onboarding_event_ingestions
    FOR EACH ROW
    EXECUTE PROCEDURE onboarding.forbid_append_only_mutation();

CREATE TRIGGER onboarding_product_facts_append_only_trg
    BEFORE UPDATE ON onboarding.onboarding_product_facts
    FOR EACH ROW
    EXECUTE PROCEDURE onboarding.forbid_append_only_mutation();

CREATE TRIGGER counted_exposures_append_only_trg
    BEFORE UPDATE ON onboarding.counted_exposures
    FOR EACH ROW
    EXECUTE PROCEDURE onboarding.forbid_append_only_mutation();

CREATE TRIGGER experiment_analysis_snapshots_append_only_trg
    BEFORE UPDATE ON onboarding.experiment_analysis_snapshots
    FOR EACH ROW
    EXECUTE PROCEDURE onboarding.forbid_append_only_mutation();

CREATE TRIGGER profile_completion_projections_append_only_trg
    BEFORE UPDATE ON onboarding.profile_completion_projections
    FOR EACH ROW
    EXECUTE PROCEDURE onboarding.forbid_append_only_mutation();

-- onboarding_audit_records remain append-only security facts with one account-deletion
-- exception (CL-001/FR-SEC-007): only `product_user_id: <uuid> → NULL` when every other
-- column is unchanged. Relink, owner reassignment, and edits of bounded facts fail closed.
CREATE OR REPLACE FUNCTION onboarding.enforce_onboarding_audit_append_only_except_owner_unlink()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    IF OLD.product_user_id IS NOT NULL
        AND NEW.product_user_id IS NULL
        AND NEW.audit_id IS NOT DISTINCT FROM OLD.audit_id
        AND NEW.occurred_at IS NOT DISTINCT FROM OLD.occurred_at
        AND NEW.category IS NOT DISTINCT FROM OLD.category
        AND NEW.outcome IS NOT DISTINCT FROM OLD.outcome
        AND NEW.reason IS NOT DISTINCT FROM OLD.reason
        AND NEW.document_id IS NOT DISTINCT FROM OLD.document_id
        AND NEW.assignment_id IS NOT DISTINCT FROM OLD.assignment_id
        AND NEW.correlation_id IS NOT DISTINCT FROM OLD.correlation_id
        AND NEW.rule_version IS NOT DISTINCT FROM OLD.rule_version
        AND NEW.details IS NOT DISTINCT FROM OLD.details
    THEN
        RETURN NEW;
    END IF;

    RAISE EXCEPTION 'onboarding_audit_records rows are append-only; UPDATE is not permitted';
END;
$$;

CREATE TRIGGER onboarding_audit_records_append_only_trg
    BEFORE UPDATE ON onboarding.onboarding_audit_records
    FOR EACH ROW
    EXECUTE PROCEDURE onboarding.enforce_onboarding_audit_append_only_except_owner_unlink();

-- Assignments are sticky per (product_user_id, experiment_id, experiment_version):
-- corrections require a new row, not an in-place edit. DELETE is left to the
-- referencing FKs (e.g. counted_exposures) to restrict once an assignment is used.
CREATE TRIGGER experiment_assignments_no_update_trg
    BEFORE UPDATE ON onboarding.experiment_assignments
    FOR EACH ROW
    EXECUTE PROCEDURE onboarding.forbid_append_only_mutation();

-- Session identity is frozen after insert; status/completed_at/last_exit_at
-- remain mutable for the session state machine.
CREATE OR REPLACE FUNCTION onboarding.enforce_onboarding_session_identity_immutability()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    IF NEW.onboarding_session_id <> OLD.onboarding_session_id
        OR NEW.product_user_id <> OLD.product_user_id
        OR NEW.correlation_id <> OLD.correlation_id
        OR NEW.created_at <> OLD.created_at
        OR NEW.expires_at <> OLD.expires_at
    THEN
        RAISE EXCEPTION
            'onboarding_sessions identity fields are immutable (onboarding_session_id %)',
            OLD.onboarding_session_id;
    END IF;

    RETURN NEW;
END;
$$;

CREATE TRIGGER onboarding_sessions_identity_immutability_trg
    BEFORE UPDATE ON onboarding.onboarding_sessions
    FOR EACH ROW
    EXECUTE PROCEDURE onboarding.enforce_onboarding_session_identity_immutability();

-- Document terminal states freeze identity and forbid reopening or rewriting
-- terminal results; draft may finalize to issued or compatibility_unavailable.
-- Terminal rows also freeze the copied account binding.
CREATE OR REPLACE FUNCTION onboarding.enforce_screen_document_resolution_immutability()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    IF NEW.document_id <> OLD.document_id
        OR NEW.onboarding_session_id <> OLD.onboarding_session_id
        OR NEW.product_user_id <> OLD.product_user_id
        OR NEW.operation_id <> OLD.operation_id
        OR NEW.correlation_id <> OLD.correlation_id
        OR NEW.capabilities_digest <> OLD.capabilities_digest
        OR NEW.capability_rule_version <> OLD.capability_rule_version
        OR NEW.created_at <> OLD.created_at
    THEN
        RAISE EXCEPTION
            'screen_document_resolutions identity fields are immutable (document_id %)',
            OLD.document_id;
    END IF;

    IF OLD.resolution_state IN ('issued', 'compatibility_unavailable') THEN
        IF NEW.resolution_state <> OLD.resolution_state THEN
            RAISE EXCEPTION
                'terminal resolution_state cannot change (document_id %)',
                OLD.document_id;
        END IF;

        IF NEW.failure_reason IS DISTINCT FROM OLD.failure_reason
            OR NEW.schema_version IS DISTINCT FROM OLD.schema_version
            OR NEW.document_version IS DISTINCT FROM OLD.document_version
            OR NEW.catalogue_version IS DISTINCT FROM OLD.catalogue_version
            OR NEW.presentation_locale IS DISTINCT FROM OLD.presentation_locale
            OR NEW.direction IS DISTINCT FROM OLD.direction
            OR NEW.required_component_manifest IS DISTINCT FROM OLD.required_component_manifest
            OR NEW.document_digest IS DISTINCT FROM OLD.document_digest
            OR NEW.assignment_id IS DISTINCT FROM OLD.assignment_id
            OR NEW.experiment_version IS DISTINCT FROM OLD.experiment_version
            OR NEW.variant IS DISTINCT FROM OLD.variant
            OR NEW.issued_at IS DISTINCT FROM OLD.issued_at
            OR NEW.expires_at IS DISTINCT FROM OLD.expires_at
            OR NEW.timing_anchor_id IS DISTINCT FROM OLD.timing_anchor_id
            OR NEW.timing_anchor_key_id IS DISTINCT FROM OLD.timing_anchor_key_id
            OR NEW.timing_anchor_at IS DISTINCT FROM OLD.timing_anchor_at
            OR NEW.account_binding_id IS DISTINCT FROM OLD.account_binding_id
        THEN
            RAISE EXCEPTION
                'terminal screen_document_resolutions rows are immutable (document_id %)',
                OLD.document_id;
        END IF;
    END IF;

    RETURN NEW;
END;
$$;

CREATE TRIGGER screen_document_resolutions_immutability_trg
    BEFORE UPDATE ON onboarding.screen_document_resolutions
    FOR EACH ROW
    EXECUTE PROCEDURE onboarding.enforce_screen_document_resolution_immutability();

-- Counted exposures must reference a counted experiment_variant_rendered
-- event with matching identity and canonical_exposure_at. Deferred so either-
-- order insert within one transaction succeeds.
CREATE OR REPLACE FUNCTION onboarding.enforce_counted_exposure_event_binding()
RETURNS trigger
LANGUAGE plpgsql
AS $$
DECLARE
    v_event_type text;
    v_ingestion_result text;
    v_canonical_exposure_at timestamptz;
BEGIN
    SELECT event_type, ingestion_result, canonical_exposure_at
      INTO v_event_type, v_ingestion_result, v_canonical_exposure_at
      FROM onboarding.onboarding_event_ingestions
     WHERE event_id = NEW.event_id
       AND product_user_id = NEW.product_user_id
       AND onboarding_session_id = NEW.onboarding_session_id
       AND document_id = NEW.document_id
       AND assignment_id = NEW.assignment_id
       AND experiment_id = NEW.experiment_id
       AND experiment_version = NEW.experiment_version
       AND canonical_exposure_at = NEW.canonical_exposure_at;

    IF NOT FOUND THEN
        RAISE EXCEPTION
            'counted_exposure must reference a matching onboarding_event_ingestions row (event_id %)',
            NEW.event_id;
    END IF;

    IF v_event_type <> 'experiment_variant_rendered' THEN
        RAISE EXCEPTION
            'counted_exposure event must have event_type experiment_variant_rendered (event_id %)',
            NEW.event_id;
    END IF;

    IF v_ingestion_result <> 'counted' THEN
        RAISE EXCEPTION
            'counted_exposure event must have ingestion_result counted (event_id %)',
            NEW.event_id;
    END IF;

    IF v_canonical_exposure_at IS NULL THEN
        RAISE EXCEPTION
            'counted_exposure event must have canonical_exposure_at set (event_id %)',
            NEW.event_id;
    END IF;

    RETURN NEW;
END;
$$;

CREATE CONSTRAINT TRIGGER counted_exposures_event_binding_trg
    AFTER INSERT OR UPDATE ON onboarding.counted_exposures
    DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW
    EXECUTE PROCEDURE onboarding.enforce_counted_exposure_event_binding();

-- Counted event ingestions exist if and only if a matching counted_exposure
-- exists (complete identity bundle). Deferred so either insertion order within
-- one transaction can commit.
CREATE OR REPLACE FUNCTION onboarding.enforce_counted_event_has_exposure()
RETURNS trigger
LANGUAGE plpgsql
AS $$
DECLARE
    v_count integer;
BEGIN
    IF NEW.ingestion_result IS DISTINCT FROM 'counted' THEN
        RETURN NEW;
    END IF;

    SELECT COUNT(*)::integer
      INTO v_count
      FROM onboarding.counted_exposures
     WHERE event_id = NEW.event_id
       AND product_user_id = NEW.product_user_id
       AND onboarding_session_id = NEW.onboarding_session_id
       AND document_id = NEW.document_id
       AND assignment_id = NEW.assignment_id
       AND experiment_id = NEW.experiment_id
       AND experiment_version = NEW.experiment_version
       AND canonical_exposure_at = NEW.canonical_exposure_at;

    IF v_count <> 1 THEN
        RAISE EXCEPTION
            'counted onboarding_event_ingestions row must have exactly one matching counted_exposure (event_id %, found %)',
            NEW.event_id, v_count;
    END IF;

    RETURN NEW;
END;
$$;

CREATE CONSTRAINT TRIGGER onboarding_event_ingestions_counted_exposure_trg
    AFTER INSERT OR UPDATE ON onboarding.onboarding_event_ingestions
    DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW
    EXECUTE PROCEDURE onboarding.enforce_counted_event_has_exposure();

-- Serialize assignment insert with experiment lifecycle transitions (FR-EXP-015).
-- `lewo_onboarding` has SELECT-only on `experiment_configurations`, so it cannot take
-- `FOR SHARE` itself (PostgreSQL requires the table UPDATE privilege). A table-owner
-- SECURITY DEFINER trigger takes that share lock during INSERT. A concurrent stop
-- therefore waits until the assignment transaction commits, or the insert is cancelled
-- when the locked row is no longer Active.
CREATE OR REPLACE FUNCTION onboarding.enforce_experiment_assignment_active_lock()
RETURNS trigger
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path TO onboarding, pg_catalog
AS $$
DECLARE
    current_status text;
BEGIN
    SELECT status
      INTO current_status
      FROM onboarding.experiment_configurations
     WHERE experiment_id = NEW.experiment_id
       AND experiment_version = NEW.experiment_version
       FOR SHARE;

    IF current_status IS DISTINCT FROM 'active' THEN
        RETURN NULL;
    END IF;

    RETURN NEW;
END;
$$;

REVOKE ALL ON FUNCTION onboarding.enforce_experiment_assignment_active_lock() FROM PUBLIC;

CREATE TRIGGER experiment_assignments_require_active_trg
    BEFORE INSERT ON onboarding.experiment_assignments
    FOR EACH ROW
    EXECUTE PROCEDURE onboarding.enforce_experiment_assignment_active_lock();

-- Immediate protection-regression stop of new experimental delivery (FR-EXP-014,
-- FR-EXP-015, FM-EXP-003). `lewo_onboarding` cannot UPDATE `experiment_configurations`
-- or take `FOR UPDATE` itself. A table-owner SECURITY DEFINER function performs the
-- Active → Stopped transition with `protection_regression` and takes `FOR UPDATE`, which
-- conflicts with the assignment-insert `FOR SHARE` lock above. A concurrent assignment
-- therefore waits until this stop commits, then sees a non-Active row and refuses new
-- delivery. Runtime EXECUTE is granted in `_roles` after the capability role exists.
CREATE OR REPLACE FUNCTION onboarding.stop_language_profile_onboarding_experiment_delivery()
RETURNS text
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path TO onboarding, pg_catalog
AS $$
DECLARE
    current_status text;
BEGIN
    SELECT status
      INTO current_status
      FROM onboarding.experiment_configurations
     WHERE experiment_id = 'language-profile-onboarding-layout'
       AND experiment_version = 1
       FOR UPDATE;

    IF NOT FOUND THEN
        RETURN 'already_inactive';
    END IF;

    IF current_status IS DISTINCT FROM 'active' THEN
        RETURN 'already_inactive';
    END IF;

    UPDATE onboarding.experiment_configurations
       SET status = 'stopped',
           stopped_at = pg_catalog.clock_timestamp(),
           stop_reason = 'protection_regression',
           updated_at = pg_catalog.clock_timestamp()
     WHERE experiment_id = 'language-profile-onboarding-layout'
       AND experiment_version = 1
       AND status = 'active';

    IF NOT FOUND THEN
        RETURN 'already_inactive';
    END IF;

    RETURN 'stopped';
END;
$$;

REVOKE ALL ON FUNCTION onboarding.stop_language_profile_onboarding_experiment_delivery()
    FROM PUBLIC;

-- Reviewed feature enablement (FR-EXP-001, ADR-0005). Feature enablement is a separate
-- concept from experiment assignment.
INSERT INTO onboarding.onboarding_feature_configurations (
    feature_key,
    enabled,
    default_behavior,
    configuration_version,
    updated_at
) VALUES (
    'language-profile-onboarding-enabled',
    true,
    'guided',
    'v1',
    now()
);

-- Reviewed layout experiment (FR-EXP-002..004, ADR-0005), initially draft (not active).
INSERT INTO onboarding.experiment_configurations (
    experiment_id,
    experiment_version,
    status,
    guided_weight_bps,
    compact_weight_bps,
    assignment_rule_version,
    outcome_window,
    review_window,
    started_at,
    stopped_at,
    stop_reason,
    updated_at
) VALUES (
    'language-profile-onboarding-layout',
    1,
    'draft',
    5000,
    5000,
    'layout-v1',
    INTERVAL '24 hours',
    INTERVAL '90 days',
    NULL,
    NULL,
    NULL,
    now()
);
