-- knowledge owning schema: source declarations, L0 snapshots, L2 knowledge base, L1
-- operational tables, word frequency, capability roles, grants and L0 retention.
-- Version band: 6xxx. Initial migration of the module (031, FR-007); it creates the
-- present form that 6001 to 6014 produced before feature 031.
-- All objects are schema-qualified. No foreign keys to other schemas and no user
-- identifier columns (data-model.md, DM-006, ADR 0003 section 9). Identifiers and
-- timestamps are written by the runtime; no column DEFAULT issues them. The dictionary
-- snapshot itself is loaded by the operator import, not here (spec Migration Requirements).

CREATE SCHEMA knowledge;

COMMENT ON SCHEMA knowledge IS
  'Owns shared knowledge: source declarations, L0 snapshots, L1 lookups and L2 records.';

-- SourceDeclaration (ADR 0003 section 1). A local snapshot declares no quota, so the
-- quota columns are either all NULL or all set. The languages of a source are those of
-- the language catalogue file (030, FR-005), not a column.
CREATE TABLE knowledge.source_declarations (
    source_id text COLLATE "C" NOT NULL,
    declaration_version integer NOT NULL,
    source_name text NOT NULL,
    licence_spdx text COLLATE "C" NOT NULL,
    licence_url text NOT NULL,
    storage_permission text NOT NULL,
    source_kind text NOT NULL,
    privacy_class text NOT NULL,
    quota_unit text NULL,
    quota_limit bigint NULL,
    quota_period text NULL,
    quota_scope text NULL,
    quota_margin numeric(3, 2) NULL,
    attribution_entry_url_template text NOT NULL,
    attribution_change_notice text NOT NULL,
    declared_at timestamptz NOT NULL,
    CONSTRAINT source_declarations_pkey PRIMARY KEY (source_id, declaration_version),
    CONSTRAINT source_declarations_source_id_chk CHECK (
        source_id ~ '^[a-z0-9]+(-[a-z0-9]+)*$' AND char_length(source_id) <= 64
    ),
    CONSTRAINT source_declarations_version_chk CHECK (declaration_version > 0),
    CONSTRAINT source_declarations_source_name_len_chk CHECK (
        char_length(source_name) BETWEEN 1 AND 128
    ),
    CONSTRAINT source_declarations_licence_spdx_len_chk CHECK (
        char_length(licence_spdx) BETWEEN 1 AND 64
    ),
    CONSTRAINT source_declarations_licence_url_chk CHECK (
        licence_url ~ '^https://' AND char_length(licence_url) <= 512
    ),
    CONSTRAINT source_declarations_storage_permission_chk CHECK (
        storage_permission IN ('store', 'transient')
    ),
    CONSTRAINT source_declarations_source_kind_chk CHECK (
        source_kind IN ('dictionary', 'machine_learned')
    ),
    CONSTRAINT source_declarations_privacy_class_chk CHECK (
        privacy_class IN ('local', 'third_party')
    ),
    CONSTRAINT source_declarations_quota_all_or_none_chk CHECK (
        (quota_unit IS NULL AND quota_limit IS NULL AND quota_period IS NULL
            AND quota_scope IS NULL AND quota_margin IS NULL)
        OR (quota_unit IS NOT NULL AND quota_limit IS NOT NULL AND quota_period IS NOT NULL
            AND quota_scope IS NOT NULL AND quota_margin IS NOT NULL)
    ),
    CONSTRAINT source_declarations_quota_unit_chk CHECK (
        quota_unit IS NULL OR quota_unit IN ('requests', 'characters')
    ),
    CONSTRAINT source_declarations_quota_limit_chk CHECK (
        quota_limit IS NULL OR quota_limit > 0
    ),
    CONSTRAINT source_declarations_quota_period_len_chk CHECK (
        quota_period IS NULL OR char_length(quota_period) BETWEEN 1 AND 64
    ),
    CONSTRAINT source_declarations_quota_scope_chk CHECK (
        quota_scope IS NULL OR quota_scope IN ('per_key', 'per_outgoing_ip')
    ),
    CONSTRAINT source_declarations_quota_margin_chk CHECK (
        quota_margin IS NULL OR (quota_margin > 0 AND quota_margin <= 1)
    ),
    CONSTRAINT source_declarations_entry_url_template_chk CHECK (
        attribution_entry_url_template ~ '^https://'
        AND char_length(attribution_entry_url_template) <= 512
    ),
    CONSTRAINT source_declarations_change_notice_len_chk CHECK (
        char_length(attribution_change_notice) BETWEEN 1 AND 512
    )
);

-- ADR 0004: the first and only 018 source. Local snapshot, therefore no quota.
INSERT INTO knowledge.source_declarations (
    source_id,
    declaration_version,
    source_name,
    licence_spdx,
    licence_url,
    storage_permission,
    source_kind,
    privacy_class,
    attribution_entry_url_template,
    attribution_change_notice,
    declared_at
) VALUES (
    'wiktionary-en-wiktextract',
    1,
    'Wiktionary',
    'CC-BY-SA-4.0',
    'https://creativecommons.org/licenses/by-sa/4.0/',
    'store',
    'dictionary',
    'local',
    'https://en.wiktionary.org/wiki/{title}',
    'Extracted and normalised by LEWO.',
    now()
);

-- SourceVersion (L0). Imported versions stay invisible until activation; at most one
-- active version per source. A superseded version carries its deletion deadline.
CREATE TABLE knowledge.source_versions (
    source_version_id uuid NOT NULL,
    source_id text COLLATE "C" NOT NULL,
    declaration_version integer NOT NULL,
    version_label text COLLATE "C" NOT NULL,
    file_digest bytea NOT NULL,
    status text NOT NULL,
    imported_at timestamptz NOT NULL,
    activated_at timestamptz NULL,
    delete_after timestamptz NULL,
    CONSTRAINT source_versions_pkey PRIMARY KEY (source_version_id),
    CONSTRAINT source_versions_label_key UNIQUE (source_id, version_label),
    CONSTRAINT source_versions_declaration_fkey
        FOREIGN KEY (source_id, declaration_version)
        REFERENCES knowledge.source_declarations (source_id, declaration_version)
        ON DELETE RESTRICT,
    CONSTRAINT source_versions_label_len_chk CHECK (
        char_length(version_label) BETWEEN 1 AND 128
    ),
    CONSTRAINT source_versions_file_digest_len_chk CHECK (octet_length(file_digest) = 32),
    CONSTRAINT source_versions_status_chk CHECK (
        status IN ('imported', 'active', 'superseded', 'deleted')
    ),
    CONSTRAINT source_versions_activation_chk CHECK (
        (status = 'imported' AND activated_at IS NULL AND delete_after IS NULL)
        OR (status = 'active' AND activated_at IS NOT NULL AND delete_after IS NULL)
        OR (status = 'superseded' AND activated_at IS NOT NULL AND delete_after IS NOT NULL)
        OR status = 'deleted'
    )
);

CREATE UNIQUE INDEX source_versions_one_active_uidx
    ON knowledge.source_versions (source_id)
    WHERE status = 'active';

-- L0 filtered entry senses (research R5). Glosses are English; the concept key is the
-- wiktextract-mapping key and is absent for senses outside any translation group.
-- base_form: the word an inflected sense such as "plural of thing" inflects (018 FR-002).
-- alternative_of: the full word of a clipping or alternative spelling (025 FR-001), and
-- alternative_rule the versioned rule that produced that link, only with a link (027 FR-005).
CREATE TABLE knowledge.l0_entry_senses (
    source_version_id uuid NOT NULL,
    sense_key text COLLATE "C" NOT NULL,
    lang text COLLATE "C" NOT NULL,
    lookup_key text NOT NULL,
    display_form text NOT NULL,
    pos text NOT NULL,
    gloss text NOT NULL,
    concept_key text COLLATE "C" NULL,
    base_form text NULL,
    alternative_of text NULL,
    alternative_rule text NULL,
    CONSTRAINT l0_entry_senses_pkey PRIMARY KEY (source_version_id, sense_key),
    CONSTRAINT l0_entry_senses_version_fkey
        FOREIGN KEY (source_version_id)
        REFERENCES knowledge.source_versions (source_version_id)
        ON DELETE RESTRICT,
    CONSTRAINT l0_entry_senses_sense_key_len_chk CHECK (
        char_length(sense_key) BETWEEN 1 AND 512
    ),
    CONSTRAINT l0_entry_senses_lang_len_chk CHECK (char_length(lang) BETWEEN 2 AND 35),
    CONSTRAINT l0_entry_senses_lookup_key_len_chk CHECK (
        char_length(lookup_key) BETWEEN 1 AND 512
    ),
    CONSTRAINT l0_entry_senses_display_form_len_chk CHECK (
        char_length(display_form) BETWEEN 1 AND 512
    ),
    CONSTRAINT l0_entry_senses_pos_len_chk CHECK (char_length(pos) BETWEEN 1 AND 64),
    CONSTRAINT l0_entry_senses_gloss_len_chk CHECK (char_length(gloss) BETWEEN 1 AND 1000),
    CONSTRAINT l0_entry_senses_concept_key_len_chk CHECK (
        concept_key IS NULL OR char_length(concept_key) BETWEEN 1 AND 2048
    ),
    CONSTRAINT l0_entry_senses_base_form_len_chk CHECK (
        base_form IS NULL OR char_length(base_form) BETWEEN 1 AND 512
    ),
    CONSTRAINT l0_entry_senses_alternative_of_len_chk CHECK (
        alternative_of IS NULL OR char_length(alternative_of) BETWEEN 1 AND 512
    ),
    CONSTRAINT l0_entry_senses_alternative_rule_chk CHECK (
        alternative_rule IS NULL
        OR (char_length(alternative_rule) BETWEEN 1 AND 64 AND alternative_of IS NOT NULL)
    )
);

CREATE INDEX l0_entry_senses_lookup_idx
    ON knowledge.l0_entry_senses (source_version_id, lang, lookup_key);

CREATE INDEX l0_entry_senses_concept_idx
    ON knowledge.l0_entry_senses (source_version_id, concept_key)
    WHERE concept_key IS NOT NULL;

-- L0 translation rows for catalogue languages. The reverse (language, lookup key) ->
-- concept key index serves non-English lookup (research R2). position keeps the order of
-- the source entry, usual translation first (018 FR-004). search_key is the rule 2 key,
-- set only where it differs from lookup_key; derivation and derived_from describe a
-- derived form, both or neither (020).
CREATE TABLE knowledge.l0_translations (
    source_version_id uuid NOT NULL,
    concept_key text COLLATE "C" NOT NULL,
    lang text COLLATE "C" NOT NULL,
    lookup_key text NOT NULL,
    display_form text NOT NULL,
    variant_tags text[] NOT NULL,
    position integer NOT NULL DEFAULT 0,
    search_key text NULL,
    derivation text NULL,
    derived_from text NULL,
    CONSTRAINT l0_translations_pkey
        PRIMARY KEY (source_version_id, concept_key, lang, lookup_key),
    CONSTRAINT l0_translations_version_fkey
        FOREIGN KEY (source_version_id)
        REFERENCES knowledge.source_versions (source_version_id)
        ON DELETE RESTRICT,
    CONSTRAINT l0_translations_concept_key_len_chk CHECK (
        char_length(concept_key) BETWEEN 1 AND 2048
    ),
    CONSTRAINT l0_translations_lang_len_chk CHECK (char_length(lang) BETWEEN 2 AND 35),
    CONSTRAINT l0_translations_lookup_key_len_chk CHECK (
        char_length(lookup_key) BETWEEN 1 AND 512
    ),
    CONSTRAINT l0_translations_display_form_len_chk CHECK (
        char_length(display_form) BETWEEN 1 AND 512
    ),
    CONSTRAINT l0_translations_variant_tags_chk CHECK (
        cardinality(variant_tags) <= 16 AND array_position(variant_tags, NULL) IS NULL
    ),
    CONSTRAINT l0_translations_position_chk CHECK (position >= 0),
    CONSTRAINT l0_translations_search_key_len_chk CHECK (
        search_key IS NULL OR char_length(search_key) BETWEEN 1 AND 512
    ),
    CONSTRAINT l0_translations_derivation_chk CHECK (
        (derivation IS NULL AND derived_from IS NULL)
        OR (
            derivation IS NOT NULL AND derived_from IS NOT NULL
            AND char_length(derivation) BETWEEN 1 AND 64
            AND char_length(derived_from) BETWEEN 1 AND 512
        )
    )
);

CREATE INDEX l0_translations_reverse_idx
    ON knowledge.l0_translations (source_version_id, lang, lookup_key);

CREATE INDEX l0_translations_search_key_idx
    ON knowledge.l0_translations (source_version_id, lang, search_key)
    WHERE search_key IS NOT NULL;

-- Lexeme identity is (lang, normalized form, subject type, lexical category) under
-- lexeme-normalization (DM-005). The category is optional, and a missing category is one
-- identity value, hence NULLS NOT DISTINCT. Natural keys make upserts reuse identifiers
-- (data-model.md Determinism, DM-008). search_key is the rule 2 key; NULL means not
-- computed yet.
CREATE TABLE knowledge.lexemes (
    lexeme_id uuid NOT NULL,
    lang text COLLATE "C" NOT NULL,
    normalized_form text COLLATE "C" NOT NULL,
    subject_type text NOT NULL,
    lexical_category text NULL,
    display_form text NOT NULL,
    search_key text COLLATE "C" NULL,
    CONSTRAINT lexemes_pkey PRIMARY KEY (lexeme_id),
    CONSTRAINT lexemes_identity_key UNIQUE NULLS NOT DISTINCT
        (lang, normalized_form, subject_type, lexical_category),
    CONSTRAINT lexemes_lang_len_chk CHECK (char_length(lang) BETWEEN 2 AND 35),
    CONSTRAINT lexemes_normalized_form_len_chk CHECK (
        char_length(normalized_form) BETWEEN 1 AND 512
    ),
    CONSTRAINT lexemes_display_form_len_chk CHECK (
        char_length(display_form) BETWEEN 1 AND 512
    ),
    CONSTRAINT lexemes_subject_type_chk CHECK (
        subject_type IN ('word', 'expression', 'grammar_pattern')
    ),
    CONSTRAINT lexemes_lexical_category_chk CHECK (
        lexical_category IS NULL OR lexical_category IN (
            'noun', 'verb', 'adjective', 'adverb', 'pronoun', 'preposition',
            'conjunction', 'numeral', 'interjection', 'particle', 'other'
        )
    ),
    CONSTRAINT lexemes_search_key_len_chk CHECK (
        search_key IS NULL OR char_length(search_key) BETWEEN 1 AND 512
    )
);

CREATE INDEX lexemes_search_key_idx ON knowledge.lexemes (lang, search_key);

CREATE INDEX lexemes_search_key_missing_idx
    ON knowledge.lexemes (lang)
    WHERE search_key IS NULL;

-- Concept: keyed by the source's concept key (research R2). The support count is derived
-- from provenance and is not stored.
CREATE TABLE knowledge.concepts (
    concept_id uuid NOT NULL,
    source_id text COLLATE "C" NOT NULL,
    concept_key text COLLATE "C" NOT NULL,
    status text NOT NULL,
    CONSTRAINT concepts_pkey PRIMARY KEY (concept_id),
    CONSTRAINT concepts_source_key_key UNIQUE (source_id, concept_key),
    CONSTRAINT concepts_source_id_chk CHECK (
        source_id ~ '^[a-z0-9]+(-[a-z0-9]+)*$' AND char_length(source_id) <= 64
    ),
    CONSTRAINT concepts_concept_key_len_chk CHECK (
        char_length(concept_key) BETWEEN 1 AND 2048
    ),
    CONSTRAINT concepts_status_chk CHECK (status IN ('candidate'))
);

-- Sense: exactly one Lexeme and one Concept; at most one Sense per (Lexeme, Concept)
-- (DM-001). Glosses are English, at most 1,000 characters.
CREATE TABLE knowledge.senses (
    sense_id uuid NOT NULL,
    lexeme_id uuid NOT NULL,
    concept_id uuid NOT NULL,
    gloss text NOT NULL,
    status text NOT NULL,
    CONSTRAINT senses_pkey PRIMARY KEY (sense_id),
    CONSTRAINT senses_lexeme_concept_key UNIQUE (lexeme_id, concept_id),
    CONSTRAINT senses_lexeme_fkey
        FOREIGN KEY (lexeme_id) REFERENCES knowledge.lexemes (lexeme_id)
        ON DELETE RESTRICT,
    CONSTRAINT senses_concept_fkey
        FOREIGN KEY (concept_id) REFERENCES knowledge.concepts (concept_id)
        ON DELETE RESTRICT,
    CONSTRAINT senses_gloss_len_chk CHECK (char_length(gloss) BETWEEN 1 AND 1000),
    CONSTRAINT senses_status_chk CHECK (status IN ('candidate', 'withdrawn'))
);

CREATE INDEX senses_concept_idx ON knowledge.senses (concept_id);

-- Provenance: one entry per (record, confirming source) (FR-013, ADR 0003 section 6).
-- The record reference is polymorphic over the three L2 tables, so it has no foreign
-- key; the repository removes entries with their record. The derivation of a derived
-- sense is kept as in L0, both or neither.
CREATE TABLE knowledge.provenance_entries (
    record_kind text NOT NULL,
    record_id uuid NOT NULL,
    source_id text COLLATE "C" NOT NULL,
    declaration_version integer NOT NULL,
    source_version_id uuid NOT NULL,
    licence_spdx text COLLATE "C" NOT NULL,
    attribution_url text NOT NULL,
    retrieved_at timestamptz NOT NULL,
    normalization_rule_version text COLLATE "C" NOT NULL,
    mapping_rule_version text COLLATE "C" NOT NULL,
    combining_rule_version text COLLATE "C" NOT NULL,
    derivation text NULL,
    derived_from text NULL,
    CONSTRAINT provenance_entries_pkey PRIMARY KEY (record_kind, record_id, source_id),
    CONSTRAINT provenance_entries_declaration_fkey
        FOREIGN KEY (source_id, declaration_version)
        REFERENCES knowledge.source_declarations (source_id, declaration_version)
        ON DELETE RESTRICT,
    CONSTRAINT provenance_entries_version_fkey
        FOREIGN KEY (source_version_id)
        REFERENCES knowledge.source_versions (source_version_id)
        ON DELETE RESTRICT,
    CONSTRAINT provenance_entries_record_kind_chk CHECK (
        record_kind IN ('lexeme', 'concept', 'sense')
    ),
    CONSTRAINT provenance_entries_licence_spdx_len_chk CHECK (
        char_length(licence_spdx) BETWEEN 1 AND 64
    ),
    CONSTRAINT provenance_entries_attribution_url_chk CHECK (
        attribution_url ~ '^https://' AND char_length(attribution_url) <= 2048
    ),
    CONSTRAINT provenance_entries_rule_versions_chk CHECK (
        char_length(normalization_rule_version) BETWEEN 1 AND 64
        AND char_length(mapping_rule_version) BETWEEN 1 AND 64
        AND char_length(combining_rule_version) BETWEEN 1 AND 64
    ),
    CONSTRAINT provenance_entries_derivation_chk CHECK (
        (derivation IS NULL AND derived_from IS NULL)
        OR (
            derivation IS NOT NULL AND derived_from IS NOT NULL
            AND char_length(derivation) BETWEEN 1 AND 64
            AND char_length(derived_from) BETWEEN 1 AND 512
        )
    )
);

CREATE INDEX provenance_entries_source_version_idx
    ON knowledge.provenance_entries (source_version_id);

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

-- Word frequency (020). NULL means unknown and zero is never stored (DM-004). Source rows
-- hold the current file of each source; builds belong to a dictionary version and are
-- deleted with it.

-- Source files: one row per source, replaced by an import with a new digest.
CREATE TABLE knowledge.frequency_sources (
    source_id text COLLATE "C" NOT NULL,
    source_name text NOT NULL,
    version_label text COLLATE "C" NOT NULL,
    file_digest bytea NOT NULL,
    licence_spdx text COLLATE "C" NOT NULL,
    licence_url text NOT NULL,
    change_notice text NOT NULL,
    imported_at timestamptz NOT NULL,
    CONSTRAINT frequency_sources_pkey PRIMARY KEY (source_id),
    CONSTRAINT frequency_sources_source_id_chk CHECK (
        source_id IN ('wordfreq-en', 'wordnet-3')
    ),
    CONSTRAINT frequency_sources_name_len_chk CHECK (
        char_length(source_name) BETWEEN 1 AND 128
    ),
    CONSTRAINT frequency_sources_label_len_chk CHECK (
        char_length(version_label) BETWEEN 1 AND 128
    ),
    CONSTRAINT frequency_sources_file_digest_len_chk CHECK (octet_length(file_digest) = 32),
    CONSTRAINT frequency_sources_licence_spdx_len_chk CHECK (
        char_length(licence_spdx) BETWEEN 1 AND 64
    ),
    CONSTRAINT frequency_sources_licence_url_chk CHECK (
        licence_url ~ '^https://' AND char_length(licence_url) <= 512
    ),
    CONSTRAINT frequency_sources_change_notice_len_chk CHECK (
        char_length(change_notice) BETWEEN 1 AND 512
    )
);

-- Wordfreq: Zipf value of a search key; a key without a value has no row.
CREATE TABLE knowledge.form_frequencies (
    source_id text COLLATE "C" NOT NULL,
    lookup_key text COLLATE "C" NOT NULL,
    zipf numeric(4, 2) NOT NULL,
    CONSTRAINT form_frequencies_pkey PRIMARY KEY (source_id, lookup_key),
    CONSTRAINT form_frequencies_source_fkey
        FOREIGN KEY (source_id)
        REFERENCES knowledge.frequency_sources (source_id)
        ON DELETE CASCADE,
    CONSTRAINT form_frequencies_lookup_key_len_chk CHECK (
        char_length(lookup_key) BETWEEN 1 AND 512
    ),
    CONSTRAINT form_frequencies_zipf_chk CHECK (zipf BETWEEN 0.01 AND 9)
);

-- WordNet: senses of an English word with their tag count; NULL when not counted.
CREATE TABLE knowledge.sense_counts (
    source_id text COLLATE "C" NOT NULL,
    sense_key text COLLATE "C" NOT NULL,
    lookup_key text COLLATE "C" NOT NULL,
    pos text COLLATE "C" NOT NULL,
    gloss text NOT NULL,
    tag_count integer NULL,
    CONSTRAINT sense_counts_pkey PRIMARY KEY (source_id, sense_key),
    CONSTRAINT sense_counts_source_fkey
        FOREIGN KEY (source_id)
        REFERENCES knowledge.frequency_sources (source_id)
        ON DELETE CASCADE,
    CONSTRAINT sense_counts_sense_key_len_chk CHECK (
        char_length(sense_key) BETWEEN 1 AND 512
    ),
    CONSTRAINT sense_counts_lookup_key_len_chk CHECK (
        char_length(lookup_key) BETWEEN 1 AND 512
    ),
    CONSTRAINT sense_counts_pos_len_chk CHECK (char_length(pos) BETWEEN 1 AND 64),
    CONSTRAINT sense_counts_gloss_len_chk CHECK (char_length(gloss) BETWEEN 1 AND 4000),
    CONSTRAINT sense_counts_tag_count_chk CHECK (tag_count IS NULL OR tag_count > 0)
);

-- One build per dictionary version: source digests and rule versions it was made from.
CREATE TABLE knowledge.frequency_builds (
    source_version_id uuid NOT NULL,
    wordfreq_digest bytea NOT NULL,
    wordnet_digest bytea NOT NULL,
    normalization_rule text COLLATE "C" NOT NULL,
    queue_rule text COLLATE "C" NOT NULL,
    link_rule text COLLATE "C" NOT NULL,
    built_at timestamptz NOT NULL,
    CONSTRAINT frequency_builds_pkey PRIMARY KEY (source_version_id),
    CONSTRAINT frequency_builds_source_version_fkey
        FOREIGN KEY (source_version_id)
        REFERENCES knowledge.source_versions (source_version_id)
        ON DELETE CASCADE,
    CONSTRAINT frequency_builds_wordfreq_digest_len_chk CHECK (
        octet_length(wordfreq_digest) = 32
    ),
    CONSTRAINT frequency_builds_wordnet_digest_len_chk CHECK (
        octet_length(wordnet_digest) = 32
    ),
    CONSTRAINT frequency_builds_rules_len_chk CHECK (
        char_length(normalization_rule) BETWEEN 1 AND 64
        AND char_length(queue_rule) BETWEEN 1 AND 64
        AND char_length(link_rule) BETWEEN 1 AND 64
    )
);

-- Queue units of a build: a unit has a position or is folded into a lemma, never both.
CREATE TABLE knowledge.queue_units (
    source_version_id uuid NOT NULL,
    lookup_key text COLLATE "C" NOT NULL,
    display_form text NOT NULL,
    form_zipf numeric(4, 2) NULL,
    lemma_zipf numeric(4, 2) NULL,
    position integer NULL,
    folded_into text COLLATE "C" NULL,
    CONSTRAINT queue_units_pkey PRIMARY KEY (source_version_id, lookup_key),
    CONSTRAINT queue_units_position_key UNIQUE (source_version_id, position),
    CONSTRAINT queue_units_build_fkey
        FOREIGN KEY (source_version_id)
        REFERENCES knowledge.frequency_builds (source_version_id)
        ON DELETE CASCADE,
    CONSTRAINT queue_units_lookup_key_len_chk CHECK (
        char_length(lookup_key) BETWEEN 1 AND 512
    ),
    CONSTRAINT queue_units_display_form_len_chk CHECK (
        char_length(display_form) BETWEEN 1 AND 512
    ),
    CONSTRAINT queue_units_zipf_chk CHECK (
        (form_zipf IS NULL OR form_zipf BETWEEN 0.01 AND 9)
        AND (lemma_zipf IS NULL OR lemma_zipf BETWEEN 0.01 AND 9)
    ),
    CONSTRAINT queue_units_placement_chk CHECK (
        (position IS NOT NULL AND folded_into IS NULL AND position > 0)
        OR (
            position IS NULL AND folded_into IS NOT NULL
            AND char_length(folded_into) BETWEEN 1 AND 512
        )
    )
);

-- Meaning ranks of a build: one row per linked meaning; prefix_rank only inside the prefix.
CREATE TABLE knowledge.meaning_ranks (
    source_version_id uuid NOT NULL,
    concept_key text COLLATE "C" NOT NULL,
    english_key text COLLATE "C" NOT NULL,
    wordnet_sense_key text COLLATE "C" NOT NULL,
    tag_count integer NOT NULL,
    prefix_rank integer NULL,
    CONSTRAINT meaning_ranks_pkey PRIMARY KEY (source_version_id, concept_key),
    CONSTRAINT meaning_ranks_sense_key UNIQUE (source_version_id, wordnet_sense_key),
    CONSTRAINT meaning_ranks_build_fkey
        FOREIGN KEY (source_version_id)
        REFERENCES knowledge.frequency_builds (source_version_id)
        ON DELETE CASCADE,
    CONSTRAINT meaning_ranks_concept_key_len_chk CHECK (
        char_length(concept_key) BETWEEN 1 AND 2048
    ),
    CONSTRAINT meaning_ranks_english_key_len_chk CHECK (
        char_length(english_key) BETWEEN 1 AND 512
    ),
    CONSTRAINT meaning_ranks_sense_key_len_chk CHECK (
        char_length(wordnet_sense_key) BETWEEN 1 AND 512
    ),
    CONSTRAINT meaning_ranks_tag_count_chk CHECK (tag_count > 0),
    CONSTRAINT meaning_ranks_prefix_rank_chk CHECK (prefix_rank IS NULL OR prefix_rank > 0)
);

-- Capability roles and per-table grants. Roles are cluster-wide NOLOGIN capabilities;
-- LOGIN membership and credentials stay outside reviewed SQL (feature ADR 0001 section 2,
-- data-model.md Roles). The migration owner keeps table ownership.
--
--   lewo_knowledge         runtime: read L0; read and write L1, L2, the quota ledger
--                          and sense references; read the frequency ranks.
--   lewo_knowledge_import  operator import: write L0, source versions and frequency
--                          data; revalidate L2.
--
-- Every grant is explicit, per table and per verb. There is no schema-wide grant and no
-- default privilege, so a new knowledge table needs its own grants.
-- search_path on NOLOGIN roles is defense-in-depth only; runtime pools fix member sessions.

DO $$
DECLARE
    role_name text;
    role_oid oid;
BEGIN
    FOREACH role_name IN ARRAY ARRAY['lewo_knowledge', 'lewo_knowledge_import']
    LOOP
        IF NOT EXISTS (
            SELECT 1
              FROM pg_catalog.pg_roles
             WHERE rolname = role_name
        ) THEN
            EXECUTE pg_catalog.format(
                'CREATE ROLE %I NOLOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE
                    NOREPLICATION NOBYPASSRLS',
                role_name
            );
        END IF;

        SELECT oid
          INTO role_oid
          FROM pg_catalog.pg_roles
         WHERE rolname = role_name;

        IF EXISTS (
            SELECT 1
              FROM pg_catalog.pg_roles
             WHERE oid = role_oid
               AND (rolcanlogin OR rolsuper OR rolcreatedb OR rolcreaterole
                    OR rolreplication OR rolbypassrls)
        ) THEN
            RAISE EXCEPTION '% has unsafe role attributes', role_name;
        END IF;
    END LOOP;
END
$$;

REVOKE ALL ON SCHEMA knowledge FROM PUBLIC;
REVOKE ALL ON ALL TABLES IN SCHEMA knowledge FROM PUBLIC;
GRANT USAGE ON SCHEMA knowledge TO lewo_knowledge, lewo_knowledge_import;

-- lewo_knowledge (runtime). L0 is read-only.
GRANT SELECT ON knowledge.source_declarations,
  knowledge.source_versions,
  knowledge.l0_entry_senses,
  knowledge.l0_translations TO lewo_knowledge;
-- L1: lookup records are written by lookups and deleted after 60 days (FR-014).
GRANT SELECT, INSERT, DELETE ON knowledge.lookup_records TO lewo_knowledge;
-- L2: natural-key upserts with provenance (data-model.md Determinism).
GRANT SELECT, INSERT, UPDATE ON knowledge.lexemes,
  knowledge.concepts,
  knowledge.senses,
  knowledge.provenance_entries TO lewo_knowledge;
-- L1q quota ledger: reservation and settlement are conditional updates (research R7).
GRANT SELECT, INSERT, UPDATE ON knowledge.source_quota_ledger TO lewo_knowledge;
-- Sense references from learning outbox events, consumed once per event (research R8).
GRANT SELECT, INSERT, DELETE ON knowledge.sense_references TO lewo_knowledge;
GRANT SELECT, INSERT ON knowledge.inbox_processed_events TO lewo_knowledge;
-- Lookup reads the ranks of a current build only (020).
GRANT SELECT ON knowledge.frequency_sources,
  knowledge.frequency_builds,
  knowledge.meaning_ranks TO lewo_knowledge;

-- lewo_knowledge_import (operator). Declarations are seeded by migration only.
GRANT SELECT ON knowledge.source_declarations TO lewo_knowledge_import;
GRANT SELECT, INSERT, UPDATE, DELETE ON knowledge.source_versions TO lewo_knowledge_import;
GRANT SELECT, INSERT, DELETE ON knowledge.l0_entry_senses,
  knowledge.l0_translations TO lewo_knowledge_import;
-- Activation analyses both L0 tables before revalidation; the import role does not own
-- them, so it needs MAINTAIN (PostgreSQL 17 and later; 021 FR-004).
GRANT MAINTAIN ON knowledge.l0_entry_senses, knowledge.l0_translations TO lewo_knowledge_import;
-- Revalidation (ADR 0003 section 8): move or add provenance, withdraw senses, delete
-- unreferenced withdrawn records. It reads references but never writes them.
GRANT SELECT, INSERT, UPDATE, DELETE ON knowledge.provenance_entries TO lewo_knowledge_import;
GRANT SELECT, UPDATE, DELETE ON knowledge.lexemes,
  knowledge.concepts,
  knowledge.senses TO lewo_knowledge_import;
GRANT SELECT ON knowledge.sense_references TO lewo_knowledge_import;
-- Frequency sources and builds (020). `rank` empties queue_units with TRUNCATE inside its
-- transaction (022 FR-001).
GRANT SELECT, INSERT, UPDATE, DELETE ON knowledge.frequency_sources,
  knowledge.form_frequencies,
  knowledge.sense_counts,
  knowledge.frequency_builds,
  knowledge.queue_units,
  knowledge.meaning_ranks TO lewo_knowledge_import;
GRANT TRUNCATE ON knowledge.queue_units TO lewo_knowledge_import;

ALTER ROLE lewo_knowledge SET search_path TO knowledge, pg_catalog;
ALTER ROLE lewo_knowledge_import SET search_path TO knowledge, pg_catalog;

-- Cross-schema isolation: no other module's capability shares knowledge SQL, and the
-- knowledge roles hold nothing in the other schemas, even when the roles pre-exist.
REVOKE ALL ON SCHEMA knowledge FROM lewo_identity_access, lewo_language_profile,
  lewo_onboarding, lewo_catalogue_publisher, lewo_account_policy_runtime,
  lewo_account_policy_admin, lewo_account_policy_migration;
REVOKE ALL ON ALL TABLES IN SCHEMA knowledge FROM lewo_identity_access,
  lewo_language_profile, lewo_onboarding, lewo_catalogue_publisher,
  lewo_account_policy_runtime, lewo_account_policy_admin, lewo_account_policy_migration;
REVOKE ALL ON SCHEMA identity_access, language_profile, onboarding, account_policy
  FROM lewo_knowledge, lewo_knowledge_import;
REVOKE ALL ON ALL TABLES IN SCHEMA identity_access, language_profile, onboarding,
  account_policy FROM lewo_knowledge, lewo_knowledge_import;

DO $$
BEGIN
    IF pg_catalog.to_regclass('public._sqlx_migrations') IS NOT NULL THEN
        EXECUTE 'REVOKE ALL ON TABLE public._sqlx_migrations FROM lewo_knowledge';
        EXECUTE 'REVOKE ALL ON TABLE public._sqlx_migrations FROM lewo_knowledge_import';
    END IF;
END
$$;

-- L0 retention (018 FR-016, ADR 0003 section 7). The retention worker runs as the
-- runtime role, which only reads L0. This table-owner SECURITY DEFINER function deletes
-- nothing except L0 rows of a superseded version past its delete_after, so the runtime
-- needs no write grant on L0. L1 needs no function: the runtime may delete it.

-- Deletes at most p_limit L0 rows of one expired version and returns their number. The
-- version becomes 'deleted' when no row is left; its row stays, because L1 references it.
CREATE FUNCTION knowledge.delete_expired_l0(p_limit integer)
RETURNS bigint
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path TO pg_catalog, pg_temp
AS $$
DECLARE
    expired_id uuid;
    removed bigint;
    translations bigint;
BEGIN
    IF p_limit IS NULL OR p_limit <= 0 THEN
        RAISE EXCEPTION 'invalid retention batch' USING ERRCODE = '22023';
    END IF;

    SELECT source_version_id
      INTO expired_id
      FROM knowledge.source_versions
     WHERE status = 'superseded'
       AND delete_after <= now()
     ORDER BY delete_after, source_version_id
     LIMIT 1
       FOR UPDATE SKIP LOCKED;
    IF NOT FOUND THEN
        RETURN 0;
    END IF;

    DELETE FROM knowledge.l0_entry_senses
     WHERE ctid = ANY (ARRAY(
        SELECT ctid FROM knowledge.l0_entry_senses
         WHERE source_version_id = expired_id
         LIMIT p_limit));
    GET DIAGNOSTICS removed = ROW_COUNT;

    DELETE FROM knowledge.l0_translations
     WHERE ctid = ANY (ARRAY(
        SELECT ctid FROM knowledge.l0_translations
         WHERE source_version_id = expired_id
         LIMIT p_limit - removed));
    GET DIAGNOSTICS translations = ROW_COUNT;
    removed := removed + translations;

    IF removed < p_limit THEN
        UPDATE knowledge.source_versions
           SET status = 'deleted'
         WHERE source_version_id = expired_id;
    END IF;
    RETURN removed;
END;
$$;

REVOKE ALL ON FUNCTION knowledge.delete_expired_l0(integer) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION knowledge.delete_expired_l0(integer) TO lewo_knowledge;
