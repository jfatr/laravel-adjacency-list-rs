//! Models with their depth and path, and nested trees.

use std::cell::Cell;
use std::collections::HashMap;

use laravel::db::{FromRow, Row, Value};
use serde::{Serialize, Serializer, ser::Error as _};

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
    fn from_row(row: &Row) -> laravel::Result<Self> {
        Ok(Self {
            model: M::from_row(row)?,
            depth: row.try_get(DEPTH)?,
            path: row.try_get(PATH)?,
        })
    }
}

/// A model with its children, as PHP's `Collection::toTree()` nests them. It serializes as the
/// model's fields plus a `children` array.
///
/// Serializing stops at 512 levels with a serializer error, as PHP's `json_encode` stops at its
/// default depth of 512 instead of exhausting the stack.
///
/// Dropping, cloning, comparing and formatting a `TreeNode` go down one call per level, so a tree
/// tens of thousands of levels deep can exhaust a thread's stack in any of them. [`to_tree`]
/// itself builds the tree without recursion. To free a tree that deep, take its levels apart
/// first, for example with [`std::mem::take`] on `children`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TreeNode<M> {
    /// The model.
    #[serde(flatten)]
    pub model: M,
    /// The children found in the same list, in the list's order.
    #[serde(serialize_with = "serialize_children")]
    pub children: Vec<TreeNode<M>>,
}

/// The most levels of [`TreeNode`] that serialize, as PHP's `json_encode` default depth.
const MAX_SERIALIZE_DEPTH: usize = 512;

thread_local! {
    /// The levels of [`TreeNode`] the current thread is serializing.
    static SERIALIZE_DEPTH: Cell<usize> = const { Cell::new(0) };
}

/// Restores the serializing depth when a level is done, also on an error or a panic.
struct DepthGuard;

impl Drop for DepthGuard {
    fn drop(&mut self) {
        SERIALIZE_DEPTH.with(|depth| depth.set(depth.get() - 1));
    }
}

fn serialize_children<M: Serialize, S: Serializer>(
    children: &[TreeNode<M>],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let level = SERIALIZE_DEPTH.with(|depth| {
        let level = depth.get() + 1;
        depth.set(level);
        level
    });
    let _guard = DepthGuard;
    if level > MAX_SERIALIZE_DEPTH {
        return Err(S::Error::custom(format!(
            "a tree deeper than {MAX_SERIALIZE_DEPTH} levels can't be serialized"
        )));
    }
    children.serialize(serializer)
}

/// Nest `models` into trees: each model goes under the model of the list whose local key is its
/// parent key. The models whose parent isn't in the list are the roots. Order is kept, so a
/// [`depth_first`](crate::RecursiveScopes::depth_first) or ordered list nests in that order.
///
/// Building the tree uses no recursion, whatever its depth. Serializing it stops at 512 levels,
/// and dropping, cloning, comparing or formatting it recurses once per level: see [`TreeNode`].
///
/// # Errors
///
/// Fails with [`Error::UnknownColumn`](crate::Error::UnknownColumn) when a key isn't a column of
/// the model.
pub fn to_tree<M: HasRecursiveRelationships>(models: Vec<M>) -> laravel::Result<Vec<TreeNode<M>>> {
    let mut index = HashMap::with_capacity(models.len());
    let mut parents = Vec::with_capacity(models.len());
    for (position, model) in models.iter().enumerate() {
        if let Some(local) = key(&model.local_key_value()?) {
            index.insert(local, position);
        }
        parents.push(key(&model.parent_key_value()?));
    }

    let mut children: Vec<Vec<usize>> = vec![Vec::new(); models.len()];
    let mut roots = Vec::new();
    for (position, parent) in parents.into_iter().enumerate() {
        match parent.as_ref().and_then(|parent| index.get(parent)) {
            Some(&owner) if owner != position => children[owner].push(position),
            _ => roots.push(position),
        }
    }

    drop(index);

    // Walk in post-order on the heap so a long chain does not exhaust the
    // call stack while building (the derives of `TreeNode` still recurse
    // when the caller drops or clones the result). Finished siblings occupy the tail of a scratch stack in their
    // original order; the returned roots get a vector of their own exact size.
    let mut slots: Vec<Option<M>> = models.into_iter().map(Some).collect();
    let mut trees = Vec::with_capacity(roots.len());
    let mut finished: Vec<TreeNode<M>> = Vec::new();
    let mut pending = Vec::new();
    for root in roots {
        pending.push((root, false));
        while let Some((position, visited)) = pending.pop() {
            let descendants = &children[position];
            if !visited && !descendants.is_empty() {
                pending.push((position, true));
                pending.extend(descendants.iter().rev().map(|&child| (child, false)));
                continue;
            }
            let model = slots[position]
                .take()
                .unwrap_or_else(|| unreachable!("each model is nested once: a tree has no cycles"));
            let nested = finished
                .drain(finished.len() - descendants.len()..)
                .collect();
            finished.push(TreeNode {
                model,
                children: nested,
            });
        }
        trees.push(
            finished
                .pop()
                .unwrap_or_else(|| unreachable!("a finished walk leaves its root")),
        );
    }
    Ok(trees)
}

#[derive(Eq, Hash, PartialEq)]
enum Key {
    Integer(i128),
    Text(String),
    Other(String),
}

/// A key as `to_tree` compares it, `None` for NULL: integers by value whatever their width (an
/// `i32` key matches an `i64` parent key, as in SQL), text, UUIDs and ULIDs by their text, and
/// any other value by its debug form.
fn key(value: &Value<'_>) -> Option<Key> {
    if is_null(value) {
        return None;
    }
    Some(match value {
        Value::SmallInteger(Some(value)) => Key::Integer((*value).into()),
        Value::Integer(Some(value)) => Key::Integer((*value).into()),
        Value::BigInteger(Some(value)) => Key::Integer((*value).into()),
        Value::UnsignedInteger(Some(value)) => Key::Integer((*value).into()),
        Value::Text(Some(value)) => Key::Text(value.to_string()),
        Value::Uuid(Some(value)) => Key::Text(value.to_string()),
        Value::Ulid(Some(value)) => Key::Text(value.to_string()),
        other => Key::Other(format!("{other:?}")),
    })
}
