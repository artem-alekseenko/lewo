//! Feature 031 T005 (FR-007, AC-US2-001): a database built from the migrations as they were
//! before feature 031 (`fixtures/migrations-before-031`, a byte copy of the 44 files) must have
//! the same schema as one built by the reviewed migrator.
//!
//! Compared per object, by name: tables, columns with type, default and nullability (not their
//! order), constraints, indexes, functions, triggers, owners, grants on schemas, tables, columns
//! and functions, default privileges, role attributes, memberships and search paths, and every
//! row in a table without its time of insertion. Comments are not compared.
//!
//! Roles are shared by all databases of one server, so each side is built in its own server.
//!
//! Feature 031 T011 (FM-001, AC-US2-002): the reviewed migrator stops on a database with the old
//! ledger and changes nothing there, and a second run on a new database applies 0 migrations.

use std::collections::BTreeMap;
use std::collections::BTreeSet;

use anyhow::{Context, Result};
use api_runtime::composition::migrate::{
    MigrationConnection, expected_reviewed_migration_versions, run_reviewed_migrations,
};
use sqlx::PgPool;
use sqlx::migrate::Migrator;
use test_support::{IsolatedDatabase, PostgresTestEnv};

/// `{SORTED_ACL_START} <aclitem[]> {SORTED_ACL_END}` gives the items as sorted text.
const SORTED_ACL_START: &str =
    "pg_catalog.array_to_string(ARRAY(SELECT x::text FROM pg_catalog.unnest(";
const SORTED_ACL_END: &str = ") x ORDER BY 1), ' ')";

const USER_SCHEMAS: &str = "n.nspname NOT IN ('pg_catalog', 'information_schema') \
     AND n.nspname NOT LIKE 'pg\\_toast%' AND n.nspname NOT LIKE 'pg\\_temp%'";

/// Differences allowed by FR-007 (order of columns, comments, the migration ledger and the seeded
/// end of the open beta). Each entry is the start of a snapshot key. Nothing else may be listed,
/// except the changes of later features named below.
const ALLOWED_DIFFERENCES: &[&str] = &[
    "row public._sqlx_migrations ",
    "row account_policy.beta_revisions ",
    // Feature 032 T002 (FR-003): the outbox also carries LearningUnitSenseConfirmedV1, edited in
    // 7001 while no real database has it.
    "constraint learning.learning_outbox.learning_outbox_event_type_chk",
];

/// Columns that hold the time a row was inserted (for the ledger also how long its migration
/// took), as `schema.table.column`. Left out of rows.
const INSERTION_TIME_COLUMNS: &[&str] = &[
    "account_policy.beta_revisions.recorded_at",
    "knowledge.source_declarations.declared_at",
    "onboarding.experiment_configurations.updated_at",
    "onboarding.onboarding_feature_configurations.updated_at",
    "public._sqlx_migrations.installed_on",
    "public._sqlx_migrations.execution_time",
];

/// Migrator over the copy of the old files, in the same global order as the reviewed one.
fn migrator_before_031() -> Migrator {
    let parts = [
        sqlx::migrate!("fixtures/migrations-before-031/identity_access"),
        sqlx::migrate!("fixtures/migrations-before-031/language_profile"),
        sqlx::migrate!("fixtures/migrations-before-031/onboarding"),
        sqlx::migrate!("fixtures/migrations-before-031/_roles"),
        sqlx::migrate!("fixtures/migrations-before-031/account_policy"),
        sqlx::migrate!("fixtures/migrations-before-031/knowledge"),
        sqlx::migrate!("fixtures/migrations-before-031/learning"),
    ];
    let mut migrations = Vec::new();
    for part in parts {
        migrations.extend(part.migrations.iter().cloned());
    }
    migrations.sort();
    let versions: BTreeSet<i64> = migrations.iter().map(|m| m.version).collect();
    assert_eq!(versions.len(), migrations.len(), "duplicate old version");
    assert_eq!(migrations.len(), 44, "the copy holds the 44 old files");
    let mut migrator = Migrator::with_migrations(migrations);
    migrator.set_ignore_missing(false);
    migrator.set_locking(true);
    migrator
}

async fn build_before_031(env: &PostgresTestEnv) -> Result<(IsolatedDatabase, PgPool)> {
    let db = env.create_isolated_database("schema_before_031").await?;
    let pool = db.connect_pool().await?;
    migrator_before_031()
        .run(&pool)
        .await
        .context("apply the migrations before 031")?;
    Ok((db, pool))
}

async fn build_reviewed(env: &PostgresTestEnv) -> Result<(IsolatedDatabase, PgPool)> {
    let db = env.create_isolated_database("schema_reviewed").await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply the reviewed migrations")?;
    let pool = db.connect_pool().await?;
    Ok((db, pool))
}

/// Object key → definition. Keys start with the object kind.
type Snapshot = BTreeMap<String, String>;

fn snapshot_queries() -> Vec<(&'static str, String)> {
    vec![
        (
            "table",
            format!(
                "SELECT n.nspname || '.' || c.relname, c.relkind::text
                   FROM pg_catalog.pg_class c
                   JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
                  WHERE c.relkind IN ('r', 'p', 'v', 'm', 'f') AND {USER_SCHEMAS}"
            ),
        ),
        (
            "column",
            format!(
                "SELECT n.nspname || '.' || c.relname || '.' || a.attname,
                        'type=' || pg_catalog.format_type(a.atttypid, a.atttypmod)
                        || ' default=' || coalesce(pg_catalog.pg_get_expr(d.adbin, d.adrelid), '-')
                        || ' not_null=' || a.attnotnull::text
                        || ' identity=' || a.attidentity::text
                        || ' generated=' || a.attgenerated::text
                   FROM pg_catalog.pg_attribute a
                   JOIN pg_catalog.pg_class c ON c.oid = a.attrelid
                   JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
                   LEFT JOIN pg_catalog.pg_attrdef d
                          ON d.adrelid = a.attrelid AND d.adnum = a.attnum
                  WHERE c.relkind IN ('r', 'p', 'v', 'm', 'f') AND a.attnum > 0
                    AND NOT a.attisdropped AND {USER_SCHEMAS}"
            ),
        ),
        (
            "constraint",
            format!(
                "SELECT n.nspname || '.' || coalesce(c.relname, '-') || '.' || k.conname,
                        k.contype::text || ' ' || pg_catalog.pg_get_constraintdef(k.oid)
                        || ' deferrable=' || k.condeferrable::text
                        || ' deferred=' || k.condeferred::text
                   FROM pg_catalog.pg_constraint k
                   JOIN pg_catalog.pg_namespace n ON n.oid = k.connamespace
                   LEFT JOIN pg_catalog.pg_class c ON c.oid = k.conrelid
                  WHERE {USER_SCHEMAS}"
            ),
        ),
        (
            "index",
            format!(
                "SELECT n.nspname || '.' || c.relname, pg_catalog.pg_get_indexdef(c.oid)
                   FROM pg_catalog.pg_class c
                   JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
                  WHERE c.relkind IN ('i', 'I') AND {USER_SCHEMAS}"
            ),
        ),
        (
            "function",
            format!(
                "SELECT n.nspname || '.' || p.proname
                        || '(' || pg_catalog.pg_get_function_identity_arguments(p.oid) || ')',
                        CASE WHEN p.prokind IN ('f', 'p')
                             THEN pg_catalog.pg_get_functiondef(p.oid)
                             ELSE p.prokind::text END
                   FROM pg_catalog.pg_proc p
                   JOIN pg_catalog.pg_namespace n ON n.oid = p.pronamespace
                  WHERE {USER_SCHEMAS}"
            ),
        ),
        (
            "trigger",
            format!(
                "SELECT n.nspname || '.' || c.relname || '.' || t.tgname,
                        pg_catalog.pg_get_triggerdef(t.oid) || ' enabled=' || t.tgenabled::text
                   FROM pg_catalog.pg_trigger t
                   JOIN pg_catalog.pg_class c ON c.oid = t.tgrelid
                   JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
                  WHERE NOT t.tgisinternal AND {USER_SCHEMAS}"
            ),
        ),
        (
            "owner",
            format!(
                "SELECT 'schema ' || n.nspname, pg_catalog.pg_get_userbyid(n.nspowner)
                   FROM pg_catalog.pg_namespace n
                  WHERE {USER_SCHEMAS}
                 UNION ALL
                 SELECT 'relation ' || n.nspname || '.' || c.relname,
                        pg_catalog.pg_get_userbyid(c.relowner)
                   FROM pg_catalog.pg_class c
                   JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
                  WHERE c.relkind IN ('r', 'p', 'v', 'm', 'f', 'S') AND {USER_SCHEMAS}
                 UNION ALL
                 SELECT 'function ' || n.nspname || '.' || p.proname
                        || '(' || pg_catalog.pg_get_function_identity_arguments(p.oid) || ')',
                        pg_catalog.pg_get_userbyid(p.proowner)
                   FROM pg_catalog.pg_proc p
                   JOIN pg_catalog.pg_namespace n ON n.oid = p.pronamespace
                  WHERE {USER_SCHEMAS}
                 UNION ALL
                 SELECT 'type ' || n.nspname || '.' || t.typname,
                        pg_catalog.pg_get_userbyid(t.typowner)
                   FROM pg_catalog.pg_type t
                   JOIN pg_catalog.pg_namespace n ON n.oid = t.typnamespace
                  WHERE t.typtype IN ('d', 'e', 'r', 'm') AND {USER_SCHEMAS}"
            ),
        ),
        (
            "grant",
            format!(
                "SELECT 'schema ' || n.nspname,
                        {SORTED_ACL_START} coalesce(n.nspacl,
                            pg_catalog.acldefault('n', n.nspowner)) {SORTED_ACL_END}
                   FROM pg_catalog.pg_namespace n
                  WHERE {USER_SCHEMAS}
                 UNION ALL
                 SELECT 'relation ' || n.nspname || '.' || c.relname,
                        {SORTED_ACL_START} coalesce(c.relacl, pg_catalog.acldefault(
                            CASE WHEN c.relkind = 'S' THEN 's' ELSE 'r' END::\"char\",
                            c.relowner)) {SORTED_ACL_END}
                   FROM pg_catalog.pg_class c
                   JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
                  WHERE c.relkind IN ('r', 'p', 'v', 'm', 'f', 'S') AND {USER_SCHEMAS}
                 UNION ALL
                 SELECT 'column ' || n.nspname || '.' || c.relname || '.' || a.attname,
                        {SORTED_ACL_START} a.attacl {SORTED_ACL_END}
                   FROM pg_catalog.pg_attribute a
                   JOIN pg_catalog.pg_class c ON c.oid = a.attrelid
                   JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
                  WHERE a.attacl IS NOT NULL AND a.attnum > 0 AND NOT a.attisdropped
                    AND {USER_SCHEMAS}
                 UNION ALL
                 SELECT 'function ' || n.nspname || '.' || p.proname
                        || '(' || pg_catalog.pg_get_function_identity_arguments(p.oid) || ')',
                        {SORTED_ACL_START} coalesce(p.proacl,
                            pg_catalog.acldefault('f', p.proowner)) {SORTED_ACL_END}
                   FROM pg_catalog.pg_proc p
                   JOIN pg_catalog.pg_namespace n ON n.oid = p.pronamespace
                  WHERE {USER_SCHEMAS}"
            ),
        ),
        (
            "default_privilege",
            format!(
                "SELECT pg_catalog.pg_get_userbyid(d.defaclrole) || ' '
                        || coalesce(n.nspname, '*') || ' ' || d.defaclobjtype::text,
                        {SORTED_ACL_START} d.defaclacl {SORTED_ACL_END}
                   FROM pg_catalog.pg_default_acl d
                   LEFT JOIN pg_catalog.pg_namespace n ON n.oid = d.defaclnamespace"
            ),
        ),
        (
            "role",
            "SELECT r.rolname,
                    'super=' || r.rolsuper::text || ' inherit=' || r.rolinherit::text
                    || ' createrole=' || r.rolcreaterole::text
                    || ' createdb=' || r.rolcreatedb::text
                    || ' login=' || r.rolcanlogin::text
                    || ' replication=' || r.rolreplication::text
                    || ' bypassrls=' || r.rolbypassrls::text
                    || ' connlimit=' || r.rolconnlimit::text
                    || ' valid_until=' || coalesce(r.rolvaliduntil::text, '-')
               FROM pg_catalog.pg_roles r
              WHERE r.rolname NOT LIKE 'pg\\_%'"
                .to_owned(),
        ),
        (
            "membership",
            "SELECT pg_catalog.pg_get_userbyid(m.member) || ' in '
                    || pg_catalog.pg_get_userbyid(m.roleid) || ' by '
                    || pg_catalog.pg_get_userbyid(m.grantor),
                    'admin=' || m.admin_option::text || ' inherit=' || m.inherit_option::text
                    || ' set=' || m.set_option::text
               FROM pg_catalog.pg_auth_members m"
                .to_owned(),
        ),
        (
            "role_setting",
            "SELECT coalesce(pg_catalog.pg_get_userbyid(nullif(s.setrole, 0::oid)), '*') || ' in '
                    || CASE WHEN s.setdatabase = 0::oid THEN '*'
                            WHEN d.datname = pg_catalog.current_database() THEN 'this'
                            ELSE d.datname END,
                    pg_catalog.array_to_string(s.setconfig, ' ')
               FROM pg_catalog.pg_db_role_setting s
               LEFT JOIN pg_catalog.pg_database d ON d.oid = s.setdatabase"
                .to_owned(),
        ),
    ]
}

/// Every row of every table as JSON without the columns of [`INSERTION_TIME_COLUMNS`].
/// Key `row <table> <json>`, value the number of equal rows.
async fn read_rows(pool: &PgPool, out: &mut Snapshot) -> Result<()> {
    let tables: Vec<(String, String)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT n.nspname || '.' || c.relname,
                pg_catalog.quote_ident(n.nspname) || '.' || pg_catalog.quote_ident(c.relname)
           FROM pg_catalog.pg_class c
           JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
          WHERE c.relkind = 'r' AND {USER_SCHEMAS}"
    )))
    .fetch_all(pool)
    .await
    .context("list tables")?;
    for (name, quoted) in tables {
        let prefix = format!("{name}.");
        let left_out: Vec<String> = INSERTION_TIME_COLUMNS
            .iter()
            .filter_map(|column| column.strip_prefix(&prefix).map(str::to_owned))
            .collect();
        // `quoted` comes from quote_ident on catalogue names.
        let rows: Vec<(String,)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT (pg_catalog.to_jsonb(snapshot_row.*) - $1::text[])::text
               FROM {quoted} snapshot_row"
        )))
        .bind(left_out)
        .fetch_all(pool)
        .await
        .with_context(|| format!("read rows of {name}"))?;
        for (row,) in rows {
            let count = out.entry(format!("row {name} {row}")).or_default();
            let next = count.parse::<u64>().unwrap_or(0) + 1;
            *count = next.to_string();
        }
    }
    Ok(())
}

async fn snapshot(pool: &PgPool) -> Result<Snapshot> {
    let mut out = Snapshot::new();
    for (kind, query) in snapshot_queries() {
        let rows: Vec<(String, String)> = sqlx::query_as(sqlx::AssertSqlSafe(query))
            .fetch_all(pool)
            .await
            .with_context(|| format!("read {kind} snapshot"))?;
        for (name, definition) in rows {
            let key = format!("{kind} {name}");
            anyhow::ensure!(
                out.insert(key.clone(), definition).is_none(),
                "duplicate key {key}"
            );
        }
    }
    read_rows(pool, &mut out).await?;
    Ok(out)
}

/// One line per object that exists on one side only or differs and is not allowed.
fn differences(before_031: &Snapshot, reviewed: &Snapshot) -> Vec<String> {
    let keys: BTreeSet<&String> = before_031.keys().chain(reviewed.keys()).collect();
    keys.into_iter()
        .filter(|key| {
            !ALLOWED_DIFFERENCES
                .iter()
                .any(|allowed| key.starts_with(allowed))
        })
        .filter_map(|key| match (before_031.get(key), reviewed.get(key)) {
            (Some(_), None) => Some(format!("only before 031: {key}")),
            (None, Some(_)) => Some(format!("only reviewed: {key}")),
            (Some(old), Some(new)) if old != new => Some(format!(
                "changed: {key}\n  before 031: {old}\n  reviewed:   {new}"
            )),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn initial_schema_matches_migrations_before_031() -> Result<()> {
    let (old_env, new_env) = tokio::try_join!(PostgresTestEnv::start(), PostgresTestEnv::start())?;
    let (old_db, old_pool) = build_before_031(&old_env).await?;
    let (new_db, new_pool) = build_reviewed(&new_env).await?;

    let before_031 = snapshot(&old_pool).await?;
    let reviewed = snapshot(&new_pool).await?;
    // Kinds the migrations produce. `default_privilege` is compared but not listed: the only
    // statement, `ALTER DEFAULT PRIVILEGES REVOKE ALL ON TABLES FROM PUBLIC`, equals the
    // built-in default, so PostgreSQL keeps no pg_default_acl row on either side.
    for kind in [
        "table",
        "column",
        "constraint",
        "index",
        "function",
        "trigger",
        "owner",
        "grant",
        "role",
        "membership",
        "role_setting",
        "row",
    ] {
        assert!(
            before_031
                .keys()
                .any(|key| key.starts_with(&format!("{kind} "))),
            "the snapshot reads at least one {kind}"
        );
    }
    let found = differences(&before_031, &reviewed);
    assert!(
        found.is_empty(),
        "schema differences:\n{}",
        found.join("\n")
    );

    old_pool.close().await;
    new_pool.close().await;
    old_db.cleanup().await?;
    new_db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn initial_schema_finds_one_altered_object() -> Result<()> {
    let (old_env, new_env) = tokio::try_join!(PostgresTestEnv::start(), PostgresTestEnv::start())?;
    let (old_db, old_pool) = build_before_031(&old_env).await?;
    let (new_db, new_pool) = build_reviewed(&new_env).await?;

    sqlx::query(
        "ALTER TABLE identity_access.product_users ALTER COLUMN created_at SET DEFAULT now()",
    )
    .execute(&old_pool)
    .await
    .context("alter one column")?;

    let found = differences(&snapshot(&old_pool).await?, &snapshot(&new_pool).await?);
    assert_eq!(found.len(), 1, "differences:\n{}", found.join("\n"));
    assert!(
        found[0].starts_with("changed: column identity_access.product_users.created_at\n"),
        "unexpected difference: {}",
        found[0]
    );
    assert!(found[0].contains("default=now()"), "{}", found[0]);

    old_pool.close().await;
    new_pool.close().await;
    old_db.cleanup().await?;
    new_db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn initial_schema_finds_one_altered_grant_and_one_altered_seed() -> Result<()> {
    let (old_env, new_env) = tokio::try_join!(PostgresTestEnv::start(), PostgresTestEnv::start())?;
    let (old_db, old_pool) = build_before_031(&old_env).await?;
    let (new_db, new_pool) = build_reviewed(&new_env).await?;

    sqlx::query("GRANT DELETE ON identity_access.product_users TO lewo_identity_access")
        .execute(&old_pool)
        .await
        .context("alter one grant")?;
    sqlx::query(
        "UPDATE onboarding.onboarding_feature_configurations SET configuration_version = 'v2'
          WHERE feature_key = 'language-profile-onboarding-enabled'",
    )
    .execute(&old_pool)
    .await
    .context("alter one seed")?;

    let found = differences(&snapshot(&old_pool).await?, &snapshot(&new_pool).await?);
    assert_eq!(found.len(), 3, "differences:\n{}", found.join("\n"));
    assert!(
        found.iter().any(|line| {
            line.starts_with("changed: grant relation identity_access.product_users\n")
        }),
        "the grant is found:\n{}",
        found.join("\n")
    );
    let seed = "row onboarding.onboarding_feature_configurations ";
    for side in ["only before 031: ", "only reviewed: "] {
        assert!(
            found
                .iter()
                .any(|line| line.starts_with(&format!("{side}{seed}"))),
            "the seed is found on side {side}:\n{}",
            found.join("\n")
        );
    }

    old_pool.close().await;
    new_pool.close().await;
    old_db.cleanup().await?;
    new_db.cleanup().await?;
    Ok(())
}

/// Every ledger row with all its columns, in version order.
async fn read_ledger(pool: &PgPool) -> Result<Vec<String>> {
    let rows: Vec<(String,)> = sqlx::query_as(
        "SELECT pg_catalog.to_jsonb(ledger.*)::text
           FROM public._sqlx_migrations ledger
          ORDER BY ledger.version",
    )
    .fetch_all(pool)
    .await
    .context("read the migration ledger")?;
    Ok(rows.into_iter().map(|(row,)| row).collect())
}

#[tokio::test]
async fn reviewed_migrator_stops_on_old_ledger_without_change() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let (old_db, old_pool) = build_before_031(&env).await?;
    let schema_before = snapshot(&old_pool).await?;
    let ledger_before = read_ledger(&old_pool).await?;
    assert_eq!(ledger_before.len(), 44, "the old ledger holds the 44 files");

    let result = run_reviewed_migrations(&MigrationConnection::new(old_db.database_url())).await;
    assert!(
        result.is_err(),
        "the reviewed migrator must stop on the old ledger, got {result:?}"
    );

    // Schema, grants, roles and every row, including the ledger and the seeds.
    let schema_after = snapshot(&old_pool).await?;
    let changed: Vec<&String> = schema_before
        .keys()
        .chain(schema_after.keys())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter(|key| schema_before.get(*key) != schema_after.get(*key))
        .collect();
    assert!(changed.is_empty(), "the old database changed: {changed:?}");
    assert_eq!(
        ledger_before,
        read_ledger(&old_pool).await?,
        "the ledger is unchanged"
    );

    old_pool.close().await;
    old_db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn reviewed_migrator_second_run_applies_nothing() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("schema_second_run").await?;
    let connection = MigrationConnection::new(db.database_url());
    let reviewed = expected_reviewed_migration_versions()?;

    let first = run_reviewed_migrations(&connection)
        .await
        .context("first run")?;
    assert_eq!(first.newly_applied, reviewed.len(), "first run applies all");

    let second = run_reviewed_migrations(&connection)
        .await
        .context("second run")?;
    assert_eq!(second.newly_applied, 0, "second run applies 0 migrations");
    assert_eq!(second.versions, reviewed);

    let pool = db.connect_pool().await?;
    assert_eq!(read_ledger(&pool).await?.len(), reviewed.len());
    pool.close().await;
    db.cleanup().await?;
    Ok(())
}
