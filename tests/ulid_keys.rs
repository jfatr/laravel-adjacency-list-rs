//! A tree on ULID keys. laravel-rust 0.4 stores, binds and displays a `Ulid` in lowercase, so the
//! literal in the recursive expression must be lowercase too, or the anchor misses its own rows.

#![allow(missing_docs)]

mod common;

use common::*;
use laravel::model::create;
use laravel_adjacency_list::{HasRecursiveRelationships, RecursiveScopes, to_tree};

/// `root ── child ── leaf`, created by the model, which generates the keys.
async fn chain() -> laravel::Result<[UlidNode; 3]> {
    let root = create!(UlidNode { parent_id: None }).await?;
    let child = create!(UlidNode {
        parent_id: Some(root.id)
    })
    .await?;
    let leaf = create!(UlidNode {
        parent_id: Some(child.id)
    })
    .await?;
    Ok([root, child, leaf])
}

fn keys(nodes: &[UlidNode]) -> Vec<String> {
    nodes.iter().map(|node| node.id.to_string()).collect()
}

#[laravel::test(app = app)]
async fn recursion_follows_ulid_keys() -> laravel::Result<()> {
    let [root, child, leaf] = chain().await?;
    let ancestors = leaf
        .ancestors()?
        .order_by(UlidNode::depth_column())
        .get()
        .await?;
    // Ancestors have negative depths: the root (-2) comes before the child (-1).
    assert_eq!(
        keys(&ancestors),
        [root.id.to_string(), child.id.to_string()]
    );

    let nodes = root
        .descendants_and_self()?
        .depth_first()
        .get_nodes()
        .await?;
    let found: Vec<_> = nodes
        .iter()
        .map(|node| (node.model.id.to_string(), node.depth, node.path.clone()))
        .collect();
    let (root, child, leaf) = (
        root.id.to_string(),
        child.id.to_string(),
        leaf.id.to_string(),
    );
    assert_eq!(
        found,
        [
            (root.clone(), 0, root.clone()),
            (child.clone(), 1, format!("{root}.{child}")),
            (leaf.clone(), 2, format!("{root}.{child}.{leaf}")),
        ]
    );
    // Stored keys, and so paths, are lowercase.
    assert!(
        found
            .iter()
            .all(|(_, _, path)| *path == path.to_lowercase())
    );
    Ok(())
}

#[laravel::test(app = app)]
async fn ulid_trees_nest() -> laravel::Result<()> {
    let [root, child, leaf] = chain().await?;
    let tree = to_tree(root.descendants_and_self()?.get().await?)?;
    assert_eq!(tree.len(), 1);
    assert_eq!(tree[0].model.id, root.id);
    assert_eq!(tree[0].children[0].model.id, child.id);
    assert_eq!(tree[0].children[0].children[0].model.id, leaf.id);
    Ok(())
}
