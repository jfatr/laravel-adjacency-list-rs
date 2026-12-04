//! Models with their depth and path, and nested trees.

use std::collections::HashMap;

use laravel::db::{AnyRow, FromRow, Value};
use serde::Serialize;

use crate::recursive::{HasRecursiveRelationships, is_null};

/// The alias of the depth column that [`get_nodes`](crate::RecursiveScopes::get_nodes) reads.
pub(crate) const DEPTH: &str = "laravel_node_depth";
/// The alias of the path column that [`get_nodes`](crate::RecursiveScopes::get_nodes) reads.
pub(crate) const PATH: &str = "laravel_node_path";

/// A model of a recursive query with its depth and path, which PHP adds to the model as the
/// `depth` and `path` attributes. It serializes as the model's fields plus `depth` and `path`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Node<M> {
    /// The model.
    #[serde(flatten)]
    pub model: M,
    /// 0 for the anchor, negative for ancestors, positive for descendants.
    pub depth: i64,
    /// The local keys from the anchor to the model, joined by the path separator.
    pub path: String,
}

impl<M: FromRow> FromRow for Node<M> {
    fn from_row(row: &AnyRow) -> laravel::Result<Self> {
        Ok(Self {
            model: M::from_row(row)?,
            depth: row.try_get(DEPTH)?,
            path: row.try_get(PATH)?,
        })
    }
}

/// A model with its children, as PHP's `Collection::toTree()` nests them. It serializes as the
/// model's fields plus a `children` array.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TreeNode<M> {
    /// The model.
    #[serde(flatten)]
    pub model: M,
    /// The children found in the same list, in the list's order.
    pub children: Vec<TreeNode<M>>,
}

/// Nest `models` into trees: each model goes under the model of the list whose local key is its
/// parent key. The models whose parent isn't in the list are the roots. Order is kept, so a
/// [`depth_first`](crate::RecursiveScopes::depth_first) or ordered list nests in that order.
///
/// # Errors
///
/// Fails with [`Error::UnknownColumn`](crate::Error::UnknownColumn) when a key isn't a column of
/// the model.
pub fn to_tree<M: HasRecursiveRelationships>(models: Vec<M>) -> laravel::Result<Vec<TreeNode<M>>> {
    let mut locals = Vec::with_capacity(models.len());
    let mut parents = Vec::with_capacity(models.len());
    for model in &models {
        locals.push(key(&model.local_key_value()?));
        parents.push(key(&model.parent_key_value()?));
    }
    let index: HashMap<&str, usize> = locals
        .iter()
        .enumerate()
        .filter_map(|(position, key)| Some((key.as_deref()?, position)))
        .collect();

    let mut children: Vec<Vec<usize>> = vec![Vec::new(); models.len()];
    let mut roots = Vec::new();
    for (position, parent) in parents.iter().enumerate() {
        match parent.as_deref().and_then(|parent| index.get(parent)) {
            Some(&owner) if owner != position => children[owner].push(position),
            _ => roots.push(position),
        }
    }

    let mut slots: Vec<Option<M>> = models.into_iter().map(Some).collect();
    Ok(roots
        .into_iter()
        .map(|root| nest(root, &children, &mut slots))
        .collect())
}

/// A key as `to_tree` compares it, `None` for NULL: integers by value whatever their width (an
/// `i32` key matches an `i64` parent key, as in SQL), text, UUIDs and ULIDs by their text, and
/// any other value by its debug form.
fn key(value: &Value<'_>) -> Option<String> {
    if is_null(value) {
        return None;
    }
    Some(match value {
        Value::SmallInteger(Some(value)) => format!("int:{value}"),
        Value::Integer(Some(value)) => format!("int:{value}"),
        Value::BigInteger(Some(value)) => format!("int:{value}"),
        Value::UnsignedInteger(Some(value)) => format!("int:{value}"),
        Value::Text(Some(value)) => format!("text:{value}"),
        Value::Uuid(Some(value)) => format!("text:{value}"),
        Value::Ulid(Some(value)) => format!("text:{value}"),
        other => format!("{other:?}"),
    })
}

fn nest<M>(position: usize, children: &[Vec<usize>], slots: &mut [Option<M>]) -> TreeNode<M> {
    let model = slots[position]
        .take()
        .unwrap_or_else(|| unreachable!("each model is nested once: a tree has no cycles"));
    TreeNode {
        model,
        children: children[position]
            .iter()
            .map(|&child| nest(child, children, slots))
            .collect(),
    }
}
