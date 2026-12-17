//! `IF EXISTS` on `DROP INDEX` and `DROP COLUMN` is not standard SQL, and
//! each dialect accepts it in a different place or not at all.

use toasty_core::{
    schema::db::{
        Column, ColumnId, Index, IndexColumn, IndexId, IndexOp, IndexScope, PrimaryKey, Schema,
        Table, TableId, Type,
    },
    stmt as core_stmt,
};
use toasty_sql::{Serializer, Statement};

fn users_schema() -> Schema {
    let column = |index: usize, name: &str| Column {
        id: ColumnId {
            table: TableId(0),
            index,
        },
        name: name.to_string(),
        comment: None,
        ty: core_stmt::Type::String,
        storage_ty: Type::Text,
        nullable: false,
        primary_key: index == 0,
        auto_increment: false,
        versionable: false,
    };

    Schema {
        tables: vec![Table {
            id: TableId(0),
            name: "users".to_string(),
            comment: None,
            columns: vec![column(0, "id"), column(1, "email")],
            primary_key: PrimaryKey {
                columns: vec![ColumnId {
                    table: TableId(0),
                    index: 0,
                }],
                index: IndexId {
                    table: TableId(0),
                    index: 0,
                },
            },
            indices: vec![Index {
                id: IndexId {
                    table: TableId(0),
                    index: 1,
                },
                name: "idx_users_email".to_string(),
                on: TableId(0),
                columns: vec![IndexColumn {
                    column: ColumnId {
                        table: TableId(0),
                        index: 1,
                    },
                    op: IndexOp::Eq,
                    scope: IndexScope::Local,
                }],
                unique: false,
                primary_key: false,
            }],
        }],
    }
}

fn drop_index_if_exists(schema: &Schema) -> Statement {
    Statement::drop_index_if_exists(&schema.tables[0].indices[0])
}

#[test]
fn drop_index_if_exists_per_dialect() {
    let schema = users_schema();
    let stmt = drop_index_if_exists(&schema);

    assert_eq!(
        Serializer::sqlite(&schema).serialize(&stmt),
        "DROP INDEX IF EXISTS \"idx_users_email\";"
    );
    assert_eq!(
        Serializer::postgresql(&schema).serialize(&stmt),
        "DROP INDEX IF EXISTS \"idx_users_email\";"
    );
    assert_eq!(
        Serializer::mariadb(&schema).serialize(&stmt),
        "DROP INDEX IF EXISTS `idx_users_email` ON `users`;"
    );
}

#[test]
#[should_panic(expected = "MySQL does not support DROP INDEX IF EXISTS")]
fn drop_index_if_exists_mysql() {
    let schema = users_schema();
    Serializer::mysql(&schema).serialize(&drop_index_if_exists(&schema));
}

fn drop_column_if_exists(schema: &Schema) -> Statement {
    Statement::drop_column_if_exists(&schema.tables[0].columns[1])
}

#[test]
fn drop_column_if_exists_per_dialect() {
    let schema = users_schema();
    let stmt = drop_column_if_exists(&schema);

    assert_eq!(
        Serializer::postgresql(&schema).serialize(&stmt),
        "ALTER TABLE \"users\" DROP COLUMN IF EXISTS \"email\";"
    );
    assert_eq!(
        Serializer::mariadb(&schema).serialize(&stmt),
        "ALTER TABLE `users` DROP COLUMN IF EXISTS `email`;"
    );
}

#[test]
#[should_panic(expected = "SQLite does not support DROP COLUMN IF EXISTS")]
fn drop_column_if_exists_sqlite() {
    let schema = users_schema();
    Serializer::sqlite(&schema).serialize(&drop_column_if_exists(&schema));
}

#[test]
#[should_panic(expected = "MySQL does not support DROP COLUMN IF EXISTS")]
fn drop_column_if_exists_mysql() {
    let schema = users_schema();
    Serializer::mysql(&schema).serialize(&drop_column_if_exists(&schema));
}
