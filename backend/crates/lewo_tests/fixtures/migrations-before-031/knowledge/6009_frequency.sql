-- Word frequency sources and builds (020, data-model.md "New tables (6009)").
--
-- Only new tables are added; no existing table, column or row changes. NULL means unknown
-- and zero is never stored (DM-004). Source rows hold the current file of each source;
-- builds belong to a dictionary version and are deleted with it.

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

-- Grants (data-model.md Grants). Explicit per table and verb, as in 6004.
REVOKE ALL ON knowledge.frequency_sources,
  knowledge.form_frequencies,
  knowledge.sense_counts,
  knowledge.frequency_builds,
  knowledge.queue_units,
  knowledge.meaning_ranks FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE, DELETE ON knowledge.frequency_sources,
  knowledge.form_frequencies,
  knowledge.sense_counts,
  knowledge.frequency_builds,
  knowledge.queue_units,
  knowledge.meaning_ranks TO lewo_knowledge_import;
-- Lookup reads the ranks of a current build only.
GRANT SELECT ON knowledge.frequency_sources,
  knowledge.frequency_builds,
  knowledge.meaning_ranks TO lewo_knowledge;
