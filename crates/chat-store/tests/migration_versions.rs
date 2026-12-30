//! Velo and the WhatsApp library keep their tables in one file, with one ledger
//! of migrations. A version both use looks as if it had run already.
mod common;
use common::*;

#[derive(diesel::QueryableByName)]
struct Version {
    #[diesel(sql_type = diesel::sql_types::Text)]
    version: String,
}

#[tokio::test]
async fn velo_and_the_library_share_no_migration_version() {
    // Only the library's have run when its store is open and Velo's is not.
    let store = SqliteStore::open("file:memdb_versions?mode=memory&cache=shared")
        .await
        .unwrap();
    let library: Vec<String> = store
        .shared()
        .run(|conn| {
            diesel::sql_query("SELECT version FROM __diesel_schema_migrations")
                .load::<Version>(conn)
                .map(|rows| rows.into_iter().map(|row| row.version).collect())
                .map_err(db_err)
        })
        .await
        .unwrap();
    assert!(library.len() > 10);
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/migrations");
    for entry in std::fs::read_dir(folder).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        let version: String = name.split('_').next().unwrap().replace('-', "");
        assert!(
            !library.contains(&version),
            "the library has a migration {version} too: give {name} another time"
        );
    }
}
