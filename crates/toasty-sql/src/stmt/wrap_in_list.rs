use super::{Name, Statement};

use toasty_core::stmt::Type;

/// An expression turning a column's value into a one-element list of it, for
/// a column that changes from a single value to a list of values.
///
/// Generates `ARRAY["c"]` on PostgreSQL, `JSON_ARRAY(`c`)` on MySQL and
/// `json_array("c")` on SQLite, wrapped in a `CASE` that maps NULL as
/// [`on_null`](Self::on_null) says when the column is nullable.
#[derive(Debug, Clone)]
pub struct WrapInList {
    /// The column holding the value.
    pub column: Name,

    /// The application type of the value, which picks the JSON form of the
    /// element where the list is stored as JSON.
    pub element: Type,

    /// What a NULL value becomes. `None` when the column holds no NULL.
    pub on_null: Option<OnNull>,
}

/// What a NULL value becomes when a column changes to a list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnNull {
    /// NULL stays NULL, for a nullable list column.
    Null,

    /// NULL becomes an empty list, for a list column that is NOT NULL.
    EmptyList,
}

/// A statement storing every value of a column as a one-element list of it.
///
/// Generates: `UPDATE "table" SET "c" = <WrapInList>`
#[derive(Debug, Clone)]
pub struct WrapColumnInList {
    /// The table holding the column.
    pub table: Name,

    /// The new value of the column.
    pub list: WrapInList,
}

impl Statement {
    /// Creates a statement that stores every value of `list.column` in
    /// `table` as a one-element list of it.
    pub fn wrap_column_in_list(table: Name, list: WrapInList) -> Self {
        WrapColumnInList { table, list }.into()
    }
}

impl From<WrapColumnInList> for Statement {
    fn from(value: WrapColumnInList) -> Self {
        Self::WrapColumnInList(value)
    }
}
