-- knowledge L2 knowledge base: lexemes, concepts, senses and provenance (018 / T006)
-- Identifiers are issued by the repository (UUIDv7); no column DEFAULT generates them.
-- Natural keys make upserts reuse identifiers (data-model.md Determinism, DM-008).
-- No user identifier columns and no foreign keys to other schemas (DM-006, ADR 0003
-- section 9). Rows are written by the runtime, never by this migration.

-- Lexeme identity is (lang, normalized form, subject type, lexical category) under
-- lexeme-normalization/1 (DM-005). The category is optional, and a missing category
-- is one identity value, hence NULLS NOT DISTINCT.
CREATE TABLE knowledge.lexemes (
    lexeme_id uuid NOT NULL,
    lang text COLLATE "C" NOT NULL,
    normalized_form text COLLATE "C" NOT NULL,
    subject_type text NOT NULL,
    lexical_category text NULL,
    display_form text NOT NULL,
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
    )
);

-- Concept: keyed by the source's concept key (wiktextract-mapping/1, research R2).
-- The support count is derived from provenance and is not stored.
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
-- key; the repository removes entries with their record. Rule versions are those of
-- data-model.md.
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
    )
);

CREATE INDEX provenance_entries_source_version_idx
    ON knowledge.provenance_entries (source_version_id);
