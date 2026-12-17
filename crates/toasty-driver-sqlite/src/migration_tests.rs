use crate::Connection;
use toasty_core::{driver::Connection as _, schema::db::Migration};

const SETUP: &str = "\
CREATE TABLE \"users\" (\"id\" INTEGER NOT NULL, \"name\" TEXT NOT NULL, PRIMARY KEY (\"id\"));
-- #[toasty::breakpoint]
CREATE TABLE \"posts\" (\"id\" INTEGER NOT NULL, \"user_id\" INTEGER NOT NULL REFERENCES \"users\" (\"id\") ON DELETE CASCADE, PRIMARY KEY (\"id\"));
-- #[toasty::breakpoint]
INSERT INTO \"users\" (\"id\", \"name\") VALUES (1, 'a'), (2, 'b');
-- #[toasty::breakpoint]
INSERT INTO \"posts\" (\"id\", \"user_id\") VALUES (10, 1), (11, 2);
";

/// The statements `toasty-sql` generates to make `users.name` nullable.
const REBUILD_USERS: &str = "\
PRAGMA foreign_keys = OFF;
-- #[toasty::breakpoint]
CREATE TABLE \"_toasty_new_users\" (\"id\" INTEGER NOT NULL, \"name\" TEXT, PRIMARY KEY (\"id\"));
-- #[toasty::breakpoint]
INSERT INTO \"_toasty_new_users\" (\"id\", \"name\") SELECT \"id\", \"name\" FROM \"users\";
-- #[toasty::breakpoint]
DROP TABLE \"users\";
-- #[toasty::breakpoint]
ALTER TABLE \"_toasty_new_users\" RENAME TO \"users\";
-- #[toasty::breakpoint]
PRAGMA foreign_keys = ON;
";

async fn connection_with_posts() -> Connection {
    let mut conn = Connection::in_memory();
    conn.connection
        .execute_batch("PRAGMA foreign_keys = ON")
        .unwrap();
    conn.apply_migration(1, "0001_setup.sql", &Migration::new_sql(SETUP.to_string()))
        .await
        .unwrap();
    conn
}

fn query_i64(conn: &Connection, sql: &str) -> i64 {
    conn.connection
        .query_row(sql, [], |row| row.get(0))
        .unwrap()
}

#[tokio::test]
async fn table_rebuild_keeps_rows_referencing_it() {
    let mut conn = connection_with_posts().await;

    conn.apply_migration(
        2,
        "0002_rebuild.sql",
        &Migration::new_sql(REBUILD_USERS.to_string()),
    )
    .await
    .unwrap();

    assert_eq!(query_i64(&conn, "SELECT count(*) FROM \"posts\""), 2);
    assert_eq!(query_i64(&conn, "PRAGMA foreign_keys"), 1);
}

#[tokio::test]
async fn migration_leaving_dangling_references_rolls_back() {
    let mut conn = connection_with_posts().await;
    let dangling = "\
DELETE FROM \"users\" WHERE \"id\" = 1;
-- #[toasty::breakpoint]
CREATE TABLE \"tags\" (\"id\" INTEGER NOT NULL, PRIMARY KEY (\"id\"));
";

    conn.apply_migration(
        2,
        "0002_dangling.sql",
        &Migration::new_sql(dangling.to_string()),
    )
    .await
    .unwrap_err();

    assert_eq!(query_i64(&conn, "SELECT count(*) FROM \"users\""), 2);
    assert_eq!(query_i64(&conn, "SELECT count(*) FROM \"posts\""), 2);
    assert_eq!(
        query_i64(
            &conn,
            "SELECT count(*) FROM sqlite_schema WHERE name = 'tags'"
        ),
        0
    );
    assert_eq!(conn.applied_migrations().await.unwrap().len(), 1);
    assert_eq!(query_i64(&conn, "PRAGMA foreign_keys"), 1);
}
