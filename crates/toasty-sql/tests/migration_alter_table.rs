use toasty_core::{
    driver::Capability,
    schema::{
        db::{
            Column, ColumnId, Index, IndexColumn, IndexId, IndexOp, IndexScope, PrimaryKey, Schema,
            Table, TableId, Type,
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

#[test]
fn rename_table_sqlite() {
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
    let to = Schema {
        tables: vec![make_table(
            0,
            "accounts",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "name", Type::Text),
            ],
        )],
    };

    let mut hints = diff::RenameHints::new();
    hints.add_table_hint(TableId(0), TableId(0));

    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::SQLITE);
    let sql = serialize_migration(&stmts, "sqlite");

    assert_eq!(sql.len(), 1);
    assert_eq!(sql[0], "ALTER TABLE \"users\" RENAME TO \"accounts\";");
}

#[test]
fn rename_table_postgresql() {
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
    let to = Schema {
        tables: vec![make_table(
            0,
            "accounts",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "name", Type::Text),
            ],
        )],
    };

    let mut hints = diff::RenameHints::new();
    hints.add_table_hint(TableId(0), TableId(0));

    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);
    let sql = serialize_migration(&stmts, "postgresql");

    assert_eq!(sql.len(), 1);
    assert_eq!(sql[0], "ALTER TABLE \"users\" RENAME TO \"accounts\";");
}

#[test]
fn rename_table_and_add_column() {
    let from = Schema {
        tables: vec![make_table(
            0,
            "users",
            vec![make_column(0, 0, "id", Type::Integer(8))],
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

    assert_eq!(sql.len(), 2);
    assert_eq!(sql[0], "ALTER TABLE \"users\" RENAME TO \"accounts\";");
    assert_eq!(
        sql[1],
        "ALTER TABLE \"accounts\" ADD COLUMN \"email\" TEXT NOT NULL;"
    );
}

#[test]
fn rename_without_hint_is_drop_and_create() {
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
    let to = Schema {
        tables: vec![make_table(
            0,
            "accounts",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "name", Type::Text),
            ],
        )],
    };

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::SQLITE);
    let sql = serialize_migration(&stmts, "sqlite");

    assert_eq!(sql.len(), 2);
    assert_eq!(sql[0], "DROP TABLE \"users\";");
    assert_eq!(
        sql[1],
        "CREATE TABLE \"accounts\" (\n    \"id\" INTEGER NOT NULL,\n    \"name\" TEXT NOT NULL,\n    PRIMARY KEY (\"id\")\n);"
    );
}

/// Adds the indices the schema builder derives for `id` (the primary key) and
/// `name`, named after the table like the builder names them.
fn with_builder_indices(mut table: Table) -> Table {
    let index = |index: usize, column: usize, primary_key: bool| Index {
        id: IndexId {
            table: table.id,
            index,
        },
        name: format!("index_{}_by_{}", table.name, table.columns[column].name),
        on: table.id,
        columns: vec![IndexColumn {
            column: table.columns[column].id,
            op: IndexOp::Eq,
            scope: IndexScope::Local,
        }],
        unique: true,
        primary_key,
    };
    table.indices = vec![index(0, 0, true), index(1, 1, false)];
    table
}

#[test]
fn rename_table_leaves_primary_key_index_alone() {
    // The primary key index takes the new table's name, but it belongs to the
    // table's PRIMARY KEY constraint rather than existing as a named index, so
    // it must be neither dropped nor created.
    let columns = || {
        vec![
            make_column(0, 0, "id", Type::Integer(8)),
            make_column(0, 1, "name", Type::Text),
        ]
    };
    let from = Schema {
        tables: vec![with_builder_indices(make_table(0, "users", columns()))],
    };
    let to = Schema {
        tables: vec![with_builder_indices(make_table(0, "accounts", columns()))],
    };

    let mut hints = diff::RenameHints::new();
    hints.add_table_hint(TableId(0), TableId(0));
    let diff = diff::Schema::from(&from, &to, &hints);

    for (flavor, capability) in [
        ("sqlite", Capability::SQLITE),
        ("postgresql", Capability::POSTGRESQL),
    ] {
        let stmts = MigrationStatement::from_diff(&diff, &capability);
        let sql = serialize_migration(&stmts, flavor);

        assert_eq!(
            sql,
            [
                "ALTER TABLE \"users\" RENAME TO \"accounts\";",
                "DROP INDEX \"index_users_by_name\";",
                "CREATE UNIQUE INDEX \"index_accounts_by_name\" ON \"accounts\" (\"name\");",
            ],
            "{flavor}"
        );
    }

    // MySQL names the table in DROP INDEX, which by then has its new name.
    let stmts = MigrationStatement::from_diff(&diff, &Capability::MYSQL);
    let sql = serialize_migration(&stmts, "mysql");

    assert_eq!(
        sql,
        [
            "ALTER TABLE `users` RENAME TO `accounts`;",
            "DROP INDEX `index_users_by_name` ON `accounts`;",
            "CREATE UNIQUE INDEX `index_accounts_by_name` ON `accounts` (`name`);",
        ]
    );
}

#[test]
fn rename_primary_key_column_leaves_primary_key_index_alone() {
    let from = Schema {
        tables: vec![with_builder_indices(make_table(
            0,
            "users",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "name", Type::Text),
            ],
        ))],
    };
    let to = Schema {
        tables: vec![with_builder_indices(make_table(
            0,
            "users",
            vec![
                make_column(0, 0, "user_id", Type::Integer(8)),
                make_column(0, 1, "name", Type::Text),
            ],
        ))],
    };

    let mut hints = diff::RenameHints::new();
    hints.add_column_hint(from.tables[0].columns[0].id, to.tables[0].columns[0].id);
    let diff = diff::Schema::from(&from, &to, &hints);

    for (flavor, capability) in [
        ("sqlite", Capability::SQLITE),
        ("postgresql", Capability::POSTGRESQL),
    ] {
        let stmts = MigrationStatement::from_diff(&diff, &capability);
        let sql = serialize_migration(&stmts, flavor);

        assert_eq!(
            sql,
            ["ALTER TABLE \"users\" RENAME COLUMN \"id\" TO \"user_id\";"],
            "{flavor}"
        );
    }
}

fn make_named_index(table: usize, index: usize, name: &str, column: usize) -> Index {
    Index {
        id: IndexId {
            table: TableId(table),
            index,
        },
        name: name.to_string(),
        on: TableId(table),
        columns: vec![IndexColumn {
            column: ColumnId {
                table: TableId(table),
                index: column,
            },
            op: IndexOp::Eq,
            scope: IndexScope::Local,
        }],
        unique: false,
        primary_key: false,
    }
}

fn posts_and_users(posts_index: bool, users_index: bool) -> Vec<Table> {
    let mut posts = make_table(
        0,
        "posts",
        vec![
            make_column(0, 0, "id", Type::Integer(8)),
            make_column(0, 1, "title", Type::Text),
        ],
    );
    let mut users = make_table(
        1,
        "users",
        vec![
            make_column(1, 0, "id", Type::Integer(8)),
            make_column(1, 1, "name", Type::Text),
        ],
    );
    if posts_index {
        posts.indices = vec![make_named_index(0, 0, "idx_lookup", 1)];
    }
    if users_index {
        users.indices = vec![make_named_index(1, 0, "idx_lookup", 1)];
    }
    vec![posts, users]
}

#[test]
fn move_named_index_between_tables_drops_before_create() {
    // SQLite and PostgreSQL index names are unique across the database, so
    // the index must leave `users` before `posts` can take its name, even
    // though `posts` comes first.
    let from = Schema {
        tables: posts_and_users(false, true),
    };
    let to = Schema {
        tables: posts_and_users(true, false),
    };

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);

    for (flavor, capability) in [
        ("sqlite", Capability::SQLITE),
        ("postgresql", Capability::POSTGRESQL),
    ] {
        let stmts = MigrationStatement::from_diff(&diff, &capability);
        let sql = serialize_migration(&stmts, flavor);

        assert_eq!(
            sql,
            [
                "DROP INDEX \"idx_lookup\";",
                "CREATE INDEX \"idx_lookup\" ON \"posts\" (\"title\");",
            ],
            "{flavor}"
        );
    }
}

#[test]
fn drop_table_before_reusing_its_index_name() {
    // Dropping `users` drops `idx_lookup` with it, which must happen before
    // `posts` creates an index under the same name.
    let from = Schema {
        tables: posts_and_users(false, true),
    };
    let to = Schema {
        tables: vec![posts_and_users(true, false).remove(0)],
    };

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);

    for (flavor, capability) in [
        ("sqlite", Capability::SQLITE),
        ("postgresql", Capability::POSTGRESQL),
    ] {
        let stmts = MigrationStatement::from_diff(&diff, &capability);
        let sql = serialize_migration(&stmts, flavor);

        assert_eq!(
            sql,
            [
                "DROP TABLE \"users\";",
                "CREATE INDEX \"idx_lookup\" ON \"posts\" (\"title\");",
            ],
            "{flavor}"
        );
    }
}

fn id_and_name_table(id: usize, name: &str) -> Table {
    make_table(
        id,
        name,
        vec![
            make_column(id, 0, "id", Type::Integer(8)),
            make_column(id, 1, "name", Type::Text),
        ],
    )
}

/// Renames table `i` of `from` to `names[i]`.
fn rename_tables(from: &[&str], names: &[&str]) -> (Schema, Schema, diff::RenameHints) {
    let tables = |names: &[&str]| Schema {
        tables: names
            .iter()
            .enumerate()
            .map(|(id, name)| id_and_name_table(id, name))
            .collect(),
    };
    let mut hints = diff::RenameHints::new();
    for id in 0..from.len() {
        hints.add_table_hint(TableId(id), TableId(id));
    }
    (tables(from), tables(names), hints)
}

#[test]
fn chained_table_renames_free_each_name_first() {
    // `users` takes the name `people` gives up, so `people` must move first,
    // although `users` comes first in the schema.
    let (from, to, hints) = rename_tables(&["users", "people"], &["people", "humans"]);
    let diff = diff::Schema::from(&from, &to, &hints);

    for (flavor, capability) in [
        ("sqlite", Capability::SQLITE),
        ("postgresql", Capability::POSTGRESQL),
    ] {
        let stmts = MigrationStatement::from_diff(&diff, &capability);
        assert_eq!(
            serialize_migration(&stmts, flavor),
            [
                "ALTER TABLE \"people\" RENAME TO \"humans\";",
                "ALTER TABLE \"users\" RENAME TO \"people\";",
            ],
            "{flavor}"
        );
    }

    let stmts = MigrationStatement::from_diff(&diff, &Capability::MYSQL);
    assert_eq!(
        serialize_migration(&stmts, "mysql"),
        [
            "ALTER TABLE `people` RENAME TO `humans`;",
            "ALTER TABLE `users` RENAME TO `people`;",
        ]
    );
}

#[test]
fn swapped_table_names_go_through_a_temporary_name() {
    let (from, to, hints) = rename_tables(&["users", "people"], &["people", "users"]);
    let diff = diff::Schema::from(&from, &to, &hints);

    for (flavor, capability) in [
        ("sqlite", Capability::SQLITE),
        ("postgresql", Capability::POSTGRESQL),
    ] {
        let stmts = MigrationStatement::from_diff(&diff, &capability);
        assert_eq!(
            serialize_migration(&stmts, flavor),
            [
                "ALTER TABLE \"users\" RENAME TO \"_toasty_tmp_0\";",
                "ALTER TABLE \"people\" RENAME TO \"users\";",
                "ALTER TABLE \"_toasty_tmp_0\" RENAME TO \"people\";",
            ],
            "{flavor}"
        );
    }
}

#[test]
fn renamed_table_changes_use_its_new_name_after_other_renames() {
    // `users` becomes `people` while `people` becomes `humans`, and `users`
    // gains a column, which must name the table `people` once both renames
    // have run.
    let (from, mut to, hints) = rename_tables(&["users", "people"], &["people", "humans"]);
    to.tables[0]
        .columns
        .push(make_column(0, 2, "email", Type::Text));
    let diff = diff::Schema::from(&from, &to, &hints);

    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);
    assert_eq!(
        serialize_migration(&stmts, "postgresql"),
        [
            "ALTER TABLE \"people\" RENAME TO \"humans\";",
            "ALTER TABLE \"users\" RENAME TO \"people\";",
            "ALTER TABLE \"people\" ADD COLUMN \"email\" TEXT NOT NULL;",
        ]
    );
}

/// Renames `users` to `accounts` with the builder's derived indices, hinting
/// that the `name` index follows the table.
fn rename_table_and_its_index() -> (Schema, Schema, diff::RenameHints) {
    let from = Schema {
        tables: vec![with_builder_indices(id_and_name_table(0, "users"))],
    };
    let to = Schema {
        tables: vec![with_builder_indices(id_and_name_table(0, "accounts"))],
    };
    let mut hints = diff::RenameHints::new();
    hints.add_table_hint(TableId(0), TableId(0));
    hints.add_index_hint(from.tables[0].indices[1].id, to.tables[0].indices[1].id);
    (from, to, hints)
}

#[test]
fn renamed_index_is_renamed_in_place() {
    let (from, to, hints) = rename_table_and_its_index();
    let diff = diff::Schema::from(&from, &to, &hints);

    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);
    assert_eq!(
        serialize_migration(&stmts, "postgresql"),
        [
            "ALTER TABLE \"users\" RENAME TO \"accounts\";",
            "ALTER INDEX \"index_users_by_name\" RENAME TO \"index_accounts_by_name\";",
        ]
    );

    let stmts = MigrationStatement::from_diff(&diff, &Capability::MYSQL);
    assert_eq!(
        serialize_migration(&stmts, "mysql"),
        [
            "ALTER TABLE `users` RENAME TO `accounts`;",
            "ALTER TABLE `accounts` RENAME INDEX `index_users_by_name` TO `index_accounts_by_name`;",
        ]
    );

    // SQLite cannot rename an index.
    let stmts = MigrationStatement::from_diff(&diff, &Capability::SQLITE);
    assert_eq!(
        serialize_migration(&stmts, "sqlite"),
        [
            "ALTER TABLE \"users\" RENAME TO \"accounts\";",
            "DROP INDEX \"index_users_by_name\";",
            "CREATE UNIQUE INDEX \"index_accounts_by_name\" ON \"accounts\" (\"name\");",
        ]
    );
}

#[test]
fn index_following_a_renamed_column_is_renamed_in_place() {
    let from = Schema {
        tables: vec![with_builder_indices(id_and_name_table(0, "users"))],
    };
    let mut to_table = id_and_name_table(0, "users");
    to_table.columns[1].name = "full_name".to_string();
    let to = Schema {
        tables: vec![with_builder_indices(to_table)],
    };
    let mut hints = diff::RenameHints::new();
    hints.add_column_hint(from.tables[0].columns[1].id, to.tables[0].columns[1].id);
    hints.add_index_hint(from.tables[0].indices[1].id, to.tables[0].indices[1].id);
    let diff = diff::Schema::from(&from, &to, &hints);

    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);
    assert_eq!(
        serialize_migration(&stmts, "postgresql"),
        [
            "ALTER TABLE \"users\" RENAME COLUMN \"name\" TO \"full_name\";",
            "ALTER INDEX \"index_users_by_name\" RENAME TO \"index_users_by_full_name\";",
        ]
    );
}

#[test]
fn swapped_index_names_go_through_a_temporary_name() {
    let table = |first: &str, second: &str| {
        let mut table = id_and_name_table(0, "users");
        table.indices = vec![
            make_named_index(0, 0, first, 0),
            make_named_index(0, 1, second, 1),
        ];
        Schema {
            tables: vec![table],
        }
    };
    let from = table("idx_a", "idx_b");
    let to = table("idx_b", "idx_a");
    let mut hints = diff::RenameHints::new();
    for index in 0..2 {
        let id = IndexId {
            table: TableId(0),
            index,
        };
        hints.add_index_hint(id, id);
    }
    let diff = diff::Schema::from(&from, &to, &hints);

    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);
    assert_eq!(
        serialize_migration(&stmts, "postgresql"),
        [
            "ALTER INDEX \"idx_a\" RENAME TO \"_toasty_tmp_0\";",
            "ALTER INDEX \"idx_b\" RENAME TO \"idx_a\";",
            "ALTER INDEX \"_toasty_tmp_0\" RENAME TO \"idx_b\";",
        ]
    );

    let stmts = MigrationStatement::from_diff(&diff, &Capability::MYSQL);
    assert_eq!(
        serialize_migration(&stmts, "mysql"),
        [
            "ALTER TABLE `users` RENAME INDEX `idx_a` TO `_toasty_tmp_0`;",
            "ALTER TABLE `users` RENAME INDEX `idx_b` TO `idx_a`;",
            "ALTER TABLE `users` RENAME INDEX `_toasty_tmp_0` TO `idx_b`;",
        ]
    );
}
