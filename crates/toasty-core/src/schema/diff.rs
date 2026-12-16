//! Schema-diff types.
//!
//! Compares two [`db::Schema`](super::db::Schema) versions and produces
//! structured changes consumed by drivers to generate migrations.
//!
//! # Examples
//!
//! ```ignore
//! use toasty_core::schema::{db, diff};
//!
//! let previous = db::Schema::default();
//! let next = db::Schema::default();
//! let hints = diff::RenameHints::new();
//! let d = diff::Schema::from(&previous, &next, &hints);
//! assert!(d.is_empty());
//! ```

mod column;
mod index;
mod schema;
mod table;
mod ty;

pub use column::Column;
pub use index::Index;
pub use schema::Schema;
pub use table::Table;
pub use ty::Type;

use hashbrown::HashMap;

use crate::schema::db::{self, ColumnId, IndexId, Schema as DbSchema, TableId};

/// Hints that tell the diff algorithm which schema items were renamed.
///
/// Without rename hints, a renamed table/column/index appears as a drop
/// followed by a create. Adding a hint maps the old ID to the new ID so
/// the diff produces an alter instead.
///
/// # Examples
///
/// ```ignore
/// use toasty_core::schema::{db::TableId, diff};
///
/// let mut hints = diff::RenameHints::new();
/// hints.add_table_hint(TableId(0), TableId(1));
/// ```
#[derive(Default)]
pub struct RenameHints {
    tables: HashMap<TableId, TableId>,
    columns: HashMap<ColumnId, ColumnId>,
    indices: HashMap<IndexId, IndexId>,
}

impl RenameHints {
    /// Creates an empty set of rename hints.
    pub fn new() -> Self {
        Self::default()
    }

    /// Records that the table previously identified by `from` is now identified by `to`.
    pub fn add_table_hint(&mut self, from: TableId, to: TableId) {
        self.tables.insert(from, to);
    }

    /// Records that the column previously identified by `from` is now identified by `to`.
    pub fn add_column_hint(&mut self, from: ColumnId, to: ColumnId) {
        self.columns.insert(from, to);
    }

    /// Records that the index previously identified by `from` is now identified by `to`.
    pub fn add_index_hint(&mut self, from: IndexId, to: IndexId) {
        self.indices.insert(from, to);
    }

    /// Returns the new [`TableId`] if a rename hint exists for `from`.
    pub fn get_table(&self, from: TableId) -> Option<TableId> {
        self.tables.get(&from).copied()
    }

    /// Returns the new [`ColumnId`] if a rename hint exists for `from`.
    pub fn get_column(&self, from: ColumnId) -> Option<ColumnId> {
        self.columns.get(&from).copied()
    }

    /// Returns the new [`IndexId`] if a rename hint exists for `from`.
    pub(super) fn get_index(&self, from: IndexId) -> Option<IndexId> {
        self.indices.get(&from).copied()
    }

    /// Returns `true` if a rename hint renames some table to `to`.
    fn is_table_target(&self, to: TableId) -> bool {
        self.tables.values().any(|&target| target == to)
    }

    /// Returns `true` if a rename hint renames some column to `to`.
    fn is_column_target(&self, to: ColumnId) -> bool {
        self.columns.values().any(|&target| target == to)
    }

    /// Returns `true` if a rename hint renames some index to `to`.
    pub(super) fn is_index_target(&self, to: IndexId) -> bool {
        self.indices.values().any(|&target| target == to)
    }
}

/// Shared context passed to all diff computations.
///
/// Holds references to both the previous and next [`db::Schema`](super::db::Schema)
/// versions and the [`RenameHints`] that guide rename detection.
///
/// # Examples
///
/// ```ignore
/// use toasty_core::schema::{db, diff};
///
/// let previous = db::Schema::default();
/// let next = db::Schema::default();
/// let hints = diff::RenameHints::new();
/// let cx = diff::Context::new(&previous, &next, &hints);
/// assert!(cx.next().tables.is_empty());
/// ```
pub struct Context<'a> {
    previous: &'a DbSchema,
    next: &'a DbSchema,

    rename_hints: &'a RenameHints,
}

impl<'a> Context<'a> {
    /// Returns the rename hints for this diff.
    pub(super) fn rename_hints(&self) -> &'a RenameHints {
        self.rename_hints
    }

    /// Creates a new diff context from the previous schema, the next schema,
    /// and the rename hints that map old IDs to new IDs.
    pub fn new(previous: &'a DbSchema, next: &'a DbSchema, rename_hints: &'a RenameHints) -> Self {
        Self {
            previous,
            next,
            rename_hints,
        }
    }

    /// Returns the schema after the change.
    pub fn next(&self) -> &'a DbSchema {
        self.next
    }

    /// Returns the table of the next schema that the table `id` of the
    /// previous schema becomes: the one a rename hint names, or else the one
    /// of the same name unless a hint renames another table to it.
    fn next_table(&self, id: TableId) -> Option<&'a db::Table> {
        if let Some(next_id) = self.rename_hints.get_table(id) {
            return Some(self.next.table(next_id));
        }

        let name = &self.previous.table(id).name;
        self.next
            .tables
            .iter()
            .find(|table| table.name == *name && !self.rename_hints.is_table_target(table.id))
    }

    /// Returns the column of the next schema that the column `id` of the
    /// previous schema becomes, matched within its table like
    /// [`Self::next_table`] matches tables.
    fn next_column(&self, id: ColumnId) -> Option<&'a db::Column> {
        if let Some(next_id) = self.rename_hints.get_column(id) {
            return Some(self.next.column(next_id));
        }

        let name = &self.previous.column(id).name;
        self.next_table(id.table)?
            .columns
            .iter()
            .find(|column| column.name == *name && !self.rename_hints.is_column_target(column.id))
    }

    /// Returns `true` if the primary key of `next` covers other columns, or
    /// the same columns in another order, than the one of `previous`.
    fn primary_key_changed(&self, previous: &db::Table, next: &db::Table) -> bool {
        let previous_key = previous
            .primary_key
            .columns
            .iter()
            .map(|&id| self.next_column(id).map(|column| column.id));
        let next_key = next.primary_key.columns.iter().copied().map(Some);

        !previous_key.eq(next_key)
    }
}
