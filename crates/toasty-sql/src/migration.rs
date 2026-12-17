use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
};

use toasty_core::{
    Error, Result,
    driver::{Capability, Dialect},
    schema::{
        db::{Column, ColumnId, Index, IndexId, Migration, Schema, Table, TableId, Type, TypeEnum},
        diff,
    },
    stmt,
};

use crate::Serializer;
use crate::stmt::{
    AlterColumnChanges, AlterTable, AlterTableAction, CopySource, DropTable, Name, OnNull,
    Statement, WrapInList,
};

/// Returns `true` if `next` turns `previous`, a single value, into a list:
/// the migration carries each value over as a one-element list.
fn wraps_in_list(previous: &Column, next: &Column) -> bool {
    !matches!(previous.storage_ty, Type::List(_)) && matches!(next.storage_ty, Type::List(_))
}

/// The one-element list each value of `previous`, named `name` at this point
/// of the migration, becomes in `next`.
fn wrap_in_list(name: &str, previous: &Column, next: &Column) -> WrapInList {
    WrapInList {
        column: Name::from(name),
        element: previous.ty.clone(),
        on_null: previous.nullable.then_some(if next.nullable {
            OnNull::Null
        } else {
            OnNull::EmptyList
        }),
    }
}

/// Returns `true` if a JSON list column built by SQL from a column of type
/// `ty` holds the same JSON toasty writes for a list of `ty`.
fn json_list_element(ty: &stmt::Type) -> bool {
    matches!(
        ty,
        stmt::Type::String
            | stmt::Type::I8
            | stmt::Type::I16
            | stmt::Type::I32
            | stmt::Type::I64
            | stmt::Type::U8
            | stmt::Type::U16
            | stmt::Type::U32
    )
}

/// Rejects a change of a column of `table` between a list and a single value
/// whose data the migration cannot carry over. A single value becomes a
/// one-element list, which on MySQL and SQLite must hold values of its type;
/// a list never becomes a single value, which would lose every element but
/// one.
fn check_list_conversion(
    table: &str,
    previous: &Column,
    next: &Column,
    dialect: Dialect,
) -> Result<()> {
    let from_list = matches!(previous.storage_ty, Type::List(_));
    let to_list = matches!(next.storage_ty, Type::List(_));
    let column = format!("`{table}.{}`", next.name);
    if from_list && !to_list {
        return Err(Error::unsupported_feature(format!(
            "cannot migrate column {column} from a list to a single value, which would lose \
             every element but one; add a new column and move the data by hand"
        )));
    }
    if !from_list && to_list && dialect != Dialect::Postgresql {
        if next.ty != stmt::Type::List(Box::new(previous.ty.clone())) {
            return Err(Error::unsupported_feature(format!(
                "cannot migrate column {column} from {:?} to {:?}: a column only becomes a list \
                 of its own type",
                previous.ty, next.ty
            )));
        }
        if !json_list_element(&previous.ty) {
            return Err(Error::unsupported_feature(format!(
                "cannot migrate column {column} from {:?} to a list of it on {dialect:?}, \
                 which only converts strings and integers into a JSON list",
                previous.ty
            )));
        }
    }
    Ok(())
}

/// Rejects every column change of `schema_diff` that
/// [`check_list_conversion`] rejects.
fn check_list_conversions(schema_diff: &diff::Schema<'_>, dialect: Dialect) -> Result<()> {
    for table in schema_diff.tables() {
        let diff::Table::Alter { next, columns, .. } = table else {
            continue;
        };
        for item in columns {
            if let diff::Column::Alter {
                previous,
                next: column,
            } = item
            {
                check_list_conversion(&next.name, previous, column, dialect)?;
            }
        }
    }
    Ok(())
}

/// Returns `true` if `next` is `previous` under another name: same columns,
/// following column renames, in the same order and with the same options.
fn index_renamed_only(schema_diff: &diff::Schema<'_>, previous: &Index, next: &Index) -> bool {
    previous.unique == next.unique
        && previous.columns.len() == next.columns.len()
        && previous
            .columns
            .iter()
            .zip(&next.columns)
            .all(|(prev_col, next_col)| {
                prev_col.op == next_col.op
                    && prev_col.scope == next_col.scope
                    && schema_diff
                        .next_column(prev_col.column)
                        .is_some_and(|column| column.id == next_col.column)
            })
}

/// Returns `true` if `item` changes a column's type, nullability or
/// auto-increment in a way that needs column DDL, which SQLite only gets by
/// rebuilding the table.
fn changes_column_type(item: &diff::Column<'_>, enum_types: &EnumTypeChanges) -> bool {
    matches!(
        item,
        diff::Column::Alter { previous, next }
            if AlterColumnChanges::from_diff(&enum_types.current_column(previous, next), next)
                .has_type_change()
    )
}

/// The index DDL of one altered table, split by the phase of the migration
/// it runs in.
struct IndexChanges<'t> {
    /// Indices dropped before the table's column changes.
    dropped: Vec<&'t Index>,
    /// Indices that only change their name, renamed in place after every
    /// index drop of the migration, keyed by their table and id.
    renamed: Vec<Rename<(TableId, IndexId)>>,
    /// Indices created after every index drop and rename of the migration.
    created: Vec<&'t Index>,
}

impl<'t> IndexChanges<'t> {
    /// Splits `indices`, the index diff of the table that becomes `next` in
    /// `schema_diff`. With `rename_in_place`, an index that only changes its
    /// name is renamed rather than dropped and created, unless the table is
    /// `rebuilt`: that drops every index of the old table, so every index of
    /// `next` is created.
    fn new(
        schema_diff: &diff::Schema<'_>,
        next: &'t Table,
        indices: &[diff::Index<'t>],
        rename_in_place: bool,
        rebuilt: bool,
    ) -> Self {
        let mut changes = IndexChanges {
            dropped: Vec::new(),
            renamed: Vec::new(),
            created: Vec::new(),
        };
        for item in indices {
            match *item {
                diff::Index::Create(index) => changes.created.push(index),
                diff::Index::Drop(index) => changes.dropped.push(index),
                diff::Index::Alter {
                    previous: prev_index,
                    next: next_index,
                } if rename_in_place
                    && !rebuilt
                    && index_renamed_only(schema_diff, prev_index, next_index) =>
                {
                    changes.renamed.push(Rename::new(
                        (prev_index.on, prev_index.id),
                        &prev_index.name,
                        &next_index.name,
                    ));
                }
                diff::Index::Alter {
                    previous: prev_index,
                    next: next_index,
                } => {
                    changes.dropped.push(prev_index);
                    changes.created.push(next_index);
                }
            }
        }
        if rebuilt {
            changes.created = next
                .indices
                .iter()
                .filter(|index| !index.primary_key)
                .collect();
        }
        changes
    }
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

/// A rename of `item` from the name `from` to the name `to`.
struct Rename<T> {
    item: T,
    from: String,
    to: String,
}

impl<T> Rename<T> {
    fn new(item: T, from: &str, to: &str) -> Self {
        Rename {
            item,
            from: from.to_string(),
            to: to.to_string(),
        }
    }
}

/// Returns the first temporary name that `is_free` accepts.
fn temporary_name(is_free: impl Fn(&str) -> bool) -> String {
    (0..)
        .map(|n| format!("_toasty_tmp_{n}"))
        .find(|name| is_free(name))
        .expect("an unused temporary name")
}

/// Orders `renames` within one namespace so that no item takes a name that
/// another item still holds. Renames that form a cycle, such as a swap, move
/// one item to a temporary name first, which avoids every name in `taken`.
fn order_renames<T: Copy>(mut pending: Vec<Rename<T>>, taken: &HashSet<&str>) -> Vec<Rename<T>> {
    let mut steps = Vec::with_capacity(pending.len());
    while !pending.is_empty() {
        let free = pending
            .iter()
            .position(|rename| pending.iter().all(|other| other.from != rename.to));
        if let Some(position) = free {
            steps.push(pending.remove(position));
            continue;
        }

        let temporary = temporary_name(|name| {
            !taken.contains(name)
                && pending
                    .iter()
                    .all(|rename| rename.from != name && rename.to != name)
        });
        let rename = &mut pending[0];
        steps.push(Rename {
            item: rename.item,
            from: std::mem::replace(&mut rename.from, temporary.clone()),
            to: temporary,
        });
    }
    steps
}

/// PostgreSQL truncates longer identifiers.
const MAX_IDENTIFIER_BYTES: usize = 63;

/// The enum type DDL of a migration, which runs before any table change on
/// a database with named enum types.
struct EnumTypeChanges {
    named: bool,
    statements: Vec<Statement>,
    /// Types dropped once no column uses them any more.
    dropped: Vec<String>,
    /// Each previous type the statements change, keyed by its previous name,
    /// as they leave it.
    current: HashMap<String, TypeEnum>,
}

impl EnumTypeChanges {
    /// Returns `previous` with the enum type it stores as that type stands
    /// once the type changes ran. A database without named enum types does
    /// not see an enum's name, so it is taken from `next`.
    fn current_column(&self, previous: &Column, next: &Column) -> Column {
        let mut column = previous.clone();
        let current = match &mut column.storage_ty {
            Type::Enum(ty) => ty,
            Type::List(element) => match element.as_mut() {
                Type::Enum(ty) => ty,
                _ => return column,
            },
            _ => return column,
        };

        if !self.named {
            if let Some(next) = next.storage_ty.named_enum() {
                current.name.clone_from(&next.name);
            }
        } else if let Some(name) = &current.name
            && let Some(ty) = self.current.get(name)
        {
            *current = ty.clone();
        }
        column
    }

    /// Plans the DDL for the type diff. A type whose existing variants change
    /// is recreated: the old type is renamed aside, the new one created and
    /// the old one dropped once its columns are converted through text.
    /// PostgreSQL forbids using a value `ADD VALUE` added before the
    /// transaction commits, so a type that a column converts into is
    /// recreated rather than extended as well.
    fn new(schema_diff: &diff::Schema<'_>, capability: &Capability) -> Self {
        let mut changes = EnumTypeChanges {
            named: capability.named_enum_types,
            statements: Vec::new(),
            dropped: Vec::new(),
            current: HashMap::new(),
        };
        if !capability.named_enum_types {
            return changes;
        }

        let mut taken: HashSet<String> = [schema_diff.previous(), schema_diff.next()]
            .into_iter()
            .flat_map(|schema| &schema.tables)
            .flat_map(|table| {
                std::iter::once(table.name.clone()).chain(
                    table
                        .columns
                        .iter()
                        .filter_map(|column| column.storage_ty.named_enum()?.name.clone()),
                )
            })
            .collect();

        for item in schema_diff.types() {
            match item {
                diff::Type::Create(ty) => changes.push(Statement::create_enum_type(ty)),
                diff::Type::Rename { previous, next } => {
                    changes.push(Statement::rename_type(type_name(previous), type_name(next)));
                    changes
                        .current
                        .insert(type_name(previous).to_string(), next.clone());
                }
                diff::Type::ChangeVariants { previous, next }
                    if next.extends(previous) && !converted_into(schema_diff, previous, next) =>
                {
                    for variant in &next.variants[previous.variants.len()..] {
                        changes.push(Statement::alter_type_add_value(type_name(next), variant));
                    }
                    changes
                        .current
                        .insert(type_name(previous).to_string(), next.clone());
                }
                diff::Type::ChangeVariants { previous, next } => {
                    changes.recreate(previous, next, &mut taken)
                }
                diff::Type::Drop(ty) => changes.dropped.push(type_name(ty).to_string()),
            }
        }
        changes
    }

    fn push(&mut self, statement: Statement) {
        self.statements.push(statement);
    }

    /// Moves the type `next` is named after, `previous` before any rename,
    /// aside and creates `next` in its place.
    fn recreate(&mut self, previous: &TypeEnum, next: &TypeEnum, taken: &mut HashSet<String>) {
        let name = type_name(next);
        let aside = std::iter::once(format!("_toasty_old_{name}"))
            .chain((0..).map(|n| format!("_toasty_old_{n}")))
            .find(|aside| aside.len() <= MAX_IDENTIFIER_BYTES && !taken.contains(aside))
            .expect("an unused type name");
        taken.insert(aside.clone());

        self.push(Statement::rename_type(name, &aside));
        self.push(Statement::create_enum_type(next));
        self.current.insert(
            type_name(previous).to_string(),
            TypeEnum {
                name: Some(aside.clone()),
                variants: previous.variants.clone(),
            },
        );
        self.dropped.push(aside);
    }
}

fn type_name(ty: &TypeEnum) -> &str {
    ty.name.as_deref().expect("named enum type")
}

/// Returns `true` if an existing column converts from another type into
/// `next`, the enum type that `previous` becomes.
fn converted_into(schema_diff: &diff::Schema<'_>, previous: &TypeEnum, next: &TypeEnum) -> bool {
    let stores = |column: &Column, ty: &TypeEnum| {
        column
            .storage_ty
            .named_enum()
            .is_some_and(|stored| stored.name == ty.name)
    };

    schema_diff
        .tables()
        .iter()
        .filter_map(|table| match table {
            diff::Table::Alter { columns, .. } => Some(columns),
            _ => None,
        })
        .flatten()
        .any(|item| {
            matches!(
                item,
                diff::Column::Alter { previous: from, next: to }
                    if stores(to, next) && !stores(from, previous)
            )
        })
}

/// Generates the SQL [`Migration`] for a schema diff in the dialect named by
/// `capability.sql`. PostgreSQL gets one batch; other dialects get breakpoint
/// markers so drivers can execute one statement at a time.
///
/// Returns an error if the diff changes a column between a list and a single
/// value in a way that would lose or corrupt its data.
///
/// # Panics
///
/// Panics if `capability.sql` is `None`.
pub fn generate_migration(
    schema_diff: &diff::Schema<'_>,
    capability: &Capability,
) -> Result<Migration> {
    let dialect = capability
        .sql
        .expect("cannot generate a SQL migration for a non-SQL capability");
    check_list_conversions(schema_diff, dialect)?;

    let statements = MigrationStatement::from_diff(schema_diff, capability);

    let sql_strings: Vec<String> = statements
        .iter()
        .map(|stmt| Serializer::new(dialect, stmt.schema()).serialize(stmt.statement()))
        .collect();

    Ok(match dialect {
        Dialect::Postgresql => Migration::new_sql(sql_strings.join("\n")),
        Dialect::Sqlite | Dialect::Mysql | Dialect::MariaDb => {
            Migration::new_sql_with_breakpoints(&sql_strings)
        }
    })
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
    /// TYPE) are emitted before table changes, and columns are converted from
    /// their types as those changes leave them; unused types are dropped
    /// last. On databases that lack `ALTER COLUMN` support (e.g. SQLite),
    /// column type changes trigger a full table recreation sequence.
    ///
    /// # Panics
    ///
    /// Panics if the diff changes a column between a list and a single value
    /// in a way [`generate_migration`] rejects.
    pub fn from_diff(schema_diff: &'a diff::Schema<'a>, capability: &Capability) -> Vec<Self> {
        if let Some(dialect) = capability.sql
            && let Err(err) = check_list_conversions(schema_diff, dialect)
        {
            panic!("{err}");
        }

        let mut enum_types = EnumTypeChanges::new(schema_diff, capability);

        // Tables may reference newly created types.
        let mut result: Vec<Self> = std::mem::take(&mut enum_types.statements)
            .into_iter()
            .map(|statement| Self::new(statement, Cow::Borrowed(schema_diff.previous())))
            .collect();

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

        let renamed = Self::emit_table_renames(&mut result, schema_diff);

        // SQLite cannot rename an index, so it drops and creates it instead.
        let renames_indices = matches!(
            capability.sql,
            Some(Dialect::Postgresql | Dialect::Mysql | Dialect::MariaDb)
        );
        let mut renamed_indices = Vec::new();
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

            let schema = renamed.clone();

            let replace_primary_key = schema_diff.primary_key_changed(previous, next);
            let needs_recreation = !capability.schema_mutations.alter_column_type
                && (replace_primary_key
                    || columns
                        .iter()
                        .any(|item| changes_column_type(item, &enum_types)));
            let index_changes = IndexChanges::new(
                schema_diff,
                next,
                indices,
                renames_indices,
                needs_recreation,
            );

            // Drop indices before changing columns because they may reference
            // a column that is being removed or altered.
            for index in index_changes.dropped {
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
                Self::emit_column_changes(
                    &mut result,
                    schema,
                    previous,
                    columns,
                    capability,
                    &enum_types,
                    replace_primary_key.then_some(next),
                );

                if capability.schema_comments.table && previous.comment != next.comment {
                    result.push(Self::new(
                        Statement::set_table_comment(next.name.as_str(), next.comment.as_deref()),
                        Cow::Borrowed(schema_diff.next()),
                    ));
                }
            }

            renamed_indices.extend(index_changes.renamed);
            created_indices.extend(index_changes.created.into_iter().map(|index| {
                Self::new(
                    Statement::create_index(index),
                    Cow::Borrowed(schema_diff.next()),
                )
            }));
        }
        // Renames run once every index drop has freed its name and before
        // any create can claim one.
        Self::emit_index_renames(
            &mut result,
            schema_diff,
            renamed,
            renamed_indices,
            capability,
        );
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

        for type_name in &enum_types.dropped {
            result.push(Self::new(
                Statement::drop_type(type_name),
                Cow::Borrowed(schema_diff.next()),
            ));
        }

        result
    }

    /// Renames every renamed table, ordered so that no table takes a name
    /// another table still holds, and returns the previous schema with the
    /// new table names.
    fn emit_table_renames(
        result: &mut Vec<Self>,
        schema_diff: &'a diff::Schema<'a>,
    ) -> Cow<'a, Schema> {
        let renames = schema_diff
            .tables()
            .iter()
            .filter_map(|table| match table {
                diff::Table::Alter { previous, next, .. } if previous.name != next.name => {
                    Some(Rename::new(previous.id, &previous.name, &next.name))
                }
                _ => None,
            })
            .collect();
        let taken: HashSet<&str> = schema_diff
            .previous()
            .tables
            .iter()
            .chain(&schema_diff.next().tables)
            .map(|table| table.name.as_str())
            .collect();

        let mut schema = Cow::Borrowed(schema_diff.previous());
        for step in order_renames(renames, &taken) {
            result.push(Self::new(
                AlterTable {
                    name: Name::from(step.from.as_str()),
                    action: AlterTableAction::RenameTo(Name::from(step.to.as_str())),
                }
                .into(),
                Cow::Borrowed(schema_diff.previous()),
            ));
            schema.to_mut().table_mut(step.item).name = step.to;
        }
        schema
    }

    /// Renames the indices in `renames`, each keyed by its table and id,
    /// ordered so that none takes a name another index still holds: across
    /// the database on PostgreSQL, within the table on MySQL and MariaDB.
    fn emit_index_renames(
        result: &mut Vec<Self>,
        schema_diff: &'a diff::Schema<'a>,
        schema: Cow<'a, Schema>,
        renames: Vec<Rename<(TableId, IndexId)>>,
        capability: &Capability,
    ) {
        let taken: HashSet<&str> = schema_diff
            .previous()
            .tables
            .iter()
            .chain(&schema_diff.next().tables)
            .flat_map(|table| {
                std::iter::once(table.name.as_str())
                    .chain(table.indices.iter().map(|index| index.name.as_str()))
            })
            .collect();

        let mut namespaces: Vec<Vec<Rename<(TableId, IndexId)>>> = Vec::new();
        for rename in renames {
            let shared = capability.sql == Some(Dialect::Postgresql);
            match namespaces
                .iter_mut()
                .find(|namespace| shared || namespace[0].item.0 == rename.item.0)
            {
                Some(namespace) => namespace.push(rename),
                None => namespaces.push(vec![rename]),
            }
        }
        for step in namespaces
            .into_iter()
            .flat_map(|renames| order_renames(renames, &taken))
        {
            result.push(Self::new(
                Statement::rename_index(&step.from, &step.to, step.item.0),
                schema.clone(),
            ));
        }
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
        let column_mappings: Vec<(Name, CopySource)> = next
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
                let source = columns
                    .iter()
                    .find_map(|item| match item {
                        diff::Column::Alter {
                            previous: prev_col,
                            next: next_col,
                        } if next_col.id == col.id && wraps_in_list(prev_col, next_col) => Some(
                            CopySource::List(wrap_in_list(&prev_col.name, prev_col, next_col)),
                        ),
                        diff::Column::Alter {
                            previous: prev_col,
                            next: next_col,
                        } if next_col.id == col.id && prev_col.name != next_col.name => {
                            Some(CopySource::Column(Name::from(&prev_col.name[..])))
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| CopySource::Column(Name::from(&col.name[..])));
                (target_name, source)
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

    /// Emits the DDL for `columns` of `previous`'s table: drops first and adds
    /// last, so that a column may take the name of a dropped one and give its
    /// own to an added one, and renames in an order where no column takes a
    /// name another still holds.
    ///
    /// With `replaced_key`, the primary key is replaced by that table's after
    /// the renames and adds, whose new names it may use. Dropped columns of
    /// the old key wait until after the replacement, since dropping one would
    /// drop the key with it; one whose name a rename or added column takes
    /// moves to a temporary name first. The changes
    /// [`take_key_dependent_changes`] picks wait for the replacement as well.
    fn emit_column_changes(
        result: &mut Vec<Self>,
        schema: Cow<'a, Schema>,
        previous: &Table,
        columns: &[diff::Column<'_>],
        capability: &Capability,
        enum_types: &EnumTypeChanges,
        replaced_key: Option<&Table>,
    ) {
        let defer_key_dependent = replaced_key.is_some();
        let mut dropped = Vec::new();
        let mut dropped_after_key = Vec::new();
        let mut altered = Vec::new();
        let mut added = Vec::new();
        for item in columns {
            match item {
                diff::Column::Drop(column)
                    if defer_key_dependent && previous.primary_key.columns.contains(&column.id) =>
                {
                    dropped_after_key.push(*column)
                }
                diff::Column::Drop(column) => dropped.push(*column),
                diff::Column::Alter { previous, next } => altered.push((*previous, *next)),
                diff::Column::Add(column) => added.push(*column),
            }
        }

        for column in dropped {
            result.push(Self::new(Statement::drop_column(column), schema.clone()));
        }

        let (renamed, kept): (Vec<_>, Vec<_>) = altered
            .into_iter()
            .partition(|(previous, next)| previous.name != next.name);
        for (previous, next) in kept {
            Self::emit_column_alter(
                result,
                schema.clone(),
                &enum_types.current_column(previous, next),
                next,
                capability,
                defer_key_dependent,
            );
        }

        let claimed: HashSet<&str> = renamed
            .iter()
            .map(|(_, next)| next)
            .chain(&added)
            .map(|column| column.name.as_str())
            .collect();
        let held: HashSet<&str> = schema
            .table(previous.id)
            .columns
            .iter()
            .chain(added.iter().copied())
            .map(|column| column.name.as_str())
            .collect();
        let mut set_aside: Vec<(&Column, String)> = Vec::new();
        for column in dropped_after_key
            .iter()
            .filter(|column| claimed.contains(column.name.as_str()))
        {
            let temporary = temporary_name(|name| {
                !held.contains(name) && set_aside.iter().all(|(_, aside)| aside != name)
            });
            set_aside.push((column, temporary));
        }
        let taken: HashSet<&str> = held
            .iter()
            .copied()
            .chain(set_aside.iter().map(|(_, aside)| aside.as_str()))
            .collect();

        let moves: Vec<(&Column, Option<&Column>)> = renamed
            .iter()
            .map(|&(previous, next)| (previous, Some(next)))
            .chain(set_aside.iter().map(|&(column, _)| (column, None)))
            .collect();
        let renames = renamed
            .iter()
            .map(|(previous, next)| (previous.name.as_str(), next.name.as_str()))
            .chain(
                set_aside
                    .iter()
                    .map(|(column, aside)| (column.name.as_str(), aside.as_str())),
            )
            .enumerate()
            .map(|(i, (from, to))| Rename::new(i, from, to))
            .collect();
        for step in order_renames(renames, &taken) {
            let (previous, next) = moves[step.item];
            let current = Column {
                name: step.from,
                ..next.map_or_else(
                    || previous.clone(),
                    |next| enum_types.current_column(previous, next),
                )
            };
            match next {
                Some(next) if step.to == next.name => Self::emit_column_alter(
                    result,
                    schema.clone(),
                    &current,
                    next,
                    capability,
                    defer_key_dependent,
                ),
                _ => {
                    let changes = AlterColumnChanges {
                        new_name: Some(step.to),
                        new_ty: None,
                        new_not_null: None,
                        new_auto_increment: None,
                        new_comment: None,
                    };
                    result.push(Self::new(
                        Statement::alter_column(&current, changes, capability),
                        schema.clone(),
                    ));
                }
            }
        }

        for column in added {
            let column = Column {
                auto_increment: column.auto_increment && !defer_key_dependent,
                ..column.clone()
            };
            result.push(Self::new(
                Statement::add_column(previous.id, &column, capability),
                schema.clone(),
            ));
            if capability.schema_comments.column && column.comment.is_some() {
                let table_name = schema.table(previous.id).name.as_str();
                result.push(Self::new(
                    Statement::set_column_comment(table_name, &column, capability),
                    schema.clone(),
                ));
            }
        }

        let Some(next) = replaced_key else {
            return;
        };
        Self::emit_primary_key_replacement(
            result,
            schema.clone(),
            previous.id,
            next,
            columns,
            capability,
        );
        for column in dropped_after_key {
            let name = set_aside
                .iter()
                .find(|(aside, _)| aside.id == column.id)
                .map_or(&column.name, |(_, temporary)| temporary);
            let current = Column {
                name: name.clone(),
                ..column.clone()
            };
            result.push(Self::new(Statement::drop_column(&current), schema.clone()));
        }
    }

    /// Emits the DDL that turns `current`, the column as it exists at this
    /// point of the migration, into `next`. With `defer_key_dependent`, the
    /// changes [`take_key_dependent_changes`] picks are left out.
    fn emit_column_alter(
        result: &mut Vec<Self>,
        schema: Cow<'a, Schema>,
        current: &Column,
        next: &Column,
        capability: &Capability,
        defer_key_dependent: bool,
    ) {
        let mut changes = AlterColumnChanges::from_diff(current, next);
        if !capability.schema_comments.column {
            changes.new_comment = None;
        }
        if defer_key_dependent {
            take_key_dependent_changes(&mut changes);
        }
        if changes.new_ty.is_some() && wraps_in_list(current, next) {
            Self::emit_wrap_in_list(
                result,
                schema.clone(),
                current,
                next,
                &mut changes,
                capability,
            );
        }
        Self::push_alter_column(result, schema, current, changes, capability);
    }

    /// Emits the DDL that turns each value of `current` into a one-element
    /// list as `next` becomes a list column, taking from `changes` the type
    /// change it makes.
    ///
    /// PostgreSQL converts the values in the type change itself. MySQL first
    /// moves the column to text wide enough for any list, then stores each
    /// value's JSON list in it, which the type change parses.
    fn emit_wrap_in_list(
        result: &mut Vec<Self>,
        schema: Cow<'a, Schema>,
        current: &Column,
        next: &Column,
        changes: &mut AlterColumnChanges,
        capability: &Capability,
    ) {
        let list = wrap_in_list(&current.name, current, next);
        match capability.sql {
            Some(Dialect::Postgresql) => {
                let new_ty = changes.new_ty.take().expect("list column type");
                result.push(Self::new(
                    Statement::alter_column_into_list(current, new_ty, list, capability),
                    schema,
                ));
            }
            Some(Dialect::Mysql | Dialect::MariaDb) => {
                let as_text = AlterColumnChanges {
                    new_ty: Some(Type::Custom("LONGTEXT".to_string())),
                    ..AlterColumnChanges::default()
                };
                let table = Name::from(&schema.table(current.id.table).name);
                result.push(Self::new(
                    Statement::alter_column(current, as_text, capability),
                    schema.clone(),
                ));
                result.push(Self::new(
                    Statement::wrap_column_in_list(table, list),
                    schema,
                ));
            }
            Some(Dialect::Sqlite) | None => {
                unreachable!("SQLite rebuilds the table to change a column type")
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
