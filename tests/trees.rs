//! Trees, scopes, depth limits and nesting on in-memory SQLite or the server of `common::app`,
//! after the PHP package's `TreeTest`, `HasRecursiveRelationshipScopesTest` and `CollectionTest`.

#![allow(missing_docs)]

mod common;

use common::*;
use laravel::db::{self, Builder, values};
use laravel::model::{create, model};
use laravel_adjacency_list::{HasRecursiveRelationships, RecursiveScopes, to_tree, with_max_depth};

#[laravel::test(app = app)]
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

#[laravel::test(app = app)]
async fn tree_stops_at_the_max_depth() -> laravel::Result<()> {
    assert_eq!(ids(Category::tree(Some(0))).await, [1, 6]);
    assert_eq!(ids(Category::tree(Some(1))).await, [1, 2, 3, 4, 6, 9, 10]);
    Ok(())
}

#[laravel::test(app = app)]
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

#[laravel::test(app = app)]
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

#[laravel::test(app = app)]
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
    // PHP's operator: a zero limit stops ancestors at the parent.
    assert_eq!(ids(with_max_depth(0, || leaf.ancestors())).await, [5]);

    // `tree_of` reads the limit when it is called, although it is awaited after the closure.
    let constraint = Category::query().filter(Category::id.eq(1));
    let limited = with_max_depth(1, || Category::tree_of(constraint, None)).await?;
    assert_eq!(ids(Ok(limited)).await, [1, 2, 3, 4, 10]);

    // The limit only applies inside the closure.
    assert_eq!(root.descendants()?.count().await?, 8);
    Ok(())
}

#[laravel::test(app = app)]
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

#[laravel::test(app = app)]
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

#[laravel::test(app = app)]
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

#[laravel::test(app = app)]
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

/// A tree on a signed key, which `categories` can't hold on MySQL.
#[model]
pub struct SignedNode {
    pub id: i64,
    pub parent_id: Option<i64>,
}

impl HasRecursiveRelationships for SignedNode {
    fn new_query() -> Builder<Self> {
        SignedNode::query()
    }
}

#[laravel::test(app = app)]
async fn negative_integer_keys_sort_as_numbers() -> laravel::Result<()> {
    db::table("signed_nodes")
        .insert([
            values! { id: 1, parent_id: None::<i64> },
            values! { id: -2, parent_id: 1 },
            values! { id: -10, parent_id: 1 },
            values! { id: 3, parent_id: 1 },
        ])
        .await?;
    let root = SignedNode::query().find(1).await?.unwrap();
    let nodes = root
        .descendants_and_self()?
        .depth_first()
        .get_nodes()
        .await?;
    let found: Vec<_> = nodes
        .iter()
        .map(|node| (node.model.id, node.path.as_str()))
        .collect();
    assert_eq!(found, [(1, "1"), (-10, "1.-10"), (-2, "1.-2"), (3, "1.3")]);
    Ok(())
}

/// A tree whose key is an `i32` and whose parent key is an `i64`.
#[model]
pub struct Narrow {
    pub id: i32,
    pub parent_id: Option<i64>,
}

impl HasRecursiveRelationships for Narrow {
    fn new_query() -> Builder<Self> {
        Narrow::query()
    }
}

#[laravel::test(app = app)]
async fn to_tree_matches_keys_of_different_integer_widths() -> laravel::Result<()> {
    let parent = create!(Narrow { parent_id: None }).await?;
    create!(Narrow {
        parent_id: Some(i64::from(parent.id)),
    })
    .await?;
    let tree = to_tree(Narrow::query().order_by(Narrow::id).get().await?)?;
    assert_eq!(tree.len(), 1);
    assert_eq!(tree[0].model.id, parent.id);
    assert_eq!(tree[0].children.len(), 1);
    Ok(())
}

#[laravel::test(app = app)]
async fn deep_child_first_chain_nests_without_recursive_calls() -> laravel::Result<()> {
    let template = category(1).await;
    let models = (1..=10_000)
        .rev()
        .map(|id| {
            let mut model = template.clone();
            model.id = id;
            model.parent_id = (id > 1).then_some(id - 1);
            model
        })
        .collect();
    let mut level = to_tree(models)?;
    // Consume iteratively too. Dropping a nested Vec normally recurses.
    for expected in 1..=10_000 {
        assert_eq!(level.len(), 1);
        let node = level.pop().unwrap();
        assert_eq!(node.model.id, expected);
        level = node.children;
    }
    assert!(level.is_empty());
    Ok(())
}

#[laravel::test(app = app)]
async fn wide_tree_keeps_no_room_for_its_children_in_the_roots() -> laravel::Result<()> {
    let template = category(1).await;
    let models: Vec<_> = (1..=10_001)
        .map(|id| {
            let mut model = template.clone();
            model.id = id;
            model.parent_id = (id > 1).then_some(1);
            model
        })
        .collect();
    let tree = to_tree(models)?;
    assert_eq!(tree.len(), 1);
    assert_eq!(tree[0].children.len(), 10_000);
    assert_eq!(tree[0].children.capacity(), 10_000);
    assert!(
        tree.capacity() < 10_000,
        "the roots reserve room for {} nodes",
        tree.capacity()
    );
    Ok(())
}

/// A chain of `depth` models under model 1, parent first.
async fn chain(depth: i64) -> Vec<Category> {
    let template = category(1).await;
    (1..=depth)
        .map(|id| {
            let mut model = template.clone();
            model.id = id;
            model.parent_id = (id > 1).then_some(id - 1);
            model
        })
        .collect()
}

/// Serializes `tree` to JSON on a thread with a 2 MiB stack, as a Tokio worker has.
fn to_json_on_small_stack(
    tree: &[laravel_adjacency_list::TreeNode<Category>],
) -> Result<serde_json::Value, String> {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(2 * 1024 * 1024)
            .spawn_scoped(scope, || {
                serde_json::to_value(tree).map_err(|error| error.to_string())
            })
            .unwrap()
            .join()
            .unwrap()
    })
}

/// Drops a chain one level at a time: dropping a nested `Vec` recurses once per level.
fn drop_chain(mut level: Vec<laravel_adjacency_list::TreeNode<Category>>) {
    while let Some(node) = level.pop() {
        level = node.children;
    }
}

#[laravel::test(app = app)]
async fn a_tree_of_512_levels_serializes() -> laravel::Result<()> {
    let tree = to_tree(chain(512).await)?;
    let json = to_json_on_small_stack(&tree).unwrap();
    let mut level = &json[0];
    for expected in 1..512 {
        assert_eq!(level["id"], expected);
        level = &level["children"][0];
    }
    assert_eq!(level["id"], 512);
    assert_eq!(level["children"], serde_json::json!([]));
    Ok(())
}

#[laravel::test(app = app)]
async fn a_deeper_tree_fails_to_serialize_instead_of_overflowing() -> laravel::Result<()> {
    let deep = to_tree(chain(10_000).await)?;
    let error = to_json_on_small_stack(&deep).unwrap_err();
    assert!(error.contains("deeper than 512 levels"), "{error}");
    drop_chain(deep);

    // The depth is restored after the error: a shallow tree on the same thread still serializes.
    let deep = to_tree(chain(513).await)?;
    let small = to_tree(chain(2).await)?;
    assert!(serde_json::to_value(&deep).is_err());
    assert!(serde_json::to_value(&small).is_ok());
    Ok(())
}
