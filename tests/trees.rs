//! Trees, scopes, depth limits and nesting on in-memory SQLite, after the PHP package's
//! `TreeTest`, `HasRecursiveRelationshipScopesTest` and `CollectionTest`.

#![allow(missing_docs)]

mod common;

use common::*;
use laravel_adjacency_list::{HasRecursiveRelationships, RecursiveScopes, to_tree, with_max_depth};

#[laravel::test(app = sqlite)]
async fn tree_starts_at_every_root() -> laravel::Result<()> {
    assert_eq!(
        ids(Category::tree(None)).await,
        (1..=11).collect::<Vec<_>>()
    );

    let nodes = Category::tree(None)?.depth_first().get_nodes().await?;
    let found: Vec<_> = nodes
        .iter()
        .map(|node| (node.model.id, node.depth))
        .collect();
    assert_eq!(
        found,
        [
            (1, 0),
            (2, 1),
            (5, 2),
            (8, 3),
            (3, 1),
            (4, 1),
            (7, 2),
            (10, 1),
            (11, 2),
            (6, 0),
            (9, 1)
        ]
    );
    assert_eq!(nodes[3].path, "1.2.5.8");
    assert_eq!(nodes[8].path, "1.10.11");
    Ok(())
}

#[laravel::test(app = sqlite)]
async fn tree_stops_at_the_max_depth() -> laravel::Result<()> {
    assert_eq!(ids(Category::tree(Some(0))).await, [1, 6]);
    assert_eq!(ids(Category::tree(Some(1))).await, [1, 2, 3, 4, 6, 9, 10]);
    Ok(())
}

#[laravel::test(app = sqlite)]
async fn breadth_first_orders_by_depth() -> laravel::Result<()> {
    let nodes = Category::tree(None)?
        .breadth_first()
        .order_by(Category::id)
        .get_nodes()
        .await?;
    let depths: Vec<i64> = nodes.iter().map(|node| node.depth).collect();
    assert_eq!(depths, [0, 0, 1, 1, 1, 1, 1, 2, 2, 2, 3]);
    assert_eq!(nodes[0].model.id, 1);
    assert_eq!(nodes[2].model.id, 2);
    Ok(())
}

#[laravel::test(app = sqlite)]
async fn tree_of_starts_at_the_constrained_nodes() -> laravel::Result<()> {
    let constraint = Category::query().filter(Category::id.is_in([2, 6]));
    let tree = Category::tree_of(constraint, None).await?;
    assert_eq!(ids(Ok(tree)).await, [2, 5, 6, 8, 9]);

    let limited = Category::tree_of(Category::query().filter(Category::id.eq(1)), Some(1)).await?;
    assert_eq!(ids(Ok(limited)).await, [1, 2, 3, 4, 10]);

    let missing = Category::tree_of(Category::query().filter(Category::id.eq(99)), None).await?;
    assert_eq!(ids(Ok(missing)).await, [] as [i64; 0]);

    let node = category(4).await;
    assert_eq!(ids(node.tree_of_node(None)).await, [4, 7]);
    Ok(())
}

#[laravel::test(app = sqlite)]
async fn with_max_depth_limits_the_recursion() -> laravel::Result<()> {
    let root = category(1).await;
    assert_eq!(
        ids(with_max_depth(1, || root.descendants())).await,
        [2, 3, 4, 10]
    );
    assert_eq!(
        ids(with_max_depth(2, || root.descendants())).await,
        [2, 3, 4, 5, 7, 10, 11]
    );

    let leaf = category(8).await;
    assert_eq!(ids(with_max_depth(-2, || leaf.ancestors())).await, [2, 5]);

    // The limit only applies inside the closure.
    assert_eq!(root.descendants()?.count().await?, 8);
    Ok(())
}

#[laravel::test(app = sqlite)]
async fn scopes_select_roots_leaves_and_parents() -> laravel::Result<()> {
    let query = || Category::query().order_by(Category::id);
    assert_eq!(ordered_ids(query().is_root()).await, [1, 6]);
    assert_eq!(
        ordered_ids(query().has_parent()).await,
        [2, 3, 4, 5, 7, 8, 9, 10, 11]
    );
    assert_eq!(ordered_ids(query().is_leaf()).await, [3, 7, 8, 9, 11]);
    assert_eq!(
        ordered_ids(query().doesnt_have_children()).await,
        [3, 7, 8, 9, 11]
    );
    assert_eq!(
        ordered_ids(query().has_children()).await,
        [1, 2, 4, 5, 6, 10]
    );

    // Scopes combine with recursive queries.
    let root = category(1).await;
    let leaves = root.descendants()?.is_leaf().order_by(Category::id);
    assert_eq!(ordered_ids(leaves).await, [3, 7, 8, 11]);
    Ok(())
}

#[laravel::test(app = sqlite)]
async fn to_tree_nests_the_models() -> laravel::Result<()> {
    let models = Category::tree(None)?.depth_first().get().await?;
    let tree = to_tree(models)?;
    assert_eq!(tree.len(), 2);
    assert_eq!(tree[0].model.id, 1);
    let children: Vec<i64> = tree[0].children.iter().map(|node| node.model.id).collect();
    assert_eq!(children, [2, 3, 4, 10]);
    assert_eq!(tree[0].children[0].children[0].children[0].model.id, 8);

    let json = serde_json::to_value(&tree).unwrap();
    assert_eq!(json[1]["id"], 6);
    assert_eq!(json[1]["children"][0]["id"], 9);
    assert_eq!(json[1]["children"][0]["children"], serde_json::json!([]));

    // A subtree nests under its own top: the models whose parent isn't listed are the roots.
    let subtree = to_tree(category(2).await.descendants()?.get().await?)?;
    assert_eq!(subtree.len(), 1);
    assert_eq!(subtree[0].model.id, 5);
    assert_eq!(subtree[0].children[0].model.id, 8);
    Ok(())
}

#[laravel::test(app = sqlite)]
async fn nodes_serialize_with_depth_and_path() -> laravel::Result<()> {
    let nodes = category(10)
        .await
        .descendants_and_self()?
        .depth_first()
        .get_nodes()
        .await?;
    let json = serde_json::to_value(&nodes).unwrap();
    assert_eq!(
        json,
        serde_json::json!([
            { "id": 10, "name": "Category 10", "parent_id": 1, "depth": 0, "path": "10" },
            { "id": 11, "name": "Category 11", "parent_id": 10, "depth": 1, "path": "10.11" },
        ])
    );
    Ok(())
}

#[laravel::test(app = sqlite)]
async fn eager_loads_and_relations_keep_working() -> laravel::Result<()> {
    // The recursive join keeps the model's own columns only.
    let models = category(1)
        .await
        .descendants()?
        .order_by(Category::id)
        .get()
        .await?;
    assert_eq!(models[0].name, "Category 2");
    assert_eq!(models[0].parent_id, Some(1));
    Ok(())
}
