use super::Context;
use crate::schema::db;

use hashbrown::{HashMap, HashSet};

/// A single secondary index change between two table versions.
///
/// Computed by [`Index::diff`].
pub enum Index<'a> {
    /// A new index was created.
    Create(&'a db::Index),
    /// An existing index was dropped.
    Drop(&'a db::Index),
    /// An index was modified (name, columns, uniqueness, or other property changed).
    Alter {
        /// The index definition before the change.
        previous: &'a db::Index,
        /// The index definition after the change.
        next: &'a db::Index,
    },
}

impl<'a> Index<'a> {
    /// Computes the diff between the secondary indices of two index slices.
    /// Primary key indices belong to their table's key and are skipped, so an
    /// index that becomes the key is dropped, and one that stops being the
    /// key is created.
    ///
    /// Uses [`Context`] to resolve rename hints for both indices and columns.
    /// Indices matched by rename hint, or else by name unless a hint renames
    /// another index to it, are compared; unmatched indices in `previous`
    /// become drops, and unmatched indices in `next` become creates.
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
    /// assert!(diff::Index::diff(&cx, &[], &[]).is_empty());
    /// ```
    pub fn diff(cx: &Context<'a>, previous: &'a [db::Index], next: &'a [db::Index]) -> Vec<Self> {
        fn has_diff(cx: &Context<'_>, previous: &db::Index, next: &db::Index) -> bool {
            if previous.name != next.name
                || previous.columns.len() != next.columns.len()
                || previous.unique != next.unique
            {
                return true;
            }

            for (previous_col, next_col) in previous.columns.iter().zip(&next.columns) {
                if previous_col.op != next_col.op || previous_col.scope != next_col.scope {
                    return true;
                }

                if cx
                    .next_column(previous_col.column)
                    .is_none_or(|column| column.id != next_col.column)
                {
                    return true;
                }
            }

            false
        }

        let mut changes = vec![];
        let secondary = |index: &&'a db::Index| !index.primary_key;
        let mut create_ids: HashSet<_> = next.iter().filter(secondary).map(|to| to.id).collect();
        let next_map = HashMap::<&str, &'a db::Index>::from_iter(
            next.iter()
                .filter(secondary)
                .filter(|to| !cx.rename_hints().is_index_target(to.id))
                .map(|to| (to.name.as_str(), to)),
        );

        for previous in previous.iter().filter(secondary) {
            let next = match cx.rename_hints().get_index(previous.id) {
                Some(next_id) => Some(cx.next().index(next_id)).filter(secondary),
                None => next_map.get(previous.name.as_str()).copied(),
            };
            let Some(next) = next else {
                changes.push(Self::Drop(previous));
                continue;
            };

            create_ids.remove(&next.id);

            if has_diff(cx, previous, next) {
                changes.push(Self::Alter { previous, next });
            }
        }

        for index_id in create_ids {
            changes.push(Self::Create(cx.next().index(index_id)));
        }

        changes
    }
}
