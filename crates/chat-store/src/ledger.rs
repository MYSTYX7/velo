//! Gives the library back two migration versions that Velo had taken.
//!
//! Velo's tables and the WhatsApp library's are in one file, and diesel keeps
//! one ledger of migrations for both. Velo up to 1.8.1 recorded two of its own
//! under versions the library then used as well. To diesel, the library's have
//! run already: their columns would never be made, and every start would fail.
//!
//! `store::adopt_renumbered` repairs an earlier case of this, but that one
//! hit Velo's migrations, which run after the file is open. These two are the
//! library's, which run while it opens. So this has to come before.

use diesel::prelude::*;
use diesel::sql_types::{BigInt, Text};

/// (the version both used, Velo's version now, what only Velo's makes).
const TAKEN: &[(&str, &str, &str)] = &[
    (
        "20261213000000",
        "20261212100000",
        "SELECT count(*) AS count FROM pragma_table_info('status_mutes') WHERE name = 'jid'",
    ),
    (
        "20261214000000",
        "20261214100000",
        "SELECT count(*) AS count FROM pragma_table_info('status_mutes') \
         WHERE name = 'decided_at_ms'",
    ),
];

#[derive(QueryableByName)]
struct Count {
    #[diesel(sql_type = BigInt)]
    count: i64,
}

/// Call this before the library opens the database at `path`. A file that is
/// not there yet, or was made by this version, is left as it is.
pub fn free_library_versions(path: &str) -> std::result::Result<(), String> {
    #[cfg(not(target_family = "wasm"))]
    if !std::path::Path::new(path).exists() {
        return Ok(());
    }
    let mut conn = SqliteConnection::establish(path).map_err(|error| error.to_string())?;
    free(&mut conn).map_err(|error| error.to_string())
}

fn free(conn: &mut SqliteConnection) -> QueryResult<()> {
    let count = |conn: &mut SqliteConnection, query: &str| {
        diesel::sql_query(query)
            .get_result::<Count>(conn)
            .map(|row| row.count)
    };
    diesel::sql_query("PRAGMA busy_timeout = 10000").execute(conn)?;
    if count(
        conn,
        "SELECT count(*) AS count FROM sqlite_master \
         WHERE type = 'table' AND name = '__diesel_schema_migrations'",
    )? == 0
    {
        return Ok(());
    }
    conn.immediate_transaction(|conn| {
        for (taken, ours, made) in TAKEN {
            let mut recorded = |version: &str| {
                diesel::sql_query(
                    "SELECT count(*) AS count FROM __diesel_schema_migrations WHERE version = ?",
                )
                .bind::<Text, _>(version)
                .get_result::<Count>(conn)
                .map(|row| row.count > 0)
            };
            if recorded(ours)? || !recorded(taken)? {
                continue;
            }
            if count(conn, made)? == 0 {
                // It is the library's own record, and Velo's has not run.
                continue;
            }
            diesel::sql_query(
                "UPDATE __diesel_schema_migrations SET version = ? WHERE version = ?",
            )
            .bind::<Text, _>(ours)
            .bind::<Text, _>(taken)
            .execute(conn)?;
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn versions(conn: &mut SqliteConnection) -> Vec<String> {
        #[derive(QueryableByName)]
        struct Row {
            #[diesel(sql_type = Text)]
            version: String,
        }
        diesel::sql_query("SELECT version FROM __diesel_schema_migrations ORDER BY version")
            .load::<Row>(conn)
            .unwrap()
            .into_iter()
            .map(|row| row.version)
            .collect()
    }

    fn database(columns: &str, versions: &[&str]) -> SqliteConnection {
        let mut conn = SqliteConnection::establish(":memory:").unwrap();
        diesel::sql_query("CREATE TABLE __diesel_schema_migrations (version TEXT PRIMARY KEY, run_on TEXT DEFAULT CURRENT_TIMESTAMP)")
            .execute(&mut conn)
            .unwrap();
        if !columns.is_empty() {
            diesel::sql_query(format!("CREATE TABLE status_mutes ({columns})"))
                .execute(&mut conn)
                .unwrap();
        }
        for version in versions {
            diesel::sql_query("INSERT INTO __diesel_schema_migrations (version) VALUES (?)")
                .bind::<Text, _>(version)
                .execute(&mut conn)
                .unwrap();
        }
        conn
    }

    #[test]
    fn versions_velo_took_are_given_back_once() {
        let mut conn = database("jid, decided_at_ms", &["20261213000000", "20261214000000"]);
        for _ in 0..2 {
            free(&mut conn).unwrap();
            assert_eq!(versions(&mut conn), ["20261212100000", "20261214100000"]);
        }
        // The library then records its own, which are not Velo's to move.
        diesel::sql_query("INSERT INTO __diesel_schema_migrations (version) VALUES ('20261213000000'), ('20261214000000')")
            .execute(&mut conn)
            .unwrap();
        free(&mut conn).unwrap();
        assert_eq!(versions(&mut conn).len(), 4);
    }

    #[test]
    fn a_database_without_velos_tables_is_left_alone() {
        let mut conn = database("", &["20261213000000", "20261214000000"]);
        free(&mut conn).unwrap();
        assert_eq!(versions(&mut conn), ["20261213000000", "20261214000000"]);
        // One that stopped between the two.
        let mut conn = database("jid", &["20261213000000"]);
        free(&mut conn).unwrap();
        assert_eq!(versions(&mut conn), ["20261212100000"]);
    }
}
