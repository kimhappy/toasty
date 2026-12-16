use super::{Context, RenameHints, Table, Type};
use crate::schema::db;

/// The top-level diff between two database schemas.
///
/// Contains a [`Tables`] describing created, dropped, and altered tables.
/// Constructed via [`Schema::from`].
///
/// # Examples
///
/// ```ignore
/// use toasty_core::schema::{db, diff};
///
/// let previous = db::Schema::default();
/// let next = db::Schema::default();
/// let hints = diff::RenameHints::new();
/// let d = diff::Schema::from(&previous, &next, &hints);
/// assert!(d.is_empty());
/// ```
pub struct Schema<'a> {
    cx: Context<'a>,
    tables: Vec<Table<'a>>,
}

impl<'a> Schema<'a> {
    /// Computes the diff between two schemas, using the provided rename hints.
    pub fn from(from: &'a db::Schema, to: &'a db::Schema, rename_hints: &'a RenameHints) -> Self {
        let cx = Context::new(from, to, rename_hints);
        let tables = Table::diff(&cx, &from.tables, &to.tables);
        Self { cx, tables }
    }

    /// Computes the enum type diff between the two schemas.
    pub fn types(&self) -> Vec<Type<'a>> {
        Type::diff(self.previous(), self.next())
    }

    /// Returns the table-level diff.
    pub fn tables(&self) -> &[Table<'a>] {
        &self.tables
    }

    /// Returns `true` if no tables were created, dropped, or altered.
    pub fn is_empty(&self) -> bool {
        self.tables.is_empty()
    }

    /// Returns the column of the next schema that the column `id` of the
    /// previous schema becomes, following renames, or `None` if it is dropped
    /// along with or without its table.
    pub fn next_column(&self, id: db::ColumnId) -> Option<&'a db::Column> {
        self.cx.next_column(id)
    }

    /// Returns `true` if the primary key of `next` covers other columns, or
    /// the same columns in another order, than the one of `previous`, the
    /// table it was before the change, following renames.
    pub fn primary_key_changed(&self, previous: &db::Table, next: &db::Table) -> bool {
        self.cx.primary_key_changed(previous, next)
    }

    /// Returns the schema before the change.
    pub fn previous(&self) -> &'a db::Schema {
        self.cx.previous
    }

    /// Returns the schema after the change.
    pub fn next(&self) -> &'a db::Schema {
        self.cx.next
    }
}
