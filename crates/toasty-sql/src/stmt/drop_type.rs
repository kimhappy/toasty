use super::Statement;

/// A `DROP TYPE` statement.
#[derive(Debug, Clone)]
pub struct DropType {
    /// The name of the type to drop.
    pub type_name: String,
}

impl Statement {
    /// Creates a `DROP TYPE <name>` statement.
    pub fn drop_type(type_name: &str) -> Self {
        DropType {
            type_name: type_name.to_string(),
        }
        .into()
    }
}

impl From<DropType> for Statement {
    fn from(value: DropType) -> Self {
        Self::DropType(value)
    }
}
