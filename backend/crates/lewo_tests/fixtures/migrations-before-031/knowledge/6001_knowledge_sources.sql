-- knowledge owning schema, source declarations and L0 snapshot tables (018 / T005)
-- Version band: 6xxx. All objects are schema-qualified. No foreign keys to other
-- schemas and no user identifier columns (data-model.md, ADR 0003 section 9).
-- The dictionary snapshot itself is loaded by the operator import, not here
-- (spec Migration Requirements). Role grants follow in the _roles band.

CREATE SCHEMA knowledge;

COMMENT ON SCHEMA knowledge IS
  'Owns shared knowledge: source declarations, L0 snapshots, L1 lookups and L2 records.';

-- SourceDeclaration (ADR 0003 section 1). A local snapshot declares no quota, so the
-- quota columns are either all NULL or all set.
CREATE TABLE knowledge.source_declarations (
    source_id text COLLATE "C" NOT NULL,
    declaration_version integer NOT NULL,
    source_name text NOT NULL,
    licence_spdx text COLLATE "C" NOT NULL,
    licence_url text NOT NULL,
    storage_permission text NOT NULL,
    source_kind text NOT NULL,
    privacy_class text NOT NULL,
    languages text[] NOT NULL,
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
    CONSTRAINT source_declarations_languages_chk CHECK (
        cardinality(languages) BETWEEN 1 AND 64
        AND array_position(languages, NULL) IS NULL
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
-- Languages are the catalogue options mapped by wiktextract-mapping/1 (research R3).
INSERT INTO knowledge.source_declarations (
    source_id,
    declaration_version,
    source_name,
    licence_spdx,
    licence_url,
    storage_permission,
    source_kind,
    privacy_class,
    languages,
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
    ARRAY['en', 'fr', 'it', 'pt-BR', 'pt-PT', 'ru', 'ar', 'he',
          'sr', 'sr-Cyrl', 'sr-Latn', 'zh', 'zh-Hans', 'zh-Hant'],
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
-- wiktextract-mapping/1 key and is absent for senses outside any translation group.
CREATE TABLE knowledge.l0_entry_senses (
    source_version_id uuid NOT NULL,
    sense_key text COLLATE "C" NOT NULL,
    lang text COLLATE "C" NOT NULL,
    lookup_key text NOT NULL,
    display_form text NOT NULL,
    pos text NOT NULL,
    gloss text NOT NULL,
    concept_key text COLLATE "C" NULL,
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
    )
);

CREATE INDEX l0_entry_senses_lookup_idx
    ON knowledge.l0_entry_senses (source_version_id, lang, lookup_key);

CREATE INDEX l0_entry_senses_concept_idx
    ON knowledge.l0_entry_senses (source_version_id, concept_key)
    WHERE concept_key IS NOT NULL;

-- L0 translation rows for catalogue languages. The second index is the reverse
-- (language, lookup key) -> concept key index used by non-English lookup (research R2).
CREATE TABLE knowledge.l0_translations (
    source_version_id uuid NOT NULL,
    concept_key text COLLATE "C" NOT NULL,
    lang text COLLATE "C" NOT NULL,
    lookup_key text NOT NULL,
    display_form text NOT NULL,
    variant_tags text[] NOT NULL,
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
    )
);

CREATE INDEX l0_translations_reverse_idx
    ON knowledge.l0_translations (source_version_id, lang, lookup_key);
