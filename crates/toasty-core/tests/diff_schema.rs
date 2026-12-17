use toasty_core::schema::{
    db::{
        Column, ColumnId, EnumVariant, IndexId, PrimaryKey, Schema, Table, TableId, Type, TypeEnum,
    },
    diff,
};
use toasty_core::stmt;

fn status(variants: &[&str]) -> Type {
    Type::Enum(TypeEnum {
        name: Some("status".to_string()),
        variants: variants
            .iter()
            .map(|name| EnumVariant {
                name: name.to_string(),
            })
            .collect(),
    })
}

fn column(index: usize, name: &str, storage_ty: Type) -> Column {
    Column {
        id: ColumnId {
            table: TableId(0),
            index,
        },
        name: name.to_string(),
        comment: None,
        ty: stmt::Type::String,
        storage_ty,
        nullable: false,
        primary_key: false,
        auto_increment: false,
        versionable: false,
    }
}

fn schema(columns: Vec<Column>) -> Schema {
    Schema {
        tables: vec![Table {
            id: TableId(0),
            name: "users".to_string(),
            comment: None,
            columns,
            primary_key: PrimaryKey {
                columns: vec![],
                index: IndexId {
                    table: TableId(0),
                    index: 0,
                },
            },
            indices: vec![],
        }],
    }
}

#[test]
fn enum_type_rename_follows_a_column_rename() {
    let previous = schema(vec![column(0, "state", status(&["active"]))]);
    let mut next = schema(vec![column(0, "status", status(&["active"]))]);
    if let Type::Enum(ty) = &mut next.tables[0].columns[0].storage_ty {
        ty.name = Some("account_status".to_string());
    }
    let mut hints = diff::RenameHints::new();
    hints.add_column_hint(
        previous.tables[0].columns[0].id,
        next.tables[0].columns[0].id,
    );
    let d = diff::Schema::from(&previous, &next, &hints);

    assert!(matches!(
        d.types().as_slice(),
        [diff::Type::Rename { previous, next }]
            if previous.name.as_deref() == Some("status")
                && next.name.as_deref() == Some("account_status")
    ));
}
