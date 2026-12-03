//! SPEC 085 lane 02 tenant-isolation (Constitution III) inventory for migrations 0066-0071.
//! UNVERIFIED: written, never run.
//!
//! - `up_files_enable_and_force_rls_on_every_org_table` needs only the repository files.
//! - `every_org_table_is_forced_rls_with_an_org_policy` (ignored) needs a DISPOSABLE empty
//!   database that already has the `openvietgis_runtime` role and PostGIS (never live data):
//!   OVG085_TEST_ISOLATED=1 OVG085_TEST_MIGRATION_URL=postgres://owner@host/scratch
//!   cargo test -p ovg-storage --test spec085_rls_inventory -- --ignored
use std::collections::BTreeSet;
use std::path::PathBuf;

use ovg_storage::migrations::{database_name, run, Direction, Policy, RevisionSet, Target};
use sqlx::{Connection, PgConnection};

/// Schemas the 0066-0071 migrations create or alter tables in (checked against the SQL by
/// `up_files_enable_and_force_rls_on_every_org_table`, so a new schema fails the test).
const SCHEMAS: [&str; 4] = ["editing", "gis_access", "spatial", "workspace"];

/// Tables with an `organization_id` column that intentionally have no forced RLS, each with
/// its reason. Empty today: every org-scoped table in these schemas is ENABLE + FORCE RLS
/// with a tenant policy. A new table without RLS fails both tests until it is listed here
/// (with a reason a reviewer accepts) or given RLS.
const NO_RLS_ALLOWLIST: &[(&str, &str)] = &[];

/// Tables 0066-0071 create with an `organization_id`; the SQL scan must find all of them,
/// so a parser that silently matches nothing cannot pass.
const CREATED_BY_0066_0071: [&str; 6] = [
    "editing.data_branches",
    "gis_access.region_assignments",
    "gis_access.region_revisions",
    "gis_access.regions",
    "workspace.project_lineage",
    "workspace.project_publications",
];

fn allowlisted(table: &str) -> bool {
    NO_RLS_ALLOWLIST.iter().any(|(name, _)| *name == table)
}

fn sql_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../apps/api/migrations/sql")
}

/// Lower-cased up files 0066..=0071: quotes and `--` comment lines removed, whitespace
/// collapsed to single spaces, so `ALTER TABLE "a"."b"\n  ENABLE ...` becomes one pattern.
fn up_files() -> Vec<(String, String)> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(sql_dir()).expect("read migrations dir") {
        let name = entry
            .expect("dir entry")
            .file_name()
            .to_string_lossy()
            .into_owned();
        let number: u32 = name.get(..4).and_then(|n| n.parse().ok()).unwrap_or(0);
        if !(66..=71).contains(&number) || !name.ends_with(".up.sql") {
            continue;
        }
        let raw = std::fs::read_to_string(sql_dir().join(&name)).expect("read up file");
        let text = raw
            .lines()
            .filter(|line| !line.trim_start().starts_with("--"))
            .collect::<Vec<_>>()
            .join(" ")
            .replace('"', "")
            .to_lowercase();
        files.push((name, text.split_whitespace().collect::<Vec<_>>().join(" ")));
    }
    files.sort();
    assert_eq!(
        files.len(),
        6,
        "expected up files 0066..0071, got {files:?}"
    );
    files
}

/// `(schema.table, body)` for every CREATE TABLE in normalized SQL.
fn created_tables(sql: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = sql;
    while let Some(at) = rest.find("create table ") {
        let after = &rest[at + "create table ".len()..];
        let after = after.strip_prefix("if not exists ").unwrap_or(after);
        let name_end = after.find(['(', ' ']).expect("table name");
        let name = after[..name_end].to_owned();
        let open = after.find('(').expect("table body");
        let mut depth = 0usize;
        let mut close = open;
        for (i, byte) in after.bytes().enumerate().skip(open) {
            match byte {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        close = i;
                        break;
                    }
                }
                _ => {}
            }
        }
        assert!(close > open, "unbalanced CREATE TABLE {name}");
        out.push((name, after[open + 1..close].to_owned()));
        rest = &after[close..];
    }
    out
}

/// Statements (split on `;`) that start with `prefix`.
fn statements<'a>(sql: &'a str, prefix: &'a str) -> impl Iterator<Item = &'a str> {
    sql.split(';')
        .map(str::trim)
        .filter(move |s| s.starts_with(prefix))
}

/// Schema of the table in every `CREATE TABLE` / `ALTER TABLE` statement.
fn touched_schemas(sql: &str) -> BTreeSet<String> {
    let mut schemas = BTreeSet::new();
    for statement in statements(sql, "create table ").chain(statements(sql, "alter table ")) {
        let rest = statement
            .trim_start_matches("create table ")
            .trim_start_matches("alter table ")
            .trim_start_matches("if not exists ")
            .trim_start_matches("if exists ")
            .trim_start_matches("only ");
        let name = rest.split([' ', '(']).next().unwrap_or("");
        let (schema, _) = name.split_once('.').unwrap_or_else(|| {
            panic!("table `{name}` must be schema-qualified");
        });
        schemas.insert(schema.to_owned());
    }
    schemas
}

#[test]
fn up_files_enable_and_force_rls_on_every_org_table() {
    let files = up_files();
    let mut found = BTreeSet::new();
    let mut schemas = BTreeSet::new();
    for (file, sql) in &files {
        schemas.extend(touched_schemas(sql));
        for (table, body) in created_tables(sql) {
            if !body.contains("organization_id") {
                continue;
            }
            found.insert(table.clone());
            if allowlisted(&table) {
                continue;
            }
            for needle in ["enable", "force"] {
                let plain = format!("alter table {table} {needle} row level security");
                let only = format!("alter table only {table} {needle} row level security");
                assert!(
                    sql.contains(&plain) || sql.contains(&only),
                    "{file}: {table} is created with organization_id but never gets \
                     {} ROW LEVEL SECURITY in the same file",
                    needle.to_uppercase()
                );
            }
            let on = format!(" on {table} ");
            assert!(
                statements(sql, "create policy ").any(|s| s.contains(&on)),
                "{file}: {table} has no CREATE POLICY in the same file"
            );
        }
    }
    println!("0066-0071 org tables: {found:?}");
    let expected: BTreeSet<String> = CREATED_BY_0066_0071
        .iter()
        .map(|t| (*t).to_owned())
        .collect();
    assert_eq!(
        found, expected,
        "the SQL scan and CREATED_BY_0066_0071 must agree"
    );
    let known: BTreeSet<String> = SCHEMAS.iter().map(|s| (*s).to_owned()).collect();
    assert!(
        schemas.is_subset(&known),
        "0066-0071 touch schemas {schemas:?}, not all in SCHEMAS"
    );
    // Region history is append-only for the runtime role: SELECT and INSERT, nothing else.
    let region_revisions: Vec<&str> = files
        .iter()
        .flat_map(|(_, sql)| statements(sql, "grant "))
        .filter(|s| s.contains(" on gis_access.region_revisions "))
        .collect();
    assert_eq!(region_revisions.len(), 1, "{region_revisions:?}");
    let privileges: BTreeSet<&str> = region_revisions[0]
        .trim_start_matches("grant ")
        .split(" on ")
        .next()
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .collect();
    assert_eq!(privileges, BTreeSet::from(["insert", "select"]));
}

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and OVG085_TEST_MIGRATION_URL (disposable database)"]
async fn every_org_table_is_forced_rls_with_an_org_policy() {
    assert_eq!(std::env::var("OVG085_TEST_ISOLATED").as_deref(), Ok("1"));
    let url = std::env::var("OVG085_TEST_MIGRATION_URL").expect("disposable database URL");
    let set = RevisionSet::load_dir(&sql_dir()).expect("load revisions");
    let mut conn = PgConnection::connect(&url).await.expect("connect");
    // The scratch database name is the explicit confirmation for the downgrade below; the
    // environment string alone never relaxes the runner's guard.
    let name = database_name(&url).expect("database name");
    let policy = Policy::new(Some("test".into()), &url, Some(name)).expect("policy");
    let table = "ovg085_rls_inventory_version";
    run(
        &mut conn,
        &set,
        table,
        Direction::Up,
        &Target::Head,
        true,
        &policy,
    )
    .await
    .expect("upgrade to head");

    // Collect every failure first (no panic in between), then always leave the scratch
    // database empty again: the migration_runner / project_publish round trips expect that.
    let failures = inventory_failures(&mut conn).await;
    let down = run(
        &mut conn,
        &set,
        table,
        Direction::Down,
        &Target::Base,
        true,
        &policy,
    )
    .await;

    assert!(
        failures.is_empty(),
        "tenant isolation gaps:\n{}",
        failures.join("\n")
    );
    down.expect("downgrade back to base");
}

/// Every problem found in the migrated database; never panics, so the caller can clean up.
async fn inventory_failures(conn: &mut PgConnection) -> Vec<String> {
    let schemas: Vec<String> = SCHEMAS.iter().map(|s| (*s).to_owned()).collect();
    let rows: Vec<(String, String, bool, bool, i64, i64)> = match sqlx::query_as(
        "SELECT n.nspname::text, c.relname::text, c.relrowsecurity, c.relforcerowsecurity,
                (SELECT count(*) FROM pg_policies p
                  WHERE p.schemaname = n.nspname AND p.tablename = c.relname
                    AND (coalesce(p.qual, '') || ' ' || coalesce(p.with_check, ''))
                        LIKE '%organization_id%'),
                (SELECT count(*) FROM pg_policies p
                  WHERE p.schemaname = n.nspname AND p.tablename = c.relname
                    AND p.policyname = 'projects_staged_hidden')
           FROM pg_class c
           JOIN pg_namespace n ON n.oid = c.relnamespace
           JOIN pg_attribute a ON a.attrelid = c.oid AND a.attname = 'organization_id'
                              AND a.attnum > 0 AND NOT a.attisdropped
          WHERE c.relkind IN ('r', 'p') AND NOT c.relispartition AND n.nspname::text = ANY($1)
          ORDER BY 1, 2",
    )
    .bind(&schemas)
    .fetch_all(&mut *conn)
    .await
    {
        Ok(rows) => rows,
        Err(error) => return vec![format!("inventory query failed: {error}")],
    };

    let mut checked = Vec::new();
    let mut skipped = Vec::new();
    let mut failures = Vec::new();
    for (schema, table, rls, forced, org_policies, staged_policies) in &rows {
        let qualified = format!("{schema}.{table}");
        if allowlisted(&qualified) {
            skipped.push(qualified);
            continue;
        }
        let projects = qualified == "workspace.projects";
        if !rls || !forced {
            failures.push(format!(
                "{qualified}: relrowsecurity={rls} relforcerowsecurity={forced}"
            ));
        }
        if *org_policies == 0 && !(projects && *staged_policies > 0) {
            failures.push(format!("{qualified}: no policy references organization_id"));
        }
        if projects && *staged_policies == 0 {
            failures.push(format!("{qualified}: projects_staged_hidden is missing"));
        }
        checked.push(qualified);
    }
    println!("org-scoped tables checked: {checked:?}\nallowlisted (no RLS): {skipped:?}");
    for expected in CREATED_BY_0066_0071 {
        if !checked.iter().chain(&skipped).any(|t| t == expected) {
            failures.push(format!("{expected} not found in the migrated database"));
        }
    }

    // The runtime role may only read and append region history.
    let privileges: Result<Vec<(String, bool)>, _> = sqlx::query_as(
        "SELECT p, has_table_privilege('openvietgis_runtime', 'gis_access.region_revisions', p)
           FROM unnest(ARRAY['SELECT','INSERT','UPDATE','DELETE','TRUNCATE','REFERENCES','TRIGGER'])
                AS t(p)",
    )
    .fetch_all(&mut *conn)
    .await;
    match privileges {
        Ok(privileges) => {
            for (privilege, held) in privileges {
                let expected = matches!(privilege.as_str(), "SELECT" | "INSERT");
                if held != expected {
                    failures.push(format!(
                        "runtime role {privilege} on gis_access.region_revisions is {held}, expected {expected}"
                    ));
                }
            }
        }
        Err(error) => failures.push(format!("privilege query failed: {error}")),
    }
    failures
}
