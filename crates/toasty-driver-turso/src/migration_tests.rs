use crate::{AnyConn, Connection};
use toasty_core::{
    driver::{Connection as _, QueryLogConfig},
    schema::db::Migration,
};
use turso::{Builder, Value as TursoValue};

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

async fn connection() -> Connection {
    let db = Builder::new_local(":memory:").build().await.unwrap();
    Connection {
        conn: AnyConn::Embedded(db.connect().unwrap()),
        default_begin_sql: "BEGIN",
        query_log: QueryLogConfig::default(),
    }
}

async fn query_i64(conn: &Connection, sql: &str) -> i64 {
    let mut rows = conn.conn.query(sql, vec![]).await.unwrap();
    let row = rows.next().await.unwrap().unwrap();
    match row.get_value(0).unwrap() {
        TursoValue::Integer(value) => value,
        value => panic!("expected an integer; value={value:?}"),
    }
}

#[tokio::test]
async fn table_rebuild_restores_foreign_key_enforcement() {
    for enforced in [false, true] {
        let mut conn = connection().await;
        let value = if enforced { "ON" } else { "OFF" };
        conn.conn
            .pragma_update("foreign_keys", value)
            .await
            .unwrap();
        conn.apply_migration(1, "0001_setup.sql", &Migration::new_sql(SETUP.to_string()))
            .await
            .unwrap();

        conn.apply_migration(
            2,
            "0002_rebuild.sql",
            &Migration::new_sql(REBUILD_USERS.to_string()),
        )
        .await
        .unwrap();

        assert_eq!(query_i64(&conn, "SELECT count(*) FROM \"posts\"").await, 2);
        assert_eq!(
            query_i64(&conn, "PRAGMA foreign_keys").await,
            i64::from(enforced)
        );
    }
}
