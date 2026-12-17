use toasty_core::{
    driver::Capability,
    schema::{
        db::{Column, ColumnId, EnumVariant, PrimaryKey, Schema, Table, TableId, Type, TypeEnum},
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
            index: toasty_core::schema::db::IndexId {
                table: TableId(id),
                index: 0,
            },
        },
        indices: vec![],
    }
}

fn make_enum_type(name: &str, variants: &[&str]) -> TypeEnum {
    TypeEnum {
        name: Some(name.to_string()),
        variants: variants
            .iter()
            .map(|v| EnumVariant {
                name: v.to_string(),
            })
            .collect(),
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

fn serialize_postgresql_enum_type_change(previous: Type, next: Type) -> Vec<String> {
    let schema = |storage_ty| Schema {
        tables: vec![make_table(
            0,
            "jobs",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "job_type", storage_ty),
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

// --- PostgreSQL: CREATE TYPE before CREATE TABLE ---

#[test]
fn create_table_with_enum_postgresql() {
    let status_enum = make_enum_type("TaskStatus", &["pending", "active", "done"]);

    let from = Schema::default();
    let to = Schema {
        tables: vec![make_table(
            0,
            "tasks",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "status", Type::Enum(status_enum)),
            ],
        )],
    };

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);
    let sql = serialize_migration(&stmts, "postgresql");

    // Should emit CREATE TYPE before CREATE TABLE
    assert_eq!(sql.len(), 2);
    assert_eq!(
        sql[0],
        "CREATE TYPE \"TaskStatus\" AS ENUM ('pending', 'active', 'done');"
    );
    assert!(sql[1].starts_with("CREATE TABLE \"tasks\""));
    assert!(sql[1].contains("\"status\" \"TaskStatus\" NOT NULL"));
}

#[test]
fn rename_enum_type_postgresql() {
    assert_eq!(
        serialize_postgresql_enum_type_change(
            Type::Enum(make_enum_type("jobtype", &["process"])),
            Type::Enum(make_enum_type("JobType", &["process"])),
        ),
        ["ALTER TYPE \"jobtype\" RENAME TO \"JobType\";"]
    );
}

#[test]
fn rename_enum_array_type_postgresql() {
    assert_eq!(
        serialize_postgresql_enum_type_change(
            Type::list(Type::Enum(make_enum_type("jobtype", &["process"]))),
            Type::list(Type::Enum(make_enum_type("JobType", &["process"]))),
        ),
        ["ALTER TYPE \"jobtype\" RENAME TO \"JobType\";"]
    );
}

#[test]
fn rename_enum_type_and_add_variant_postgresql() {
    assert_eq!(
        serialize_postgresql_enum_type_change(
            Type::Enum(make_enum_type("jobtype", &["process"])),
            Type::Enum(make_enum_type("JobType", &["process", "archive"])),
        ),
        [
            "ALTER TYPE \"jobtype\" RENAME TO \"JobType\";",
            "ALTER TYPE \"JobType\" ADD VALUE 'archive';",
        ]
    );
}

#[test]
fn split_shared_enum_type_postgresql() {
    let schema = |job_type, retry_type| Schema {
        tables: vec![make_table(
            0,
            "jobs",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "job_type", job_type),
                make_column(0, 2, "retry_type", retry_type),
            ],
        )],
    };
    let from = schema(
        Type::Enum(make_enum_type("jobtype", &["process"])),
        Type::Enum(make_enum_type("jobtype", &["process"])),
    );
    let to = schema(
        Type::Enum(make_enum_type("JobType", &["process"])),
        Type::Enum(make_enum_type("jobtype", &["process"])),
    );
    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);

    assert_eq!(
        serialize_migration(&stmts, "postgresql"),
        [
            "CREATE TYPE \"JobType\" AS ENUM ('process');",
            "ALTER TABLE \"jobs\" ALTER COLUMN \"job_type\" TYPE \"JobType\" USING \"job_type\"::TEXT::\"JobType\";",
        ]
    );
}

// --- PostgreSQL: ALTER TYPE ADD VALUE ---

#[test]
fn add_variant_postgresql() {
    let status_v1 = make_enum_type("status", &["pending", "active", "done"]);
    let status_v2 = make_enum_type("status", &["pending", "active", "done", "cancelled"]);

    let from = Schema {
        tables: vec![make_table(
            0,
            "tasks",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "status", Type::Enum(status_v1)),
            ],
        )],
    };
    let to = Schema {
        tables: vec![make_table(
            0,
            "tasks",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "status", Type::Enum(status_v2)),
            ],
        )],
    };

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);
    let sql = serialize_migration(&stmts, "postgresql");

    assert_eq!(sql.len(), 1);
    assert_eq!(sql[0], "ALTER TYPE \"status\" ADD VALUE 'cancelled';");
}

// --- PostgreSQL: multiple new variants ---

#[test]
fn add_multiple_variants_postgresql() {
    let status_v1 = make_enum_type("status", &["pending"]);
    let status_v2 = make_enum_type("status", &["pending", "active", "done"]);

    let from = Schema {
        tables: vec![make_table(
            0,
            "tasks",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "status", Type::Enum(status_v1)),
            ],
        )],
    };
    let to = Schema {
        tables: vec![make_table(
            0,
            "tasks",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "status", Type::Enum(status_v2)),
            ],
        )],
    };

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);
    let sql = serialize_migration(&stmts, "postgresql");

    assert_eq!(sql.len(), 2);
    assert_eq!(sql[0], "ALTER TYPE \"status\" ADD VALUE 'active';");
    assert_eq!(sql[1], "ALTER TYPE \"status\" ADD VALUE 'done';");
}

// --- PostgreSQL: changing existing variants recreates the type ---

#[test]
fn remove_variant_recreates_type_postgresql() {
    let status_v1 = make_enum_type("status", &["pending", "active", "done"]);
    let status_v2 = make_enum_type("status", &["pending", "active"]);

    let from = Schema {
        tables: vec![make_table(
            0,
            "tasks",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "status", Type::Enum(status_v1)),
            ],
        )],
    };
    let to = Schema {
        tables: vec![make_table(
            0,
            "tasks",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "status", Type::Enum(status_v2)),
            ],
        )],
    };

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);

    assert_eq!(
        serialize_migration(&stmts, "postgresql"),
        [
            "ALTER TYPE \"status\" RENAME TO \"_toasty_old_status\";",
            "CREATE TYPE \"status\" AS ENUM ('pending', 'active');",
            "ALTER TABLE \"tasks\" ALTER COLUMN \"status\" TYPE \"status\" USING \"status\"::TEXT::\"status\";",
            "DROP TYPE \"_toasty_old_status\";",
        ]
    );
}

#[test]
fn reorder_variant_recreates_type_postgresql() {
    let status_v1 = make_enum_type("status", &["pending", "active", "done"]);
    let status_v2 = make_enum_type("status", &["active", "pending", "done"]);

    let from = Schema {
        tables: vec![make_table(
            0,
            "tasks",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "status", Type::Enum(status_v1)),
            ],
        )],
    };
    let to = Schema {
        tables: vec![make_table(
            0,
            "tasks",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "status", Type::Enum(status_v2)),
            ],
        )],
    };

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);

    assert_eq!(
        serialize_migration(&stmts, "postgresql"),
        [
            "ALTER TYPE \"status\" RENAME TO \"_toasty_old_status\";",
            "CREATE TYPE \"status\" AS ENUM ('active', 'pending', 'done');",
            "ALTER TABLE \"tasks\" ALTER COLUMN \"status\" TYPE \"status\" USING \"status\"::TEXT::\"status\";",
            "DROP TYPE \"_toasty_old_status\";",
        ]
    );
}

#[test]
fn rename_variant_recreates_type_for_array_column_postgresql() {
    let from = tasks_with_status(Some(Type::List(Box::new(Type::Enum(make_enum_type(
        "status",
        &["a", "b"],
    ))))));
    let to = tasks_with_status(Some(Type::List(Box::new(Type::Enum(make_enum_type(
        "status",
        &["a", "c"],
    ))))));

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);

    assert_eq!(
        serialize_migration(&stmts, "postgresql"),
        [
            "ALTER TYPE \"status\" RENAME TO \"_toasty_old_status\";",
            "CREATE TYPE \"status\" AS ENUM ('a', 'c');",
            "ALTER TABLE \"tasks\" ALTER COLUMN \"status\" TYPE \"status\"[] USING \"status\"::TEXT[]::\"status\"[];",
            "DROP TYPE \"_toasty_old_status\";",
        ]
    );
}

#[test]
fn recreate_enum_type_with_a_long_name_postgresql() {
    let name = "a".repeat(55);
    let from = tasks_with_status(Some(Type::Enum(make_enum_type(&name, &["a", "b"]))));
    let to = tasks_with_status(Some(Type::Enum(make_enum_type(&name, &["b"]))));

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);

    assert_eq!(
        serialize_migration(&stmts, "postgresql"),
        [
            format!("ALTER TYPE \"{name}\" RENAME TO \"_toasty_old_0\";"),
            format!("CREATE TYPE \"{name}\" AS ENUM ('b');"),
            format!(
                "ALTER TABLE \"tasks\" ALTER COLUMN \"status\" TYPE \"{name}\" USING \"status\"::TEXT::\"{name}\";"
            ),
            "DROP TYPE \"_toasty_old_0\";".to_string(),
        ]
    );
}

// --- SQLite: CREATE TABLE with CHECK constraint ---

#[test]
fn create_table_with_enum_sqlite() {
    let status_enum = make_enum_type("status", &["pending", "active", "done"]);

    let from = Schema::default();
    let to = Schema {
        tables: vec![make_table(
            0,
            "tasks",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "status", Type::Enum(status_enum)),
            ],
        )],
    };

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::SQLITE);
    let sql = serialize_migration(&stmts, "sqlite");

    // SQLite: no CREATE TYPE, just CREATE TABLE with CHECK
    assert_eq!(sql.len(), 1);
    assert!(sql[0].starts_with("CREATE TABLE \"tasks\""));
    assert!(sql[0].contains("CHECK (\"status\" IN ('pending', 'active', 'done'))"));
}

// --- MySQL: CREATE TABLE with inline ENUM ---

#[test]
fn create_table_with_enum_mysql() {
    let status_enum = make_enum_type("status", &["pending", "active", "done"]);

    let from = Schema::default();
    let to = Schema {
        tables: vec![make_table(
            0,
            "tasks",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "status", Type::Enum(status_enum)),
            ],
        )],
    };

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::MYSQL);
    let sql = serialize_migration(&stmts, "mysql");

    // MySQL: no CREATE TYPE, just CREATE TABLE with inline ENUM
    assert_eq!(sql.len(), 1);
    assert!(sql[0].starts_with("CREATE TABLE `tasks`"));
    assert!(sql[0].contains("ENUM('pending', 'active', 'done')"));
}

// --- No changes = no statements ---

#[test]
fn no_enum_changes_no_statements() {
    let status = make_enum_type("status", &["pending", "active"]);

    let schema = Schema {
        tables: vec![make_table(
            0,
            "tasks",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "status", Type::Enum(status)),
            ],
        )],
    };

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&schema, &schema, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);
    assert!(stmts.is_empty());
}

// --- Shared enum type: CREATE TYPE emitted only once ---

#[test]
fn shared_enum_type_created_once() {
    let priority = make_enum_type("priority", &["low", "medium", "high"]);

    let from = Schema::default();
    let to = Schema {
        tables: vec![
            make_table(
                0,
                "tasks",
                vec![
                    make_column(0, 0, "id", Type::Integer(8)),
                    make_column(0, 1, "priority", Type::Enum(priority.clone())),
                ],
            ),
            make_table(
                1,
                "bugs",
                vec![
                    make_column(1, 0, "id", Type::Integer(8)),
                    make_column(1, 1, "priority", Type::Enum(priority)),
                ],
            ),
        ],
    };

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);
    let sql = serialize_migration(&stmts, "postgresql");

    // 1 CREATE TYPE + 2 CREATE TABLE = 3 statements
    assert_eq!(sql.len(), 3);
    // CREATE TYPE must come first
    assert_eq!(
        sql[0],
        "CREATE TYPE \"priority\" AS ENUM ('low', 'medium', 'high');"
    );
    // Both tables must be created (order may vary)
    let tables: Vec<&str> = sql[1..].iter().map(|s| s.as_str()).collect();
    assert!(
        tables
            .iter()
            .any(|s| s.starts_with("CREATE TABLE \"tasks\""))
    );
    assert!(
        tables
            .iter()
            .any(|s| s.starts_with("CREATE TABLE \"bugs\""))
    );
}

// --- PostgreSQL: enum array column (`status[]`) ---

#[test]
fn create_table_with_enum_array_postgresql() {
    let status_enum = make_enum_type("status", &["pending", "active", "done"]);

    let from = Schema::default();
    let to = Schema {
        tables: vec![make_table(
            0,
            "tasks",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "statuses", Type::list(Type::Enum(status_enum))),
            ],
        )],
    };

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);
    let sql = serialize_migration(&stmts, "postgresql");

    // The enum type must be created even though it only appears as an array
    // element.
    assert_eq!(sql.len(), 2);
    assert_eq!(
        sql[0],
        "CREATE TYPE \"status\" AS ENUM ('pending', 'active', 'done');"
    );
    assert!(
        sql[1].contains("\"statuses\" \"status\"[] NOT NULL"),
        "got: {}",
        sql[1]
    );
}

// --- PostgreSQL: add variant to an enum used only by an array column ---

#[test]
fn add_variant_enum_array_postgresql() {
    let status_v1 = make_enum_type("status", &["pending", "active", "done"]);
    let status_v2 = make_enum_type("status", &["pending", "active", "done", "cancelled"]);

    let from = Schema {
        tables: vec![make_table(
            0,
            "tasks",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "statuses", Type::list(Type::Enum(status_v1))),
            ],
        )],
    };
    let to = Schema {
        tables: vec![make_table(
            0,
            "tasks",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "statuses", Type::list(Type::Enum(status_v2))),
            ],
        )],
    };

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);
    let sql = serialize_migration(&stmts, "postgresql");

    // Variant-only change: a single ALTER TYPE, no column-level DDL.
    assert_eq!(sql.len(), 1, "got: {sql:?}");
    assert_eq!(sql[0], "ALTER TYPE \"status\" ADD VALUE 'cancelled';");
}

// --- PostgreSQL: scalar → array is a real column type change ---

#[test]
fn enum_scalar_to_array_is_column_change() {
    let status = make_enum_type("status", &["pending", "active"]);

    let from = Schema {
        tables: vec![make_table(
            0,
            "tasks",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "status", Type::Enum(status.clone())),
            ],
        )],
    };
    let to = Schema {
        tables: vec![make_table(
            0,
            "tasks",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                Column {
                    ty: core_stmt::Type::List(Box::new(core_stmt::Type::String)),
                    ..make_column(0, 1, "status", Type::list(Type::Enum(status)))
                },
            ],
        )],
    };

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);
    let sql = serialize_migration(&stmts, "postgresql");

    // Same enum name on both sides, but the shape changed — column DDL must
    // be emitted (not swallowed by the variant-only guard).
    assert_eq!(
        sql,
        [r#"ALTER TABLE "tasks" ALTER COLUMN "status" TYPE "status"[] USING ARRAY["status"];"#]
    );
}

// --- MySQL: add variant emits ALTER TABLE MODIFY COLUMN ---

#[test]
fn add_variant_mysql() {
    let status_v1 = make_enum_type("status", &["pending", "active", "done"]);
    let status_v2 = make_enum_type("status", &["pending", "active", "done", "cancelled"]);

    let from = Schema {
        tables: vec![make_table(
            0,
            "tasks",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "status", Type::Enum(status_v1)),
            ],
        )],
    };
    let to = Schema {
        tables: vec![make_table(
            0,
            "tasks",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "status", Type::Enum(status_v2)),
            ],
        )],
    };

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::MYSQL);
    let sql = serialize_migration(&stmts, "mysql");

    assert_eq!(sql.len(), 1);
    // MySQL uses CHANGE COLUMN to redefine the column with updated ENUM
    assert!(
        sql[0].contains("ENUM('pending', 'active', 'done', 'cancelled')"),
        "got: {}",
        sql[0]
    );
}

// --- SQLite: add variant triggers table recreation ---

#[test]
fn add_variant_sqlite() {
    let status_v1 = make_enum_type("status", &["pending", "active", "done"]);
    let status_v2 = make_enum_type("status", &["pending", "active", "done", "cancelled"]);

    let from = Schema {
        tables: vec![make_table(
            0,
            "tasks",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "status", Type::Enum(status_v1)),
            ],
        )],
    };
    let to = Schema {
        tables: vec![make_table(
            0,
            "tasks",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "status", Type::Enum(status_v2)),
            ],
        )],
    };

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::SQLITE);
    let sql = serialize_migration(&stmts, "sqlite");

    // SQLite uses table recreation for column type changes
    // Should include: PRAGMA, CREATE TABLE (with updated CHECK), INSERT, DROP, ALTER TABLE RENAME, PRAGMA
    assert!(
        sql.len() >= 4,
        "expected table recreation sequence, got {} statements",
        sql.len()
    );
    // The new table should have the updated CHECK constraint
    let create = sql.iter().find(|s| s.starts_with("CREATE TABLE")).unwrap();
    assert!(
        create.contains("CHECK (\"status\" IN ('pending', 'active', 'done', 'cancelled'))"),
        "got: {create}"
    );
}

// --- PostgreSQL: DROP TYPE once nothing uses it ---

fn tasks_with_status(status: Option<Type>) -> Schema {
    let mut columns = vec![make_column(0, 0, "id", Type::Integer(8))];
    columns.extend(status.map(|ty| make_column(0, 1, "status", ty)));
    Schema {
        tables: vec![make_table(0, "tasks", columns)],
    }
}

#[test]
fn drop_enum_column_drops_type_postgresql() {
    let from = tasks_with_status(Some(Type::Enum(make_enum_type("status", &["a", "b"]))));
    let to = tasks_with_status(None);

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);

    assert_eq!(
        serialize_migration(&stmts, "postgresql"),
        [
            "ALTER TABLE \"tasks\" DROP COLUMN \"status\";",
            "DROP TYPE \"status\";",
        ]
    );
}

#[test]
fn drop_table_drops_enum_type_postgresql() {
    let from = tasks_with_status(Some(Type::Enum(make_enum_type("status", &["a", "b"]))));
    let to = Schema::default();

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);

    assert_eq!(
        serialize_migration(&stmts, "postgresql"),
        ["DROP TABLE \"tasks\";", "DROP TYPE \"status\";"]
    );
}

#[test]
fn drop_enum_types_in_declaration_order_postgresql() {
    let names = ["priority", "status", "kind", "area", "tier"];
    let mut columns = vec![make_column(0, 0, "id", Type::Integer(8))];
    columns.extend(names.iter().enumerate().map(|(index, name)| {
        make_column(0, index + 1, name, Type::Enum(make_enum_type(name, &["a"])))
    }));
    let from = Schema {
        tables: vec![make_table(0, "tasks", columns)],
    };
    let to = Schema::default();

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);
    let drops: Vec<_> = names
        .iter()
        .map(|name| format!("DROP TYPE \"{name}\";"))
        .collect();

    assert_eq!(serialize_migration(&stmts, "postgresql")[1..], drops[..]);
}

#[test]
fn replace_enum_type_drops_previous_type_postgresql() {
    let from = tasks_with_status(Some(Type::Enum(make_enum_type("status", &["a", "b"]))));
    let to = tasks_with_status(Some(Type::Enum(make_enum_type("state", &["x"]))));

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);

    assert_eq!(
        serialize_migration(&stmts, "postgresql"),
        [
            "CREATE TYPE \"state\" AS ENUM ('x');",
            "ALTER TABLE \"tasks\" ALTER COLUMN \"status\" TYPE \"state\" USING \"status\"::TEXT::\"state\";",
            "DROP TYPE \"status\";",
        ]
    );
}

#[test]
fn drop_enum_column_without_named_types_mysql() {
    let from = tasks_with_status(Some(Type::Enum(make_enum_type("status", &["a", "b"]))));
    let to = tasks_with_status(None);

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::MYSQL);

    assert_eq!(
        serialize_migration(&stmts, "mysql"),
        ["ALTER TABLE `tasks` DROP COLUMN `status`;"]
    );
}

// --- Variant changes PostgreSQL cannot express are column changes elsewhere ---

#[test]
fn remove_variant_mysql() {
    let from = tasks_with_status(Some(Type::Enum(make_enum_type("status", &["a", "b"]))));
    let to = tasks_with_status(Some(Type::Enum(make_enum_type("status", &["a"]))));

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::MYSQL);

    assert_eq!(
        serialize_migration(&stmts, "mysql"),
        ["ALTER TABLE `tasks` CHANGE COLUMN `status` `status` ENUM('a') NOT NULL;"]
    );
}

#[test]
fn reorder_variants_sqlite() {
    let from = tasks_with_status(Some(Type::Enum(make_enum_type("status", &["a", "b"]))));
    let to = tasks_with_status(Some(Type::Enum(make_enum_type("status", &["b", "a"]))));

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::SQLITE);
    let sql = serialize_migration(&stmts, "sqlite");

    let create = sql.iter().find(|s| s.starts_with("CREATE TABLE")).unwrap();
    assert!(
        create.contains("CHECK (\"status\" IN ('b', 'a'))"),
        "got: {sql:?}"
    );
}

// --- PostgreSQL: converting a column to an enum casts through text ---

#[test]
fn text_to_enum_column_postgresql() {
    let from = tasks_with_status(Some(Type::Text));
    let to = tasks_with_status(Some(Type::Enum(make_enum_type("status", &["a", "b"]))));

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);

    assert_eq!(
        serialize_migration(&stmts, "postgresql"),
        [
            "CREATE TYPE \"status\" AS ENUM ('a', 'b');",
            "ALTER TABLE \"tasks\" ALTER COLUMN \"status\" TYPE \"status\" USING \"status\"::TEXT::\"status\";",
        ]
    );
}

#[test]
fn enum_to_text_column_postgresql() {
    let from = tasks_with_status(Some(Type::Enum(make_enum_type("status", &["a", "b"]))));
    let to = tasks_with_status(Some(Type::Text));

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);

    assert_eq!(
        serialize_migration(&stmts, "postgresql"),
        [
            "ALTER TABLE \"tasks\" ALTER COLUMN \"status\" TYPE TEXT;",
            "DROP TYPE \"status\";",
        ]
    );
}

#[test]
fn text_array_to_enum_array_column_postgresql() {
    let from = tasks_with_status(Some(Type::List(Box::new(Type::Text))));
    let to = tasks_with_status(Some(Type::List(Box::new(Type::Enum(make_enum_type(
        "status",
        &["a", "b"],
    ))))));

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);

    assert_eq!(
        serialize_migration(&stmts, "postgresql"),
        [
            "CREATE TYPE \"status\" AS ENUM ('a', 'b');",
            "ALTER TABLE \"tasks\" ALTER COLUMN \"status\" TYPE \"status\"[] USING \"status\"::TEXT[]::\"status\"[];",
        ]
    );
}

// --- Enum type names only matter where the database names types ---

fn rename_enum_type_statements(capability: &Capability, flavor: &str) -> Vec<String> {
    let from = tasks_with_status(Some(Type::Enum(make_enum_type("status", &["a", "b"]))));
    let to = tasks_with_status(Some(Type::Enum(make_enum_type("task_status", &["a", "b"]))));

    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, capability);
    serialize_migration(&stmts, flavor)
}

#[test]
fn rename_enum_type_is_noop_sqlite() {
    assert!(rename_enum_type_statements(&Capability::SQLITE, "sqlite").is_empty());
}

#[test]
fn rename_enum_type_is_noop_mysql() {
    assert!(rename_enum_type_statements(&Capability::MYSQL, "mysql").is_empty());
}

// --- PostgreSQL: enum type recreation alongside table and column renames ---

#[test]
fn recreate_enum_type_in_renamed_table_postgresql() {
    let table = |name, variants| Schema {
        tables: vec![make_table(
            0,
            name,
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(
                    0,
                    1,
                    "status",
                    Type::Enum(make_enum_type("status", variants)),
                ),
            ],
        )],
    };
    let from = table("tasks", &["a", "b"]);
    let to = table("jobs", &["b", "c"]);

    let mut hints = diff::RenameHints::new();
    hints.add_table_hint(TableId(0), TableId(0));
    let diff = diff::Schema::from(&from, &to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL);

    assert_eq!(
        serialize_migration(&stmts, "postgresql"),
        [
            "ALTER TYPE \"status\" RENAME TO \"_toasty_old_status\";",
            "CREATE TYPE \"status\" AS ENUM ('b', 'c');",
            "ALTER TABLE \"tasks\" RENAME TO \"jobs\";",
            "ALTER TABLE \"jobs\" ALTER COLUMN \"status\" TYPE \"status\" USING \"status\"::TEXT::\"status\";",
            "DROP TYPE \"_toasty_old_status\";",
        ]
    );
}

fn migrate_postgresql(from: &Schema, to: &Schema, hints: &diff::RenameHints) -> Vec<String> {
    let diff = diff::Schema::from(from, to, hints);
    serialize_migration(
        &MigrationStatement::from_diff(&diff, &Capability::POSTGRESQL),
        "postgresql",
    )
}

#[test]
fn rename_enum_type_with_its_column_postgresql() {
    let from = tasks_with_status(Some(Type::Enum(make_enum_type("status", &["a", "b"]))));
    let mut to = tasks_with_status(Some(Type::Enum(make_enum_type(
        "task_state",
        &["a", "b", "c"],
    ))));
    to.tables[0].columns[1].name = "state".to_string();

    let mut hints = diff::RenameHints::new();
    hints.add_column_hint(from.tables[0].columns[1].id, to.tables[0].columns[1].id);

    assert_eq!(
        migrate_postgresql(&from, &to, &hints),
        [
            "ALTER TYPE \"status\" RENAME TO \"task_state\";",
            "ALTER TYPE \"task_state\" ADD VALUE 'c';",
            "ALTER TABLE \"tasks\" RENAME COLUMN \"status\" TO \"state\";",
        ]
    );
}

#[test]
fn rename_enum_column_without_ddl_on_its_type_sqlite() {
    let from = tasks_with_status(Some(Type::Enum(make_enum_type("status", &["a", "b"]))));
    let mut to = tasks_with_status(Some(Type::Enum(make_enum_type("task_state", &["a", "b"]))));
    to.tables[0].columns[1].name = "state".to_string();

    let mut hints = diff::RenameHints::new();
    hints.add_column_hint(from.tables[0].columns[1].id, to.tables[0].columns[1].id);
    let diff = diff::Schema::from(&from, &to, &hints);

    assert_eq!(
        serialize_migration(
            &MigrationStatement::from_diff(&diff, &Capability::SQLITE),
            "sqlite"
        ),
        ["ALTER TABLE \"tasks\" RENAME COLUMN \"status\" TO \"state\";"]
    );
}

#[test]
fn recreate_extended_enum_type_a_column_converts_into_postgresql() {
    // PostgreSQL rejects a value that `ADD VALUE` added in the same
    // transaction, and `legacy` may already hold `b`.
    let status = |variants: &[&str]| Type::Enum(make_enum_type("status", variants));
    let schema = |status_ty, legacy_ty| Schema {
        tables: vec![make_table(
            0,
            "tasks",
            vec![
                make_column(0, 0, "id", Type::Integer(8)),
                make_column(0, 1, "status", status_ty),
                make_column(0, 2, "legacy", legacy_ty),
            ],
        )],
    };
    let from = schema(status(&["a"]), Type::Text);
    let to = schema(status(&["a", "b"]), status(&["a", "b"]));

    assert_eq!(
        migrate_postgresql(&from, &to, &diff::RenameHints::new()),
        [
            "ALTER TYPE \"status\" RENAME TO \"_toasty_old_status\";",
            "CREATE TYPE \"status\" AS ENUM ('a', 'b');",
            "ALTER TABLE \"tasks\" ALTER COLUMN \"status\" TYPE \"status\" USING \"status\"::TEXT::\"status\";",
            "ALTER TABLE \"tasks\" ALTER COLUMN \"legacy\" TYPE \"status\" USING \"legacy\"::TEXT::\"status\";",
            "DROP TYPE \"_toasty_old_status\";",
        ]
    );
}
