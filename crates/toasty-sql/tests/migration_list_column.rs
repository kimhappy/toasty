//! Migrations that change a column between a single value and a list.

use toasty_core::{
    driver::Capability,
    schema::{
        db::{Column, ColumnId, IndexId, PrimaryKey, Schema, Table, TableId, Type},
        diff,
    },
    stmt as core_stmt,
};
use toasty_sql::{Serializer, migration::MigrationStatement};

fn column(index: usize, name: &str, ty: core_stmt::Type, storage_ty: Type) -> Column {
    Column {
        id: ColumnId {
            table: TableId(0),
            index,
        },
        name: name.to_string(),
        comment: None,
        ty,
        storage_ty,
        nullable: false,
        primary_key: index == 0,
        auto_increment: false,
        versionable: false,
    }
}

fn list_of(ty: core_stmt::Type) -> core_stmt::Type {
    core_stmt::Type::List(Box::new(ty))
}

/// The table `users` with an `id` key and the column `tags`.
fn users(tags: Column) -> Schema {
    let id = column(0, "id", core_stmt::Type::I64, Type::Integer(8));
    Schema {
        tables: vec![Table {
            id: TableId(0),
            name: "users".to_string(),
            comment: None,
            primary_key: PrimaryKey {
                columns: vec![id.id],
                index: IndexId {
                    table: TableId(0),
                    index: 0,
                },
            },
            columns: vec![id, tags],
            indices: vec![],
        }],
    }
}

fn single_text(nullable: bool) -> Column {
    Column {
        nullable,
        ..column(1, "tags", core_stmt::Type::String, Type::Text)
    }
}

fn text_list(nullable: bool) -> Column {
    Column {
        nullable,
        ..column(
            1,
            "tags",
            list_of(core_stmt::Type::String),
            Type::List(Box::new(Type::Text)),
        )
    }
}

/// Migrates `users` from `from` to `to`, telling the diff that `to` is
/// `from` under whatever name it has.
fn migrate(from: Column, to: Column, flavor: &str) -> Vec<String> {
    let mut hints = diff::RenameHints::new();
    hints.add_column_hint(from.id, to.id);
    let from = users(from);
    let to = users(to);
    let diff = diff::Schema::from(&from, &to, &hints);
    let capability = match flavor {
        "sqlite" => &Capability::SQLITE,
        "postgresql" => &Capability::POSTGRESQL,
        "mysql" => &Capability::MYSQL,
        _ => panic!("unknown flavor: {flavor}"),
    };
    MigrationStatement::from_diff(&diff, capability)
        .iter()
        .map(|ms| {
            let serializer = match flavor {
                "sqlite" => Serializer::sqlite(ms.schema()),
                "postgresql" => Serializer::postgresql(ms.schema()),
                _ => Serializer::mysql(ms.schema()),
            };
            serializer.serialize(ms.statement())
        })
        .collect()
}

/// The statement of a SQLite table rebuild that copies the rows over.
fn sqlite_copy(sql: &[String]) -> &str {
    sql.iter()
        .find(|stmt| stmt.starts_with("INSERT INTO"))
        .expect("table rebuild copies the rows")
}

#[test]
fn single_value_becomes_one_element_list_postgresql() {
    assert_eq!(
        migrate(single_text(false), text_list(false), "postgresql"),
        [r#"ALTER TABLE "users" ALTER COLUMN "tags" TYPE TEXT[] USING ARRAY["tags"];"#]
    );
}

#[test]
fn single_value_becomes_one_element_list_mysql() {
    assert_eq!(
        migrate(single_text(false), text_list(false), "mysql"),
        [
            "ALTER TABLE `users` CHANGE COLUMN `tags` `tags` LONGTEXT NOT NULL;",
            "UPDATE `users` SET `tags` = JSON_ARRAY(`tags`);",
            "ALTER TABLE `users` CHANGE COLUMN `tags` `tags` JSON NOT NULL;",
        ]
    );
}

#[test]
fn single_value_becomes_one_element_list_sqlite() {
    let sql = migrate(single_text(false), text_list(false), "sqlite");

    assert_eq!(
        sqlite_copy(&sql),
        r#"INSERT INTO "_toasty_new_users" ("id", "tags") SELECT "id", json_array("tags") FROM "users";"#
    );
}

#[test]
fn null_stays_null_in_a_nullable_list() {
    assert_eq!(
        migrate(single_text(true), text_list(true), "postgresql"),
        [
            r#"ALTER TABLE "users" ALTER COLUMN "tags" TYPE TEXT[] USING CASE WHEN "tags" IS NULL THEN NULL ELSE ARRAY["tags"] END;"#
        ]
    );
    assert_eq!(
        migrate(single_text(true), text_list(true), "mysql")[1],
        "UPDATE `users` SET `tags` = CASE WHEN `tags` IS NULL THEN NULL ELSE JSON_ARRAY(`tags`) END;"
    );
    assert_eq!(
        sqlite_copy(&migrate(single_text(true), text_list(true), "sqlite")),
        r#"INSERT INTO "_toasty_new_users" ("id", "tags") SELECT "id", CASE WHEN "tags" IS NULL THEN NULL ELSE json_array("tags") END FROM "users";"#
    );
}

#[test]
fn null_becomes_empty_list_in_a_required_list() {
    assert_eq!(
        migrate(single_text(true), text_list(false), "postgresql"),
        [
            r#"ALTER TABLE "users" ALTER COLUMN "tags" TYPE TEXT[] USING CASE WHEN "tags" IS NULL THEN '{}' ELSE ARRAY["tags"] END;"#,
            r#"ALTER TABLE "users" ALTER COLUMN "tags" SET NOT NULL;"#,
        ]
    );
    assert_eq!(
        migrate(single_text(true), text_list(false), "mysql"),
        [
            "ALTER TABLE `users` CHANGE COLUMN `tags` `tags` LONGTEXT;",
            "UPDATE `users` SET `tags` = CASE WHEN `tags` IS NULL THEN JSON_ARRAY() ELSE JSON_ARRAY(`tags`) END;",
            "ALTER TABLE `users` CHANGE COLUMN `tags` `tags` JSON NOT NULL;",
        ]
    );
    assert_eq!(
        sqlite_copy(&migrate(single_text(true), text_list(false), "sqlite")),
        r#"INSERT INTO "_toasty_new_users" ("id", "tags") SELECT "id", CASE WHEN "tags" IS NULL THEN json_array() ELSE json_array("tags") END FROM "users";"#
    );
}

#[test]
fn renamed_single_value_becomes_list_under_its_old_name_first() {
    let to = Column {
        name: "labels".to_string(),
        ..text_list(false)
    };

    assert_eq!(
        migrate(single_text(false), to.clone(), "postgresql"),
        [
            r#"ALTER TABLE "users" ALTER COLUMN "tags" TYPE TEXT[] USING ARRAY["tags"];"#,
            r#"ALTER TABLE "users" RENAME COLUMN "tags" TO "labels";"#,
        ]
    );
    assert_eq!(
        sqlite_copy(&migrate(single_text(false), to, "sqlite")),
        r#"INSERT INTO "_toasty_new_users" ("id", "labels") SELECT "id", json_array("tags") FROM "users";"#
    );
}

#[test]
fn integer_becomes_list_of_json_numbers_mysql() {
    let from = column(1, "tags", core_stmt::Type::I64, Type::Integer(8));
    let to = column(
        1,
        "tags",
        list_of(core_stmt::Type::I64),
        Type::List(Box::new(Type::Integer(8))),
    );

    assert_eq!(
        migrate(from, to, "mysql"),
        [
            "ALTER TABLE `users` CHANGE COLUMN `tags` `tags` LONGTEXT NOT NULL;",
            "UPDATE `users` SET `tags` = JSON_ARRAY(CAST(`tags` AS SIGNED));",
            "ALTER TABLE `users` CHANGE COLUMN `tags` `tags` JSON NOT NULL;",
        ]
    );
}

#[test]
#[should_panic(expected = "cannot migrate column `users.tags` from a list to a single value")]
fn list_never_becomes_a_single_value_postgresql() {
    migrate(text_list(false), single_text(false), "postgresql");
}

#[test]
#[should_panic(expected = "cannot migrate column `users.tags` from a list to a single value")]
fn list_never_becomes_a_single_value_mysql() {
    migrate(text_list(false), single_text(false), "mysql");
}

#[test]
#[should_panic(expected = "cannot migrate column `users.tags` from a list to a single value")]
fn list_never_becomes_a_single_value_sqlite() {
    migrate(text_list(false), single_text(false), "sqlite");
}

#[test]
#[should_panic(expected = "a column only becomes a list of its own type")]
fn single_value_never_becomes_a_list_of_another_type() {
    let to = column(
        1,
        "tags",
        list_of(core_stmt::Type::I64),
        Type::List(Box::new(Type::Integer(8))),
    );
    migrate(single_text(false), to, "mysql");
}

#[test]
fn single_value_becomes_a_list_of_another_type_postgresql() {
    let integer_list = |nullable| Column {
        nullable,
        ..column(
            1,
            "tags",
            list_of(core_stmt::Type::I64),
            Type::List(Box::new(Type::Integer(8))),
        )
    };

    assert_eq!(
        migrate(single_text(false), integer_list(false), "postgresql"),
        [r#"ALTER TABLE "users" ALTER COLUMN "tags" TYPE BIGINT[] USING ARRAY["tags"::BIGINT];"#]
    );
    assert_eq!(
        migrate(single_text(true), integer_list(true), "postgresql"),
        [
            r#"ALTER TABLE "users" ALTER COLUMN "tags" TYPE BIGINT[] USING CASE WHEN "tags" IS NULL THEN NULL ELSE ARRAY["tags"::BIGINT] END;"#
        ]
    );
    assert_eq!(
        migrate(single_text(true), integer_list(false), "postgresql"),
        [
            r#"ALTER TABLE "users" ALTER COLUMN "tags" TYPE BIGINT[] USING CASE WHEN "tags" IS NULL THEN '{}' ELSE ARRAY["tags"::BIGINT] END;"#,
            r#"ALTER TABLE "users" ALTER COLUMN "tags" SET NOT NULL;"#,
        ]
    );
}

#[test]
#[should_panic(expected = "only converts strings and integers into a JSON list")]
fn boolean_never_becomes_a_json_list() {
    let from = column(1, "tags", core_stmt::Type::Bool, Type::Boolean);
    let to = column(
        1,
        "tags",
        list_of(core_stmt::Type::Bool),
        Type::List(Box::new(Type::Boolean)),
    );
    migrate(from, to, "sqlite");
}

#[test]
fn boolean_becomes_a_native_array_postgresql() {
    let from = column(1, "tags", core_stmt::Type::Bool, Type::Boolean);
    let to = column(
        1,
        "tags",
        list_of(core_stmt::Type::Bool),
        Type::List(Box::new(Type::Boolean)),
    );

    assert_eq!(
        migrate(from, to, "postgresql"),
        [r#"ALTER TABLE "users" ALTER COLUMN "tags" TYPE BOOLEAN[] USING ARRAY["tags"];"#]
    );
}
