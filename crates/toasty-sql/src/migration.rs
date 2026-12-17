use std::{borrow::Cow, collections::HashSet};

use toasty_core::{
    driver::{Capability, Dialect},
    schema::{
        db::{Column, ColumnId, Index, Migration, Schema, Table, TableId, Type, TypeEnum},
        diff,
    },
};

use crate::Serializer;
use crate::stmt::{AlterColumnChanges, AlterTable, AlterTableAction, DropTable, Name, Statement};

/// Returns `true` if a named enum change is handled at the type level and
/// should not produce column-level DDL.
fn is_named_enum_type_only_change(
    previous: &Column,
    next: &Column,
    renamed_types: &HashSet<(&str, &str)>,
) -> bool {
    if previous.name != next.name
        || previous.comment != next.comment
        || previous.nullable != next.nullable
        || previous.primary_key != next.primary_key
        || previous.auto_increment != next.auto_increment
    {
        return false;
    }

    // A scalar ↔ array change is a real column type change, so both sides
    // must have the same shape.
    let same_shape = matches!(
        (&previous.storage_ty, &next.storage_ty),
        (Type::Enum(_), Type::Enum(_)) | (Type::List(_), Type::List(_))
    );

    if !same_shape {
        return false;
    }

    matches!(
        (
            previous.storage_ty.named_enum(),
            next.storage_ty.named_enum(),
        ),
        (
            Some(TypeEnum { name: Some(a), .. }),
            Some(TypeEnum { name: Some(b), .. }),
        ) if a == b || renamed_types.contains(&(a.as_str(), b.as_str()))
    )
}

/// Returns `true` if `item` changes a column's type, nullability or
/// auto-increment in a way that needs column DDL, which SQLite only gets by
/// rebuilding the table.
fn changes_column_type(
    item: &diff::Column<'_>,
    capability: &Capability,
    renamed_types: &HashSet<(&str, &str)>,
) -> bool {
    matches!(
        item,
        diff::Column::Alter { previous, next }
            if AlterColumnChanges::from_diff(previous, next).has_type_change()
                && !(capability.named_enum_types
                    && is_named_enum_type_only_change(previous, next, renamed_types))
    )
}

/// Takes out of `changes` and returns the ones that must wait until a
/// replaced primary key is in place: MySQL only allows auto-increment on a
/// keyed column, and no dialect lets a column of the old key become nullable.
fn take_key_dependent_changes(changes: &mut AlterColumnChanges) -> AlterColumnChanges {
    AlterColumnChanges {
        new_name: None,
        new_ty: None,
        new_not_null: changes.new_not_null.take_if(|not_null| !*not_null),
        new_auto_increment: changes
            .new_auto_increment
            .take_if(|auto_increment| *auto_increment),
        new_comment: None,
    }
}

/// Generates the SQL [`Migration`] for a schema diff in the dialect named by
/// `capability.sql`. PostgreSQL gets one batch; other dialects get breakpoint
/// markers so drivers can execute one statement at a time.
///
/// # Panics
///
/// Panics if `capability.sql` is `None`.
pub fn generate_migration(schema_diff: &diff::Schema<'_>, capability: &Capability) -> Migration {
    let dialect = capability
        .sql
        .expect("cannot generate a SQL migration for a non-SQL capability");

    let statements = MigrationStatement::from_diff(schema_diff, capability);

    let sql_strings: Vec<String> = statements
        .iter()
        .map(|stmt| Serializer::new(dialect, stmt.schema()).serialize(stmt.statement()))
        .collect();

    match dialect {
        Dialect::Postgresql => Migration::new_sql(sql_strings.join("\n")),
        Dialect::Sqlite | Dialect::Mysql | Dialect::MariaDb => {
            Migration::new_sql_with_breakpoints(&sql_strings)
        }
    }
}

/// A migration step pairing a DDL [`Statement`] with the [`Schema`] it applies against.
///
/// Each `MigrationStatement` carries a snapshot of the schema at the point where
/// the statement should be serialized. This is necessary because rename and
/// recreation operations modify the schema as they go.
pub struct MigrationStatement<'a> {
    statement: Statement,
    schema: Cow<'a, Schema>,
}

impl<'a> MigrationStatement<'a> {
    fn new(statement: Statement, schema: Cow<'a, Schema>) -> Self {
        MigrationStatement { statement, schema }
    }

    /// Generates migration statements from a [`diff::Schema`].
    ///
    /// Walks the diff's type, table, column, and index changes and produces
    /// the corresponding DDL statements. Type changes (CREATE TYPE, ALTER
    /// TYPE) are emitted before table changes. On databases that lack
    /// `ALTER COLUMN` support (e.g. SQLite), column type changes trigger a
    /// full table recreation sequence.
    pub fn from_diff(schema_diff: &'a diff::Schema<'a>, capability: &Capability) -> Vec<Self> {
        let mut result = Vec::new();
        let types_diff = schema_diff.types();
        let renamed_types: HashSet<(&str, &str)> = types_diff
            .iter()
            .filter_map(|item| match item {
                diff::Type::Rename { previous, next } => Some((
                    previous.name.as_deref().expect("named enum type"),
                    next.name.as_deref().expect("named enum type"),
                )),
                _ => None,
            })
            .collect();

        // Emit enum type changes before table changes (tables may reference
        // newly created types).
        if capability.named_enum_types {
            for item in types_diff.iter() {
                match item {
                    diff::Type::Create(ty) => {
                        result.push(Self::new(
                            Statement::create_enum_type(ty),
                            Cow::Borrowed(schema_diff.next()),
                        ));
                    }
                    diff::Type::Rename { previous, next } => {
                        result.push(Self::new(
                            Statement::rename_type(
                                previous.name.as_deref().expect("named enum type"),
                                next.name.as_deref().expect("named enum type"),
                            ),
                            Cow::Borrowed(schema_diff.previous()),
                        ));
                    }
                    diff::Type::AddVariants { ty, added } => {
                        let type_name = ty.name.as_deref().expect("named enum type");
                        for variant in added {
                            result.push(Self::new(
                                Statement::alter_type_add_value(type_name, variant),
                                Cow::Borrowed(schema_diff.next()),
                            ));
                        }
                    }
                }
            }
        }

        // Index names are unique across the whole database on SQLite and
        // PostgreSQL, so every table and index drop runs before any index is
        // created: a new index may reuse the name of one dropped elsewhere.
        let tables = schema_diff.tables();
        for table in tables {
            if let diff::Table::Drop(table) = table {
                result.push(Self::new(
                    Statement::drop_table(table),
                    Cow::Borrowed(schema_diff.previous()),
                ));
            }
        }

        let mut created_indices = Vec::new();
        for table in tables {
            let diff::Table::Alter {
                previous,
                next,
                columns,
                indices,
                ..
            } = table
            else {
                continue;
            };

            let mut schema = Cow::Borrowed(schema_diff.previous());
            if previous.name != next.name {
                result.push(Self::new(
                    Statement::alter_table_rename_to(previous, &next.name),
                    schema.clone(),
                ));
                schema.to_mut().table_mut(previous.id).name = next.name.clone();
            }

            // Check if any column alteration requires table recreation
            // (e.g. SQLite can't alter column type/nullability/auto_increment
            // or the primary key)
            let replace_primary_key = schema_diff.primary_key_changed(previous, next);
            let needs_recreation = !capability.schema_mutations.alter_column_type
                && (replace_primary_key
                    || columns
                        .iter()
                        .any(|item| changes_column_type(item, capability, &renamed_types)));

            // Drop existing indices before changing columns because they may
            // reference a column that is being removed or altered.
            let dropped = indices.iter().filter_map(|item| match item {
                diff::Index::Drop(index)
                | diff::Index::Alter {
                    previous: index, ..
                } => Some(*index),
                diff::Index::Create(_) => None,
            });
            for index in dropped {
                result.push(Self::new(Statement::drop_index(index), schema.clone()));
            }

            if needs_recreation {
                Self::emit_table_recreation(
                    &mut result,
                    schema,
                    previous,
                    next,
                    columns,
                    capability,
                );
            } else {
                // A replaced key may cover columns that are added or renamed
                // here, and dropping a column of the old key would drop the key
                // with it, so the key is replaced between the two.
                let (dropped_columns, changed_columns): (Vec<_>, Vec<_>) = columns
                    .iter()
                    .partition(|item| replace_primary_key && matches!(item, diff::Column::Drop(_)));
                Self::emit_column_changes(
                    &mut result,
                    schema.clone(),
                    previous.id,
                    changed_columns,
                    capability,
                    &renamed_types,
                    replace_primary_key,
                );
                if replace_primary_key {
                    Self::emit_primary_key_replacement(
                        &mut result,
                        schema.clone(),
                        previous.id,
                        next,
                        columns,
                        capability,
                    );
                }
                Self::emit_column_changes(
                    &mut result,
                    schema,
                    previous.id,
                    dropped_columns,
                    capability,
                    &renamed_types,
                    false,
                );

                if capability.schema_comments.table && previous.comment != next.comment {
                    result.push(Self::new(
                        Statement::set_table_comment(next.name.as_str(), next.comment.as_deref()),
                        Cow::Borrowed(schema_diff.next()),
                    ));
                }
            }

            // Create new indices after the column changes so they reference
            // the next schema's column definitions. Recreating the table
            // drops every index of the old table with it, so then all
            // secondary indices are created again, not only changed ones.
            let created: Vec<&Index> = if needs_recreation {
                next.indices
                    .iter()
                    .filter(|index| !index.primary_key)
                    .collect()
            } else {
                indices
                    .iter()
                    .filter_map(|item| match item {
                        diff::Index::Create(index) | diff::Index::Alter { next: index, .. } => {
                            Some(*index)
                        }
                        diff::Index::Drop(_) => None,
                    })
                    .collect()
            };
            for index in created {
                created_indices.push(Self::new(
                    Statement::create_index(index),
                    Cow::Borrowed(schema_diff.next()),
                ));
            }
        }
        result.append(&mut created_indices);

        for table in tables {
            if let diff::Table::Create(table) = table {
                result.push(Self::new(
                    Statement::create_table(table, capability),
                    Cow::Borrowed(schema_diff.next()),
                ));
                if capability.schema_comments.table
                    && let Some(comment) = table.comment.as_deref()
                {
                    result.push(Self::new(
                        Statement::set_table_comment(table.name.as_str(), Some(comment)),
                        Cow::Borrowed(schema_diff.next()),
                    ));
                }
                if capability.schema_comments.column {
                    for column in &table.columns {
                        if column.comment.is_some() {
                            result.push(Self::new(
                                Statement::set_column_comment(
                                    table.name.as_str(),
                                    column,
                                    capability,
                                ),
                                Cow::Borrowed(schema_diff.next()),
                            ));
                        }
                    }
                }
                for index in &table.indices {
                    if index.primary_key {
                        continue; // PK indices are created as part of CREATE TABLE
                    }
                    result.push(Self::new(
                        Statement::create_index(index),
                        Cow::Borrowed(schema_diff.next()),
                    ));
                }
            }
        }
        result
    }

    fn emit_table_recreation(
        result: &mut Vec<Self>,
        schema: Cow<'a, Schema>,
        previous: &Table,
        next: &Table,
        columns: &[diff::Column<'_>],
        capability: &Capability,
    ) {
        let current_name = schema.table(previous.id).name.clone();
        let temp_name = format!("_toasty_new_{}", current_name);

        // 1. PRAGMA foreign_keys = OFF
        result.push(Self::new(
            Statement::pragma_disable_foreign_keys(),
            schema.clone(),
        ));

        // 2. CREATE TABLE temp with new schema
        let temp_schema = {
            let mut s = schema.as_ref().clone();
            let t = s.table_mut(next.id);
            t.name = temp_name.clone();
            t.columns = next.columns.clone();
            t.primary_key = next.primary_key.clone();
            s
        };
        result.push(Self::new(
            Statement::create_table(next, capability),
            Cow::Owned(temp_schema),
        ));

        // 3. INSERT INTO temp SELECT ... FROM current
        let column_mappings: Vec<(Name, Name)> = next
            .columns
            .iter()
            .filter(|col| {
                // Skip added columns (no source data)
                !columns
                    .iter()
                    .any(|item| matches!(item, diff::Column::Add(c) if c.id == col.id))
            })
            .map(|col| {
                let target_name = Name::from(&col.name[..]);
                // Check if this column was renamed
                let source_name = columns
                    .iter()
                    .find_map(|item| match item {
                        diff::Column::Alter {
                            previous: prev_col,
                            next: next_col,
                        } if next_col.id == col.id && prev_col.name != next_col.name => {
                            Some(Name::from(&prev_col.name[..]))
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| Name::from(&col.name[..]));
                (target_name, source_name)
            })
            .collect();

        result.push(Self::new(
            Statement::copy_table(
                Name::from(current_name.as_str()),
                Name::from(temp_name.as_str()),
                column_mappings,
            ),
            schema.clone(),
        ));

        // 4. DROP TABLE current
        result.push(Self::new(
            DropTable {
                name: Name::from(current_name.as_str()),
                if_exists: false,
            }
            .into(),
            schema.clone(),
        ));

        // 5. ALTER TABLE temp RENAME TO current
        result.push(Self::new(
            AlterTable {
                name: Name::from(temp_name.as_str()),
                action: AlterTableAction::RenameTo(Name::from(current_name.as_str())),
            }
            .into(),
            schema.clone(),
        ));

        if capability.schema_comments.table
            && let Some(comment) = next.comment.as_deref()
        {
            result.push(Self::new(
                Statement::set_table_comment(current_name.as_str(), Some(comment)),
                schema.clone(),
            ));
        }
        if capability.schema_comments.column {
            for column in &next.columns {
                if column.comment.is_some() {
                    result.push(Self::new(
                        Statement::set_column_comment(current_name.as_str(), column, capability),
                        schema.clone(),
                    ));
                }
            }
        }

        // 6. PRAGMA foreign_keys = ON
        result.push(Self::new(
            Statement::pragma_enable_foreign_keys(),
            schema.clone(),
        ));
    }

    /// Replaces the primary key of `next`'s table, the table `table` of the
    /// current schema, already renamed along with its columns, then applies
    /// the changes [`take_key_dependent_changes`] held back.
    fn emit_primary_key_replacement(
        result: &mut Vec<Self>,
        schema: Cow<'a, Schema>,
        table: TableId,
        next: &Table,
        columns: &[diff::Column<'_>],
        capability: &Capability,
    ) {
        result.push(Self::new(
            Statement::alter_table_replace_primary_key(
                &next.name,
                next.primary_key
                    .columns
                    .iter()
                    .map(|&id| next.column(id).name.as_str()),
            ),
            schema.clone(),
        ));

        for item in columns {
            let (current, deferred) = match item {
                diff::Column::Alter {
                    previous,
                    next: col_next,
                } => {
                    let deferred = take_key_dependent_changes(&mut AlterColumnChanges::from_diff(
                        previous, col_next,
                    ));
                    let current = Column {
                        id: previous.id,
                        nullable: col_next.nullable && deferred.new_not_null.is_none(),
                        auto_increment: col_next.auto_increment
                            && deferred.new_auto_increment.is_none(),
                        ..(*col_next).clone()
                    };
                    (current, deferred)
                }
                diff::Column::Add(column) => {
                    let mut changes = AlterColumnChanges::from_diff(
                        &Column {
                            auto_increment: false,
                            ..(*column).clone()
                        },
                        column,
                    );
                    let current = Column {
                        id: ColumnId { table, ..column.id },
                        auto_increment: false,
                        ..(*column).clone()
                    };
                    (current, take_key_dependent_changes(&mut changes))
                }
                diff::Column::Drop(_) => continue,
            };
            Self::push_alter_column(result, schema.clone(), &current, deferred, capability);
        }
    }

    /// Emits the DDL for `columns`. With `defer_key_dependent`, the changes
    /// [`take_key_dependent_changes`] picks are held back, for
    /// [`Self::emit_primary_key_replacement`] to apply once the key is replaced.
    fn emit_column_changes<'c>(
        result: &mut Vec<Self>,
        schema: Cow<'a, Schema>,
        table: TableId,
        columns: impl IntoIterator<Item = &'c diff::Column<'c>>,
        capability: &Capability,
        renamed_types: &HashSet<(&str, &str)>,
        defer_key_dependent: bool,
    ) {
        for item in columns {
            match item {
                diff::Column::Add(column) => {
                    let column = Column {
                        auto_increment: column.auto_increment && !defer_key_dependent,
                        ..(*column).clone()
                    };
                    result.push(Self::new(
                        Statement::add_column(table, &column, capability),
                        schema.clone(),
                    ));
                    if capability.schema_comments.column && column.comment.is_some() {
                        let table_name = schema.table(table).name.as_str();
                        result.push(Self::new(
                            Statement::set_column_comment(table_name, &column, capability),
                            schema.clone(),
                        ));
                    }
                }
                diff::Column::Drop(column) => {
                    result.push(Self::new(Statement::drop_column(column), schema.clone()));
                }
                diff::Column::Alter {
                    previous,
                    next: col_next,
                } => {
                    // Skip column-level DDL for named enum changes handled by
                    // ALTER TYPE.
                    if capability.named_enum_types
                        && is_named_enum_type_only_change(previous, col_next, renamed_types)
                    {
                        continue;
                    }

                    let mut changes = AlterColumnChanges::from_diff(previous, col_next);
                    if !capability.schema_comments.column {
                        changes.new_comment = None;
                    }
                    if defer_key_dependent {
                        take_key_dependent_changes(&mut changes);
                    }
                    Self::push_alter_column(result, schema.clone(), previous, changes, capability);
                }
            }
        }
    }

    /// Emits `changes` to `current`, in one statement where the dialect
    /// alters several column properties at once.
    fn push_alter_column(
        result: &mut Vec<Self>,
        schema: Cow<'a, Schema>,
        current: &Column,
        changes: AlterColumnChanges,
        capability: &Capability,
    ) {
        if changes.is_empty() {
            return;
        }

        let changes = if capability.schema_mutations.alter_column_properties_atomic {
            vec![changes]
        } else {
            changes.split()
        };

        for changes in changes {
            result.push(Self::new(
                Statement::alter_column(current, changes, capability),
                schema.clone(),
            ));
        }
    }

    /// Returns the DDL statement for this migration step.
    pub fn statement(&self) -> &Statement {
        &self.statement
    }

    /// Returns the schema snapshot this statement should be serialized against.
    pub fn schema(&self) -> &Schema {
        &self.schema
    }
}
