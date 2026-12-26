-- Rows outside the active language catalogue (030 data-model.md "Leftover query").
--
-- One read-only statement without parameters. The allowed option identifiers and tags
-- are those of the catalogue version with status 'active'; the statement names no
-- language. Without an active catalogue every row of every table counts. Run it after
-- the activation of the dictionary version of import rule 6: before it the active
-- dictionary version still holds translations in other languages.
--
-- Result: seven rows, columns kind and count, in the order of the data model. No
-- identifier of an account, a word or a form is returned.
WITH active_options AS (
    SELECT o.language_option_id,
           o.bcp47_tag COLLATE "C" AS tag
      FROM language_profile.language_option_revisions AS o
      JOIN language_profile.language_catalogue_versions AS c
        ON c.catalogue_version = o.catalogue_version
     WHERE c.status = 'active'
),
leftovers (position, kind, count) AS (
    SELECT 1, 'language_sets', COUNT(*)
      FROM language_profile.language_sets AS s
     WHERE s.native_option_id NOT IN (SELECT language_option_id FROM active_options)
        OR s.learning_option_id NOT IN (SELECT language_option_id FROM active_options)
    UNION ALL
    SELECT 2, 'language_set_targets', COUNT(*)
      FROM language_profile.language_set_targets AS t
     WHERE t.target_option_id NOT IN (SELECT language_option_id FROM active_options)
    UNION ALL
    SELECT 3, 'learning_units', COUNT(*)
      FROM learning.learning_units AS u
     WHERE u.typed_lang NOT IN (SELECT tag FROM active_options)
    UNION ALL
    SELECT 4, 'unit_selections', COUNT(*)
      FROM learning.unit_selections AS us
     WHERE us.lang NOT IN (SELECT tag FROM active_options)
    UNION ALL
    SELECT 5, 'lexemes', COUNT(*)
      FROM knowledge.lexemes AS l
     WHERE l.lang NOT IN (SELECT tag FROM active_options)
    UNION ALL
    SELECT 6, 'lookup_records', COUNT(*)
      FROM knowledge.lookup_records AS r
     WHERE r.lang NOT IN (SELECT tag FROM active_options)
        OR EXISTS (
            SELECT 1
              FROM unnest(r.requested_langs) AS requested (tag)
             WHERE requested.tag COLLATE "C" NOT IN (SELECT tag FROM active_options)
        )
    UNION ALL
    SELECT 7, 'active_translations', COUNT(*)
      FROM knowledge.l0_translations AS tr
      JOIN knowledge.source_versions AS v
        ON v.source_version_id = tr.source_version_id
     WHERE v.status = 'active'
       AND tr.lang NOT IN (SELECT tag FROM active_options)
)
SELECT kind, count
  FROM leftovers
 ORDER BY position;
