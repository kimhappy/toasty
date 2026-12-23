use toasty_core::{
    driver::Capability,
    schema::{
        db::{
            Column, ColumnId, EnumVariant, Index, IndexColumn, IndexId, IndexOp, IndexScope,
            PrimaryKey, Schema, Table, TableId, Type, TypeEnum,
        },
        diff,
    },
    stmt as core_stmt,
};
use toasty_sql::{Serializer, migration::MigrationStatement};

fn make_column(table_id: usize, index: usize, name: &str, storage_ty: Type) -> Column {
    Column {
        id: ColumnId {
            table: TableId(table_id),
            index,
        },
        name: name.to_string(),
        comment: None,
        ty: core_stmt::Type::String,
        storage_ty,
        nullable: false,
        primary_key: index == 0,
        auto_increment: false,
        versionable: false,
    }
}

fn make_table(id: usize, name: &str, columns: Vec<Column>) -> Table {
    let pk_columns: Vec<ColumnId> = columns
        .iter()
        .filter(|c| c.primary_key)
        .map(|c| c.id)
        .collect();

    Table {
        id: TableId(id),
        name: name.to_string(),
        comment: None,
        columns,
        primary_key: PrimaryKey {
            columns: pk_columns,
            index: IndexId {
                table: TableId(id),
                index: 0,
            },
        },
        indices: vec![],
    }
}

fn serialize_migration(stmts: &[MigrationStatement<'_>], flavor: &str) -> Vec<String> {
    stmts
        .iter()
        .map(|ms| {
            let serializer = match flavor {
                "sqlite" => Serializer::sqlite(ms.schema()),
                "postgresql" => Serializer::postgresql(ms.schema()),
                "mysql" => Serializer::mysql(ms.schema()),
                _ => panic!("unknown flavor: {flavor}"),
            };
            serializer.serialize(ms.statement())
        })
        .collect()
}

// ---------------------------------------------------------------------------
// PostgreSQL: each property change is a separate statement
// ---------------------------------------------------------------------------

#[test]
fn alter_column_rename_postgresql() {
    let from = Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "name", Type::Text),
            ],
        )],
    };

    let mut renamed = make_column(0, 1, "full_name", Type::Text);
    renamed.primary_key = false;

    let to = Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![make_column(0, 0, "id", Type::Integer(8)), renamed],
        )],
    };

    let mut hints = diff::RenameHints::new();
    hints.add_column_hint(
        ColumnId {
            table: TableId(0),
            index: 1,
        },
        ColumnId {
            table: TableId(0),
            index: 1,
        },
    );

    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);
    let sql = serialize_migration(&stmts, "postgresql");

    assert_eq!(
        sql,
        vec!["ALTER TABLE \"users\" RENAME COLUMN \"name\" TO \"full_name\";",]
    );
}

#[test]
fn alter_column_rename_with_table_rename_postgresql() {
    let from = Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "name", Type::Text),
            ],
        )],
    };

    let mut renamed = make_column(0, 1, "full_name", Type::Text);
    renamed.primary_key = false;

    let to = Schema {
        tables: vec![make_table(
            0,
            "accounts",
            vec![make_column(0, 0, "id", Type::Integer(8)), renamed],
        )],
    };

    let mut hints = diff::RenameHints::new();
    hints.add_table_hint(TableId(0), TableId(0));
    hints.add_column_hint(
        ColumnId {
            table: TableId(0),
            index: 1,
        },
        ColumnId {
            table: TableId(0),
            index: 1,
        },
    );

    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);
    let sql = serialize_migration(&stmts, "postgresql");

    assert_eq!(
        sql,
        vec![
            "ALTER TABLE \"users\" RENAME TO \"accounts\";",
            "ALTER TABLE \"accounts\" RENAME COLUMN \"name\" TO \"full_name\";",
        ]
    );
}

#[test]
fn alter_column_set_not_null_postgresql() {
    let mut email = make_column(0, 1, "email", Type::Text);
    email.nullable = true;

    let from = Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![make_column(0, 0, "id", Type::Integer(8)), email],
        )],
    };
    let to = Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "email", Type::Text),
            ],
        )],
    };

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);
    let sql = serialize_migration(&stmts, "postgresql");

    assert_eq!(
        sql,
        vec!["ALTER TABLE \"users\" ALTER COLUMN \"email\" SET NOT NULL;",]
    );
}

#[test]
fn alter_column_drop_not_null_postgresql() {
    let from = Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "email", Type::Text),
            ],
        )],
    };

    let mut email = make_column(0, 1, "email", Type::Text);
    email.nullable = true;

    let to = Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![make_column(0, 0, "id", Type::Integer(8)), email],
        )],
    };

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);
    let sql = serialize_migration(&stmts, "postgresql");

    assert_eq!(
        sql,
        vec!["ALTER TABLE \"users\" ALTER COLUMN \"email\" DROP NOT NULL;",]
    );
}

#[test]
fn alter_column_change_type_postgresql() {
    let from = Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "value", Type::Integer(4)),
            ],
        )],
    };
    let to = Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "value", Type::Text),
            ],
        )],
    };

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);
    let sql = serialize_migration(&stmts, "postgresql");

    assert_eq!(
        sql,
        vec!["ALTER TABLE \"users\" ALTER COLUMN \"value\" TYPE TEXT;",]
    );
}

#[test]
fn alter_column_multiple_changes_postgresql() {
    // Change type AND nullability → two separate statements
    let mut value = make_column(0, 1, "value", Type::Integer(4));
    value.nullable = true;

    let from = Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![make_column(0, 0, "id", Type::Integer(8)), value],
        )],
    };
    let to = Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "value", Type::Text),
            ],
        )],
    };

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);
    let sql = serialize_migration(&stmts, "postgresql");

    assert_eq!(
        sql,
        vec![
            "ALTER TABLE \"users\" ALTER COLUMN \"value\" TYPE TEXT;",
            "ALTER TABLE \"users\" ALTER COLUMN \"value\" SET NOT NULL;",
        ]
    );
}

#[test]
fn alter_column_rename_and_change_type_postgresql() {
    // Column renamed is_admin → user_type AND type changed Boolean → Text
    // The type change must reference the column by its OLD name; the rename
    // therefore has to come last. (See issue #755.)
    let from = Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "is_admin", Type::Boolean),
            ],
        )],
    };

    let mut renamed = make_column(0, 1, "user_type", Type::Text);
    renamed.primary_key = false;

    let to = Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![make_column(0, 0, "id", Type::Integer(8)), renamed],
        )],
    };

    let mut hints = diff::RenameHints::new();
    hints.add_column_hint(
        ColumnId {
            table: TableId(0),
            index: 1,
        },
        ColumnId {
            table: TableId(0),
            index: 1,
        },
    );

    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);
    let sql = serialize_migration(&stmts, "postgresql");

    assert_eq!(
        sql,
        vec![
            "ALTER TABLE \"users\" ALTER COLUMN \"is_admin\" TYPE TEXT;",
            "ALTER TABLE \"users\" RENAME COLUMN \"is_admin\" TO \"user_type\";",
        ]
    );
}

#[test]
fn alter_column_rename_and_drop_not_null_postgresql() {
    // Column renamed name → full_name AND nullability changed NOT NULL → NULL.
    // Both changes must reference the OLD column name, so the rename comes
    // last.
    let from = Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "name", Type::Text),
            ],
        )],
    };

    let mut renamed = make_column(0, 1, "full_name", Type::Text);
    renamed.primary_key = false;
    renamed.nullable = true;

    let to = Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![make_column(0, 0, "id", Type::Integer(8)), renamed],
        )],
    };

    let mut hints = diff::RenameHints::new();
    hints.add_column_hint(
        ColumnId {
            table: TableId(0),
            index: 1,
        },
        ColumnId {
            table: TableId(0),
            index: 1,
        },
    );

    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);
    let sql = serialize_migration(&stmts, "postgresql");

    assert_eq!(
        sql,
        vec![
            "ALTER TABLE \"users\" ALTER COLUMN \"name\" DROP NOT NULL;",
            "ALTER TABLE \"users\" RENAME COLUMN \"name\" TO \"full_name\";",
        ]
    );
}

#[test]
fn alter_column_multiple_changes_with_table_rename_postgresql() {
    let mut value = make_column(0, 1, "value", Type::Integer(4));
    value.nullable = true;

    let from = Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![make_column(0, 0, "id", Type::Integer(8)), value],
        )],
    };
    let to = Schema {
        tables: vec![make_table(
            0,
            "accounts",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "value", Type::Text),
            ],
        )],
    };

    let mut hints = diff::RenameHints::new();
    hints.add_table_hint(TableId(0), TableId(0));

    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);
    let sql = serialize_migration(&stmts, "postgresql");

    assert_eq!(
        sql,
        vec![
            "ALTER TABLE \"users\" RENAME TO \"accounts\";",
            "ALTER TABLE \"accounts\" ALTER COLUMN \"value\" TYPE TEXT;",
            "ALTER TABLE \"accounts\" ALTER COLUMN \"value\" SET NOT NULL;",
        ]
    );
}

fn change_type_postgresql(previous: Type, next: Type) -> Vec<String> {
    let schema = |ty| Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "value", ty),
            ],
        )],
    };
    let from = schema(previous);
    let to = schema(next);

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);
    serialize_migration(&stmts, "postgresql")
}

#[test]
fn alter_column_scalar_to_wider_array_postgresql() {
    assert_eq!(
        change_type_postgresql(Type::Integer(4), Type::List(Box::new(Type::Integer(8)))),
        ["ALTER TABLE \"users\" ALTER COLUMN \"value\" TYPE BIGINT[] USING ARRAY[\"value\"];"]
    );
}

#[test]
fn alter_column_text_to_enum_array_postgresql() {
    let status = TypeEnum {
        name: Some("status".to_string()),
        variants: vec![EnumVariant {
            name: "a".to_string(),
        }],
    };

    assert_eq!(
        change_type_postgresql(Type::Text, Type::List(Box::new(Type::Enum(status)))),
        [
            "CREATE TYPE \"status\" AS ENUM ('a');",
            "ALTER TABLE \"users\" ALTER COLUMN \"value\" TYPE \"status\"[] USING ARRAY[\"value\"::TEXT::\"status\"];"
        ]
    );
}

#[test]
fn alter_column_text_to_integer_postgresql() {
    assert_eq!(
        change_type_postgresql(Type::Text, Type::Integer(8)),
        ["ALTER TABLE \"users\" ALTER COLUMN \"value\" TYPE BIGINT USING \"value\"::BIGINT;"]
    );
}

#[test]
fn alter_column_text_array_to_integer_array_postgresql() {
    assert_eq!(
        change_type_postgresql(
            Type::List(Box::new(Type::Text)),
            Type::List(Box::new(Type::Integer(8)))
        ),
        ["ALTER TABLE \"users\" ALTER COLUMN \"value\" TYPE BIGINT[] USING \"value\"::BIGINT[];"]
    );
}

#[test]
fn alter_column_enum_to_integer_postgresql() {
    let status = TypeEnum {
        name: Some("status".to_string()),
        variants: vec![EnumVariant {
            name: "1".to_string(),
        }],
    };

    assert_eq!(
        change_type_postgresql(Type::Enum(status), Type::Integer(4)),
        [
            "ALTER TABLE \"users\" ALTER COLUMN \"value\" TYPE INTEGER USING \"value\"::TEXT::INTEGER;",
            "DROP TYPE \"status\";",
        ]
    );
}

#[test]
fn alter_column_boolean_to_integer_postgresql() {
    assert_eq!(
        change_type_postgresql(Type::Boolean, Type::Integer(4)),
        ["ALTER TABLE \"users\" ALTER COLUMN \"value\" TYPE INTEGER USING \"value\"::INTEGER;"]
    );
}

#[test]
fn alter_column_boolean_and_bigint_cast_through_integer_postgresql() {
    assert_eq!(
        change_type_postgresql(Type::Boolean, Type::Integer(8)),
        [
            "ALTER TABLE \"users\" ALTER COLUMN \"value\" TYPE BIGINT USING \"value\"::INTEGER::BIGINT;"
        ]
    );
    assert_eq!(
        change_type_postgresql(Type::Integer(8), Type::Boolean),
        [
            "ALTER TABLE \"users\" ALTER COLUMN \"value\" TYPE BOOLEAN USING \"value\"::INTEGER::BOOLEAN;"
        ]
    );
}

#[test]
fn alter_column_assignment_casts_need_no_using_postgresql() {
    for (previous, next) in [
        (Type::Integer(4), Type::Text),
        (Type::Text, Type::VarChar(10)),
        (Type::Integer(8), Type::Integer(4)),
        (Type::Float(8), Type::Integer(8)),
        (Type::Jsonb, Type::Json),
        (Type::Date, Type::Timestamp(6)),
        (
            Type::List(Box::new(Type::Integer(4))),
            Type::List(Box::new(Type::Integer(8))),
        ),
    ] {
        let sql = change_type_postgresql(previous, next);
        assert!(!sql[0].contains("USING"), "got: {sql:?}");
    }
}

// ---------------------------------------------------------------------------
// MySQL: all property changes in a single CHANGE COLUMN statement
// ---------------------------------------------------------------------------

#[test]
fn alter_column_rename_mysql() {
    let from = Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "name", Type::Text),
            ],
        )],
    };

    let mut renamed = make_column(0, 1, "full_name", Type::Text);
    renamed.primary_key = false;

    let to = Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![make_column(0, 0, "id", Type::Integer(8)), renamed],
        )],
    };

    let mut hints = diff::RenameHints::new();
    hints.add_column_hint(
        ColumnId {
            table: TableId(0),
            index: 1,
        },
        ColumnId {
            table: TableId(0),
            index: 1,
        },
    );

    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::MYSQL);
    let sql = serialize_migration(&stmts, "mysql");

    assert_eq!(
        sql,
        vec!["ALTER TABLE `users` CHANGE COLUMN `name` `full_name` TEXT NOT NULL;",]
    );
}

#[test]
fn alter_column_multiple_changes_mysql() {
    let mut value = make_column(0, 1, "value", Type::Integer(4));
    value.nullable = true;

    let from = Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![make_column(0, 0, "id", Type::Integer(8)), value],
        )],
    };
    let to = Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "value", Type::Text),
            ],
        )],
    };

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::MYSQL);
    let sql = serialize_migration(&stmts, "mysql");

    assert_eq!(
        sql,
        vec!["ALTER TABLE `users` CHANGE COLUMN `value` `value` TEXT NOT NULL;",]
    );
}

#[test]
fn alter_column_multiple_changes_with_table_rename_mysql() {
    let mut value = make_column(0, 1, "value", Type::Integer(4));
    value.nullable = true;

    let from = Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![make_column(0, 0, "id", Type::Integer(8)), value],
        )],
    };
    let to = Schema {
        tables: vec![make_table(
            0,
            "accounts",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "value", Type::Text),
            ],
        )],
    };

    let mut hints = diff::RenameHints::new();
    hints.add_table_hint(TableId(0), TableId(0));

    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::MYSQL);
    let sql = serialize_migration(&stmts, "mysql");

    assert_eq!(
        sql,
        vec![
            "ALTER TABLE `users` RENAME TO `accounts`;",
            "ALTER TABLE `accounts` CHANGE COLUMN `value` `value` TEXT NOT NULL;",
        ]
    );
}

// ---------------------------------------------------------------------------
// SQLite: rename-only works with ALTER TABLE RENAME COLUMN
// ---------------------------------------------------------------------------

#[test]
fn alter_column_rename_only_sqlite() {
    let from = Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "name", Type::Text),
            ],
        )],
    };

    let mut renamed = make_column(0, 1, "full_name", Type::Text);
    renamed.primary_key = false;

    let to = Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![make_column(0, 0, "id", Type::Integer(8)), renamed],
        )],
    };

    let mut hints = diff::RenameHints::new();
    hints.add_column_hint(
        ColumnId {
            table: TableId(0),
            index: 1,
        },
        ColumnId {
            table: TableId(0),
            index: 1,
        },
    );

    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::SQLITE);
    let sql = serialize_migration(&stmts, "sqlite");

    assert_eq!(
        sql,
        vec!["ALTER TABLE \"users\" RENAME COLUMN \"name\" TO \"full_name\";",]
    );
}

// ---------------------------------------------------------------------------
// SQLite: non-rename changes require table recreation
// ---------------------------------------------------------------------------

#[test]
fn rebuild_table_at_a_new_position_sqlite() {
    // `accounts` takes the position `users` had, past the end of the previous
    // schema.
    let users = |table_id, email_nullable| {
        let mut email = make_column(table_id, 1, "email", Type::Text);
        email.nullable = email_nullable;
        let id = make_column(table_id, 0, "id", Type::Integer(8));
        make_table(table_id, "users", vec![id, email])
    };
    let accounts = make_table(
        0,
        "accounts",
        vec![make_column(0, 0, "id", Type::Integer(8))],
    );

    let from = Schema {
        tables: vec![users(0, true)],
    };
    let to = Schema {
        tables: vec![accounts, users(1, false)],
    };

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::SQLITE);
    let sql = serialize_migration(&stmts, "sqlite");

    assert_eq!(
        sql,
        vec![
            "PRAGMA foreign_keys = OFF;",
            "CREATE TABLE \"_toasty_new_users\" (\n    \"id\" INTEGER NOT NULL,\n    \"email\" TEXT NOT NULL,\n    PRIMARY KEY (\"id\")\n);",
            "INSERT INTO \"_toasty_new_users\" (\"id\", \"email\") SELECT \"id\", \"email\" FROM \"users\";",
            "DROP TABLE \"users\";",
            "ALTER TABLE \"_toasty_new_users\" RENAME TO \"users\";",
            "PRAGMA foreign_keys = ON;",
            "CREATE TABLE \"accounts\" (\n    \"id\" INTEGER NOT NULL,\n    PRIMARY KEY (\"id\")\n);",
        ]
    );
}

#[test]
fn alter_column_change_nullability_sqlite() {
    // email: nullable → not null requires table recreation
    let mut email = make_column(0, 1, "email", Type::Text);
    email.nullable = true;

    let from = Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![make_column(0, 0, "id", Type::Integer(8)), email],
        )],
    };
    let to = Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "email", Type::Text),
            ],
        )],
    };

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::SQLITE);
    let sql = serialize_migration(&stmts, "sqlite");

    assert_eq!(
        sql,
        vec![
            "PRAGMA foreign_keys = OFF;",
            "CREATE TABLE \"_toasty_new_users\" (\n    \"id\" INTEGER NOT NULL,\n    \"email\" TEXT NOT NULL,\n    PRIMARY KEY (\"id\")\n);",
            "INSERT INTO \"_toasty_new_users\" (\"id\", \"email\") SELECT \"id\", \"email\" FROM \"users\";",
            "DROP TABLE \"users\";",
            "ALTER TABLE \"_toasty_new_users\" RENAME TO \"users\";",
            "PRAGMA foreign_keys = ON;",
        ]
    );
}

#[test]
fn alter_column_change_type_sqlite() {
    // value: Integer(4) → Text requires table recreation
    let from = Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "value", Type::Integer(4)),
            ],
        )],
    };
    let to = Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "value", Type::Text),
            ],
        )],
    };

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::SQLITE);
    let sql = serialize_migration(&stmts, "sqlite");

    assert_eq!(
        sql,
        vec![
            "PRAGMA foreign_keys = OFF;",
            "CREATE TABLE \"_toasty_new_users\" (\n    \"id\" INTEGER NOT NULL,\n    \"value\" TEXT NOT NULL,\n    PRIMARY KEY (\"id\")\n);",
            "INSERT INTO \"_toasty_new_users\" (\"id\", \"value\") SELECT \"id\", \"value\" FROM \"users\";",
            "DROP TABLE \"users\";",
            "ALTER TABLE \"_toasty_new_users\" RENAME TO \"users\";",
            "PRAGMA foreign_keys = ON;",
        ]
    );
}

#[test]
fn alter_column_change_nullability_with_table_rename_sqlite() {
    // Table renamed users → accounts AND email: nullable → not null
    let mut email = make_column(0, 1, "email", Type::Text);
    email.nullable = true;

    let from = Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![make_column(0, 0, "id", Type::Integer(8)), email],
        )],
    };
    let to = Schema {
        tables: vec![make_table(
            0,
            "accounts",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "email", Type::Text),
            ],
        )],
    };

    let mut hints = diff::RenameHints::new();
    hints.add_table_hint(TableId(0), TableId(0));

    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::SQLITE);
    let sql = serialize_migration(&stmts, "sqlite");

    // The table rename happens first, then recreation uses the new name
    assert_eq!(
        sql,
        vec![
            "ALTER TABLE \"users\" RENAME TO \"accounts\";",
            "PRAGMA foreign_keys = OFF;",
            "CREATE TABLE \"_toasty_new_accounts\" (\n    \"id\" INTEGER NOT NULL,\n    \"email\" TEXT NOT NULL,\n    PRIMARY KEY (\"id\")\n);",
            "INSERT INTO \"_toasty_new_accounts\" (\"id\", \"email\") SELECT \"id\", \"email\" FROM \"accounts\";",
            "DROP TABLE \"accounts\";",
            "ALTER TABLE \"_toasty_new_accounts\" RENAME TO \"accounts\";",
            "PRAGMA foreign_keys = ON;",
        ]
    );
}

#[test]
fn alter_column_rename_and_change_type_sqlite() {
    // Column renamed name → full_name AND type change Integer → Text
    // Both changes together require table recreation
    let from = Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "name", Type::Integer(4)),
            ],
        )],
    };

    let mut full_name = make_column(0, 1, "full_name", Type::Text);
    full_name.primary_key = false;

    let to = Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![make_column(0, 0, "id", Type::Integer(8)), full_name],
        )],
    };

    let mut hints = diff::RenameHints::new();
    hints.add_column_hint(
        ColumnId {
            table: TableId(0),
            index: 1,
        },
        ColumnId {
            table: TableId(0),
            index: 1,
        },
    );

    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::SQLITE);
    let sql = serialize_migration(&stmts, "sqlite");

    // Column rename + type change → table recreation with new column name
    assert_eq!(
        sql,
        vec![
            "PRAGMA foreign_keys = OFF;",
            "CREATE TABLE \"_toasty_new_users\" (\n    \"id\" INTEGER NOT NULL,\n    \"full_name\" TEXT NOT NULL,\n    PRIMARY KEY (\"id\")\n);",
            "INSERT INTO \"_toasty_new_users\" (\"id\", \"full_name\") SELECT \"id\", \"name\" FROM \"users\";",
            "DROP TABLE \"users\";",
            "ALTER TABLE \"_toasty_new_users\" RENAME TO \"users\";",
            "PRAGMA foreign_keys = ON;",
        ]
    );
}

fn make_index(table_id: usize, index: usize, name: &str, column: usize) -> Index {
    Index {
        id: IndexId {
            table: TableId(table_id),
            index,
        },
        name: name.to_string(),
        on: TableId(table_id),
        columns: vec![IndexColumn {
            column: ColumnId {
                table: TableId(table_id),
                index: column,
            },
            op: IndexOp::Eq,
            scope: IndexScope::Local,
        }],
        unique: false,
        primary_key: false,
    }
}

#[test]
fn alter_column_change_type_sqlite_recreates_unchanged_indices() {
    // Recreating the table drops its indices, so the unchanged index on
    // `email` must be created again on the new table.
    let mut from_table = make_table(
        0,
        "users",
        vec![
            make_column(0, 0, "id", Type::Integer(8)),
            make_column(0, 1, "value", Type::Integer(4)),
            make_column(0, 2, "email", Type::Text),
        ],
    );
    from_table.indices = vec![make_index(0, 0, "idx_users_email", 2)];
    let mut to_table = make_table(
        0,
        "users",
        vec![
            make_column(0, 0, "id", Type::Integer(8)),
            make_column(0, 1, "value", Type::Text),
            make_column(0, 2, "email", Type::Text),
        ],
    );
    to_table.indices = vec![make_index(0, 0, "idx_users_email", 2)];

    let from = Schema {
        tables: vec![from_table],
    };
    let to = Schema {
        tables: vec![to_table],
    };

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::SQLITE);
    let sql = serialize_migration(&stmts, "sqlite");

    assert_eq!(
        sql,
        vec![
            "PRAGMA foreign_keys = OFF;",
            "CREATE TABLE \"_toasty_new_users\" (\n    \"id\" INTEGER NOT NULL,\n    \"value\" TEXT NOT NULL,\n    \"email\" TEXT NOT NULL,\n    PRIMARY KEY (\"id\")\n);",
            "INSERT INTO \"_toasty_new_users\" (\"id\", \"value\", \"email\") SELECT \"id\", \"value\", \"email\" FROM \"users\";",
            "DROP TABLE \"users\";",
            "ALTER TABLE \"_toasty_new_users\" RENAME TO \"users\";",
            "PRAGMA foreign_keys = ON;",
            "CREATE INDEX \"idx_users_email\" ON \"users\" (\"email\");",
        ]
    );
}

#[test]
fn alter_column_change_type_sqlite_skips_dropped_indices() {
    // An index dropped in the same migration is not created again on the
    // recreated table; the one kept is.
    let mut from_table = make_table(
        0,
        "users",
        vec![
            make_column(0, 0, "id", Type::Integer(8)),
            make_column(0, 1, "value", Type::Integer(4)),
            make_column(0, 2, "email", Type::Text),
        ],
    );
    from_table.indices = vec![
        make_index(0, 0, "idx_users_value", 1),
        make_index(0, 1, "idx_users_email", 2),
    ];
    let mut to_table = make_table(
        0,
        "users",
        vec![
            make_column(0, 0, "id", Type::Integer(8)),
            make_column(0, 1, "value", Type::Text),
            make_column(0, 2, "email", Type::Text),
        ],
    );
    to_table.indices = vec![make_index(0, 0, "idx_users_email", 2)];

    let from = Schema {
        tables: vec![from_table],
    };
    let to = Schema {
        tables: vec![to_table],
    };

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::SQLITE);
    let sql = serialize_migration(&stmts, "sqlite");

    let creates: Vec<&String> = sql
        .iter()
        .filter(|stmt| stmt.starts_with("CREATE INDEX"))
        .collect();
    assert_eq!(
        creates,
        vec!["CREATE INDEX \"idx_users_email\" ON \"users\" (\"email\");"]
    );
    assert!(
        sql.iter().any(|stmt| stmt.starts_with("DROP TABLE")),
        "expected a table recreation, got: {sql:#?}"
    );
}

#[test]
fn change_primary_key_sqlite_recreates_table() {
    // SQLite cannot alter a primary key in place, so adding `email` to the
    // key rebuilds the table with the new key.
    let from = Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "email", Type::Text),
            ],
        )],
    };
    let mut email = make_column(0, 1, "email", Type::Text);
    email.primary_key = true;
    let to = Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![make_column(0, 0, "id", Type::Integer(8)), email],
        )],
    };

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::SQLITE);
    let sql = serialize_migration(&stmts, "sqlite");

    assert_eq!(
        sql,
        vec![
            "PRAGMA foreign_keys = OFF;",
            "CREATE TABLE \"_toasty_new_users\" (\n    \"id\" INTEGER NOT NULL,\n    \"email\" TEXT NOT NULL,\n    PRIMARY KEY (\"id\", \"email\")\n);",
            "INSERT INTO \"_toasty_new_users\" (\"id\", \"email\") SELECT \"id\", \"email\" FROM \"users\";",
            "DROP TABLE \"users\";",
            "ALTER TABLE \"_toasty_new_users\" RENAME TO \"users\";",
            "PRAGMA foreign_keys = ON;",
        ]
    );
}

#[test]
fn rename_primary_key_column_sqlite_keeps_table() {
    // Renaming a key column keeps the same key, so no rebuild is needed.
    let from = Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "email", Type::Text),
            ],
        )],
    };
    let to = Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![
                make_column(0, 0, "user_id", Type::Integer(8)),
                make_column(0, 1, "email", Type::Text),
            ],
        )],
    };

    let mut hints = diff::RenameHints::new();
    hints.add_column_hint(from.tables[0].columns[0].id, to.tables[0].columns[0].id);
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::SQLITE);
    let sql = serialize_migration(&stmts, "sqlite");

    assert_eq!(
        sql,
        vec!["ALTER TABLE \"users\" RENAME COLUMN \"id\" TO \"user_id\";"]
    );
}

/// `users (id, email)` keyed by `id`, with a unique index on `email` named the
/// way the schema builder names it.
fn users_keyed_by_id() -> Schema {
    let mut users = make_table(
        0,
        "users",
        vec![
            make_column(0, 0, "id", Type::Integer(8)),
            make_column(0, 1, "email", Type::Text),
        ],
    );
    users.indices = vec![
        Index {
            unique: true,
            primary_key: true,
            ..make_index(0, 0, "index_users_by_id", 0)
        },
        Index {
            unique: true,
            ..make_index(0, 1, "index_users_by_email", 1)
        },
    ];
    Schema {
        tables: vec![users],
    }
}

/// `users_keyed_by_id` with the key moved to `email`, whose unique index
/// becomes the primary key index.
fn users_keyed_by_email() -> Schema {
    let mut schema = users_keyed_by_id();
    let users = &mut schema.tables[0];
    users.columns[0].primary_key = false;
    users.columns[1].primary_key = true;
    users.primary_key.columns = vec![users.columns[1].id];
    users.indices = vec![Index {
        unique: true,
        primary_key: true,
        ..make_index(0, 0, "index_users_by_email", 1)
    }];
    schema
}

fn migrate(from: &Schema, to: &Schema, flavor: &str, capability: &Capability) -> Vec<String> {
    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(from, to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, capability);
    serialize_migration(&stmts, flavor)
}

#[test]
fn change_primary_key_mysql_replaces_key() {
    // The unique index on `email` turns into the primary key, so it is only
    // dropped together with the key being replaced.
    let sql = migrate(
        &users_keyed_by_id(),
        &users_keyed_by_email(),
        "mysql",
        &Capability::MYSQL,
    );

    assert_eq!(
        sql,
        [
            "DROP INDEX `index_users_by_email` ON `users`;",
            "ALTER TABLE `users` DROP PRIMARY KEY, ADD PRIMARY KEY (`email`);",
        ]
    );
}

#[test]
fn change_primary_key_postgresql_replaces_key() {
    // PostgreSQL drops the key by its constraint name, which keeps the name the
    // table had when it was created, so the name is looked up at run time.
    let sql = migrate(
        &users_keyed_by_id(),
        &users_keyed_by_email(),
        "postgresql",
        &Capability::POSTGRESQL,
    );

    assert_eq!(
        sql,
        [
            "DROP INDEX \"index_users_by_email\";",
            "DO $toasty$ BEGIN EXECUTE format('ALTER TABLE %I DROP CONSTRAINT %I, ADD PRIMARY KEY (%I)', 'users', (SELECT conname FROM pg_constraint WHERE conrelid = quote_ident('users')::regclass AND contype = 'p'), 'email'); END $toasty$;",
        ]
    );
}

#[test]
fn change_primary_key_drops_old_key_column_after_replacing_key() {
    // Dropping `id` while it is still the key would drop the key with it, so
    // the column goes once the key no longer covers it.
    let mut users = make_table(0, "users", vec![make_column(0, 0, "email", Type::Text)]);
    users.indices = vec![Index {
        unique: true,
        primary_key: true,
        ..make_index(0, 0, "index_users_by_email", 0)
    }];
    let to = Schema {
        tables: vec![users],
    };

    assert_eq!(
        migrate(&users_keyed_by_id(), &to, "mysql", &Capability::MYSQL),
        [
            "DROP INDEX `index_users_by_email` ON `users`;",
            "ALTER TABLE `users` DROP PRIMARY KEY, ADD PRIMARY KEY (`email`);",
            "ALTER TABLE `users` DROP COLUMN `id`;",
        ]
    );
}

#[test]
fn change_primary_key_to_auto_increment_column_mysql() {
    // MySQL requires an AUTO_INCREMENT column to be keyed, so `id` becomes
    // AUTO_INCREMENT only after it is the primary key.
    let mut to = users_keyed_by_id();
    to.tables[0].columns[0].auto_increment = true;

    assert_eq!(
        migrate(&users_keyed_by_email(), &to, "mysql", &Capability::MYSQL),
        [
            "ALTER TABLE `users` DROP PRIMARY KEY, ADD PRIMARY KEY (`id`);",
            "ALTER TABLE `users` CHANGE COLUMN `id` `id` BIGINT NOT NULL AUTO_INCREMENT;",
            "CREATE UNIQUE INDEX `index_users_by_email` ON `users` (`email`);",
        ]
    );
}

#[test]
fn rename_table_and_change_primary_key_postgresql() {
    // The key is replaced under the table's new name and its new column names.
    let mut to = users_keyed_by_email();
    to.tables[0].name = "accounts".to_string();
    to.tables[0].columns[1].name = "login".to_string();
    to.tables[0].indices[0].name = "index_accounts_by_login".to_string();

    let mut hints = diff::RenameHints::new();
    hints.add_table_hint(TableId(0), TableId(0));
    hints.add_column_hint(to.tables[0].columns[1].id, to.tables[0].columns[1].id);
    let from = users_keyed_by_id();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);

    assert_eq!(
        serialize_migration(&stmts, "postgresql"),
        [
            "ALTER TABLE \"users\" RENAME TO \"accounts\";",
            "DROP INDEX \"index_users_by_email\";",
            "ALTER TABLE \"accounts\" RENAME COLUMN \"email\" TO \"login\";",
            "DO $toasty$ BEGIN EXECUTE format('ALTER TABLE %I DROP CONSTRAINT %I, ADD PRIMARY KEY (%I)', 'accounts', (SELECT conname FROM pg_constraint WHERE conrelid = quote_ident('accounts')::regclass AND contype = 'p'), 'login'); END $toasty$;",
        ]
    );
}

/// Builds `users` with an `id` key followed by the text columns `names`, and
/// hints that column `from` became column `to` for each pair in `renames`.
fn rename_columns(
    from: &[&str],
    to: &[&str],
    renames: &[(usize, usize)],
) -> (Schema, Schema, diff::RenameHints) {
    let table = |names: &[&str]| {
        let mut columns = vec![make_column(0, 0, "id", Type::Integer(8))];
        columns.extend(
            names
                .iter()
                .enumerate()
                .map(|(i, name)| make_column(0, i + 1, name, Type::Text)),
        );
        Schema {
            tables: vec![make_table(0, "users", columns)],
        }
    };
    let id = |index: usize| ColumnId {
        table: TableId(0),
        index: index + 1,
    };
    let mut hints = diff::RenameHints::new();
    for &(from, to) in renames {
        hints.add_column_hint(id(from), id(to));
    }
    (table(from), table(to), hints)
}

#[test]
fn chained_column_renames_free_each_name_first() {
    // `a` takes the name `b` gives up, so `b` must move first.
    let (from, to, hints) = rename_columns(&["a", "b"], &["c", "b"], &[(0, 1), (1, 0)]);
    let diff = diff::Schema::from(&from, &to, &hints);

    for (flavor, capability) in [
        ("sqlite", Capability::SQLITE),
        ("postgresql", Capability::POSTGRESQL),
    ] {
        let stmts = MigrationStatement::from_diff(&diff, &capability);
        assert_eq!(
            serialize_migration(&stmts, flavor),
            [
                "ALTER TABLE \"users\" RENAME COLUMN \"b\" TO \"c\";",
                "ALTER TABLE \"users\" RENAME COLUMN \"a\" TO \"b\";",
            ],
            "{flavor}"
        );
    }

    let stmts = MigrationStatement::from_diff(&diff, &Capability::MYSQL);
    assert_eq!(
        serialize_migration(&stmts, "mysql"),
        [
            "ALTER TABLE `users` CHANGE COLUMN `b` `c` TEXT NOT NULL;",
            "ALTER TABLE `users` CHANGE COLUMN `a` `b` TEXT NOT NULL;",
        ]
    );
}

#[test]
fn swapped_column_names_go_through_a_temporary_name() {
    let (from, to, hints) = rename_columns(&["a", "b"], &["b", "a"], &[(0, 0), (1, 1)]);
    let diff = diff::Schema::from(&from, &to, &hints);

    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);
    assert_eq!(
        serialize_migration(&stmts, "postgresql"),
        [
            "ALTER TABLE \"users\" RENAME COLUMN \"a\" TO \"_toasty_tmp_0\";",
            "ALTER TABLE \"users\" RENAME COLUMN \"b\" TO \"a\";",
            "ALTER TABLE \"users\" RENAME COLUMN \"_toasty_tmp_0\" TO \"b\";",
        ]
    );

    let stmts = MigrationStatement::from_diff(&diff, &Capability::MYSQL);
    assert_eq!(
        serialize_migration(&stmts, "mysql"),
        [
            "ALTER TABLE `users` CHANGE COLUMN `a` `_toasty_tmp_0` TEXT NOT NULL;",
            "ALTER TABLE `users` CHANGE COLUMN `b` `a` TEXT NOT NULL;",
            "ALTER TABLE `users` CHANGE COLUMN `_toasty_tmp_0` `b` TEXT NOT NULL;",
        ]
    );
}

#[test]
fn column_renamed_onto_a_dropped_name_runs_after_the_drop() {
    // `full_name` comes first but takes the name of `name`, which is dropped.
    let (from, to, hints) = rename_columns(&["full_name", "name"], &["name"], &[(0, 0)]);
    let diff = diff::Schema::from(&from, &to, &hints);

    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);
    assert_eq!(
        serialize_migration(&stmts, "postgresql"),
        [
            "ALTER TABLE \"users\" DROP COLUMN \"name\";",
            "ALTER TABLE \"users\" RENAME COLUMN \"full_name\" TO \"name\";",
        ]
    );
}

#[test]
fn drop_primary_key_column_for_one_renamed_onto_its_name_sqlite_recreates_table() {
    // `id` is dropped and `uuid` renamed to `id` to become the key. The key
    // keeps its column name but now covers another column, so the table is
    // rebuilt instead of dropping the key column in place.
    let from = Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "uuid", Type::Integer(8)),
            ],
        )],
    };
    let to = Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![make_column(0, 0, "id", Type::Integer(8))],
        )],
    };

    let mut hints = diff::RenameHints::new();
    hints.add_column_hint(from.tables[0].columns[1].id, to.tables[0].columns[0].id);
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::SQLITE);
    let sql = serialize_migration(&stmts, "sqlite");

    assert_eq!(
        sql,
        vec![
            "PRAGMA foreign_keys = OFF;",
            "CREATE TABLE \"_toasty_new_users\" (\n    \"id\" INTEGER NOT NULL,\n    PRIMARY KEY (\"id\")\n);",
            "INSERT INTO \"_toasty_new_users\" (\"id\") SELECT \"uuid\" FROM \"users\";",
            "DROP TABLE \"users\";",
            "ALTER TABLE \"_toasty_new_users\" RENAME TO \"users\";",
            "PRAGMA foreign_keys = ON;",
        ]
    );
}

#[test]
fn change_primary_key_makes_old_key_column_nullable_after_replacing_key() {
    // No dialect lets a key column become nullable, so `id` drops NOT NULL
    // once the key no longer covers it.
    let mut to = users_keyed_by_email();
    to.tables[0].columns[0].nullable = true;

    assert_eq!(
        migrate(
            &users_keyed_by_id(),
            &to,
            "postgresql",
            &Capability::POSTGRESQL
        ),
        [
            "DROP INDEX \"index_users_by_email\";",
            "DO $toasty$ BEGIN EXECUTE format('ALTER TABLE %I DROP CONSTRAINT %I, ADD PRIMARY KEY (%I)', 'users', (SELECT conname FROM pg_constraint WHERE conrelid = quote_ident('users')::regclass AND contype = 'p'), 'email'); END $toasty$;",
            "ALTER TABLE \"users\" ALTER COLUMN \"id\" DROP NOT NULL;",
        ]
    );
    assert_eq!(
        migrate(&users_keyed_by_id(), &to, "mysql", &Capability::MYSQL),
        [
            "DROP INDEX `index_users_by_email` ON `users`;",
            "ALTER TABLE `users` DROP PRIMARY KEY, ADD PRIMARY KEY (`email`);",
            "ALTER TABLE `users` CHANGE COLUMN `id` `id` BIGINT;",
        ]
    );
}

#[test]
fn change_primary_key_to_added_auto_increment_column_mysql() {
    // An added AUTO_INCREMENT column is added without it and gains it once
    // it is the primary key, as MySQL rejects an unkeyed one.
    let mut from = make_table(0, "users", vec![make_column(0, 0, "email", Type::Text)]);
    from.indices = vec![Index {
        unique: true,
        primary_key: true,
        ..make_index(0, 0, "index_users_by_email", 0)
    }];
    let from = Schema { tables: vec![from] };
    let mut to = users_keyed_by_id();
    to.tables[0].columns[0].auto_increment = true;

    assert_eq!(
        migrate(&from, &to, "mysql", &Capability::MYSQL),
        [
            "ALTER TABLE `users` ADD COLUMN `id` BIGINT NOT NULL;",
            "ALTER TABLE `users` DROP PRIMARY KEY, ADD PRIMARY KEY (`id`);",
            "ALTER TABLE `users` CHANGE COLUMN `id` `id` BIGINT NOT NULL AUTO_INCREMENT;",
            "CREATE UNIQUE INDEX `index_users_by_email` ON `users` (`email`);",
        ]
    );
}

#[test]
fn drop_primary_key_column_for_one_renamed_onto_its_name_postgresql() {
    // `id` must stay until the key moves to the renamed `uuid`, but `uuid`
    // takes its name first, so `id` moves to a temporary name until dropped.
    let from = Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "uuid", Type::Integer(8)),
            ],
        )],
    };
    let to = Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![make_column(0, 0, "id", Type::Integer(8))],
        )],
    };

    let mut hints = diff::RenameHints::new();
    hints.add_column_hint(from.tables[0].columns[1].id, to.tables[0].columns[0].id);
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);

    assert_eq!(
        serialize_migration(&stmts, "postgresql"),
        [
            "ALTER TABLE \"users\" RENAME COLUMN \"id\" TO \"_toasty_tmp_0\";",
            "ALTER TABLE \"users\" RENAME COLUMN \"uuid\" TO \"id\";",
            "DO $toasty$ BEGIN EXECUTE format('ALTER TABLE %I DROP CONSTRAINT %I, ADD PRIMARY KEY (%I)', 'users', (SELECT conname FROM pg_constraint WHERE conrelid = quote_ident('users')::regclass AND contype = 'p'), 'id'); END $toasty$;",
            "ALTER TABLE \"users\" DROP COLUMN \"_toasty_tmp_0\";",
        ]
    );
}
