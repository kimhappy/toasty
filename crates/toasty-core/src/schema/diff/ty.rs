use super::Schema;
use crate::schema::db;

use hashbrown::HashSet;
use indexmap::IndexMap;

/// A single change to a named enum type between two schema versions.
///
/// Enum types are not top-level schema objects — they are embedded in column
/// definitions. Diffing schemas collects named `TypeEnum` types by scanning
/// columns in both schemas.
pub enum Type<'a> {
    /// A new named enum type must be created.
    Create(&'a db::TypeEnum),

    /// An existing named enum type is renamed without changing its identity.
    Rename {
        /// The enum type before the rename.
        previous: &'a db::TypeEnum,
        /// The enum type after the rename.
        next: &'a db::TypeEnum,
    },

    /// A named enum type is no longer used by any column and must be dropped.
    Drop(&'a db::TypeEnum),

    /// The variants of an existing named enum type changed. When `next`
    /// [extends](db::TypeEnum::extends) `previous`, new variants were only
    /// appended; otherwise, existing ones were removed, reordered or renamed.
    ///
    /// Follows the [`Rename`](Self::Rename) of a type that is renamed as well.
    ChangeVariants {
        /// The enum type before the change, under its name before any rename.
        previous: &'a db::TypeEnum,
        /// The enum type after the change.
        next: &'a db::TypeEnum,
    },
}

impl<'a> Type<'a> {
    /// Computes the enum type diff between two schemas.
    ///
    /// Collects all named `TypeEnum` types from column definitions in both
    /// schemas. A new name is a rename when the same columns, following
    /// table and column renames, use the type in both schemas; otherwise, it
    /// creates a distinct type. A previous type that no column uses any more,
    /// and that was not renamed, is dropped.
    pub(super) fn diff(schema: &Schema<'a>) -> Vec<Self> {
        let prev_types = collect_named_enums(schema.previous());
        let next_types = collect_named_enums(schema.next());
        let same_columns = |previous: &NamedEnum<'_>, next: &NamedEnum<'_>| {
            previous.columns.len() == next.columns.len()
                && previous.columns.iter().all(|&(id, list)| {
                    schema
                        .next_column(id)
                        .is_some_and(|column| next.columns.contains(&(column.id, list)))
                })
        };

        let mut changes = Vec::new();
        let mut renamed = HashSet::new();

        for (name, next_type) in &next_types {
            match prev_types.get(name) {
                None => {
                    let rename = prev_types.iter().find(|(previous_name, previous_type)| {
                        !next_types.contains_key(*previous_name)
                            && !renamed.contains(*previous_name)
                            && same_columns(previous_type, next_type)
                            && next_type.ty.extends(previous_type.ty)
                    });

                    if let Some((previous_name, previous_type)) = rename {
                        changes.push(Self::Rename {
                            previous: previous_type.ty,
                            next: next_type.ty,
                        });
                        renamed.insert(*previous_name);
                        variant_changes(&mut changes, previous_type.ty, next_type.ty);
                    } else {
                        changes.push(Self::Create(next_type.ty));
                    }
                }
                Some(previous_type) => {
                    variant_changes(&mut changes, previous_type.ty, next_type.ty)
                }
            }
        }

        changes.extend(
            prev_types
                .iter()
                .filter(|(name, _)| !next_types.contains_key(*name) && !renamed.contains(*name))
                .map(|(_, previous_type)| Self::Drop(previous_type.ty)),
        );

        changes
    }
}

struct NamedEnum<'a> {
    ty: &'a db::TypeEnum,
    /// The columns using the type, and whether each stores a list of it.
    columns: HashSet<(db::ColumnId, bool)>,
}

/// Collects the named enum types `schema` uses, in the order their first
/// column declares them.
fn collect_named_enums(schema: &db::Schema) -> IndexMap<&str, NamedEnum<'_>> {
    let mut result = IndexMap::new();
    for table in &schema.tables {
        for column in &table.columns {
            if let Some(type_enum) = column.storage_ty.named_enum()
                && let Some(name) = &type_enum.name
            {
                result
                    .entry(name.as_str())
                    .or_insert_with(|| NamedEnum {
                        ty: type_enum,
                        columns: HashSet::new(),
                    })
                    .columns
                    .insert((column.id, matches!(column.storage_ty, db::Type::List(_))));
            }
        }
    }
    result
}

fn variant_changes<'a>(
    changes: &mut Vec<Type<'a>>,
    previous: &'a db::TypeEnum,
    next: &'a db::TypeEnum,
) {
    if previous.variants != next.variants {
        changes.push(Type::ChangeVariants { previous, next });
    }
}
