/// A database enum type with a set of allowed values.
///
/// - On PostgreSQL, this maps to a `CREATE TYPE <name> AS ENUM (...)` named type.
/// - On MySQL, this maps to an inline `ENUM('a', 'b', ...)` column type.
/// - On SQLite, this maps to `TEXT` with a `CHECK` constraint.
/// - On DynamoDB, this is stored as a plain string attribute.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TypeEnum {
    /// The type name used by PostgreSQL (`CREATE TYPE <name> AS ENUM`).
    /// The schema builder names every enum type, but only databases with
    /// named enum types use the name; MySQL inlines the variants and SQLite
    /// checks them with a `CHECK` constraint.
    pub name: Option<String>,
    /// Allowed values in declaration order.
    pub variants: Vec<EnumVariant>,
}

impl TypeEnum {
    /// Returns `true` if this type keeps every variant of `previous` in
    /// place and at most appends new ones.
    pub fn extends(&self, previous: &TypeEnum) -> bool {
        self.variants.starts_with(&previous.variants)
    }
}

/// A single variant in a database enum type.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct EnumVariant {
    /// The string label for this variant (e.g. `'low'`).
    pub name: String,
}
