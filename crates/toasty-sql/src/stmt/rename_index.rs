use super::{Name, Statement};

use toasty_core::schema::db::TableId;

/// A statement to rename a SQL index: `ALTER INDEX ... RENAME TO ...` on
/// PostgreSQL, `ALTER TABLE ... RENAME INDEX ... TO ...` on MySQL and MariaDB.
/// SQLite cannot rename an index.
#[derive(Debug, Clone)]
pub struct RenameIndex {
    /// Current name of the index.
    pub name: Name,

    /// New name of the index.
    pub new_name: Name,

    /// Table the index belongs to. MySQL requires it.
    pub on: TableId,
}

impl Statement {
    /// Renames the index `name` on the table `on` to `new_name`.
    pub fn rename_index(name: &str, new_name: &str, on: TableId) -> Self {
        RenameIndex {
            name: Name::from(name),
            new_name: Name::from(new_name),
            on,
        }
        .into()
    }
}

impl From<RenameIndex> for Statement {
    fn from(value: RenameIndex) -> Self {
        Self::RenameIndex(value)
    }
}
