//! The relationships of `HasRecursiveRelationships` on in-memory SQLite or the server of
//! `common::app`, after the PHP package's `HasRecursiveRelationshipsTest` (ancestors, bloodline,
//! children, descendants, parent, root ancestor and siblings).

#![allow(missing_docs)]

mod common;

use common::*;
use laravel_adjacency_list::{HasRecursiveRelationships, RecursiveScopes};

#[laravel::test(app = app)]
async fn ancestors_walk_up_to_the_root() -> laravel::Result<()> {
    let leaf = category(8).await;
    assert_eq!(ids(leaf.ancestors()).await, [1, 2, 5]);
    assert_eq!(ids(leaf.ancestors_and_self()).await, [1, 2, 5, 8]);

    // `breadth_first` orders by depth, so the root (-3) would come first: order nearest first.
    let nodes = leaf
        .ancestors()?
        .order_by(Category::depth_column().desc())
        .get_nodes()
        .await?;
    let found: Vec<_> = nodes
        .iter()
        .map(|node| (node.model.id, node.depth, node.path.as_str()))
        .collect();
    assert_eq!(found, [(5, -1, "5"), (2, -2, "5.2"), (1, -3, "5.2.1")]);
    Ok(())
}

#[laravel::test(app = app)]
async fn a_root_has_no_ancestors() -> laravel::Result<()> {
    let root = category(1).await;
    assert_eq!(ids(root.ancestors()).await, [] as [i64; 0]);
    assert_eq!(ids(root.ancestors_and_self()).await, [1]);
    Ok(())
}

#[laravel::test(app = app)]
async fn descendants_walk_down_every_level() -> laravel::Result<()> {
    let root = category(1).await;
    assert_eq!(ids(root.descendants()).await, [2, 3, 4, 5, 7, 8, 10, 11]);
    assert_eq!(
        ids(root.descendants_and_self()).await,
        [1, 2, 3, 4, 5, 7, 8, 10, 11]
    );

    let nodes = category(2)
        .await
        .descendants_and_self()?
        .breadth_first()
        .get_nodes()
        .await?;
    let found: Vec<_> = nodes
        .iter()
        .map(|node| (node.model.id, node.depth, node.path.as_str()))
        .collect();
    assert_eq!(found, [(2, 0, "2"), (5, 1, "2.5"), (8, 2, "2.5.8")]);
    Ok(())
}

#[laravel::test(app = app)]
async fn a_leaf_has_no_descendants() -> laravel::Result<()> {
    assert_eq!(ids(category(8).await.descendants()).await, [] as [i64; 0]);
    Ok(())
}

#[laravel::test(app = app)]
async fn the_bloodline_holds_ancestors_self_and_descendants() -> laravel::Result<()> {
    let node = category(2).await;
    assert_eq!(ids(node.bloodline()).await, [1, 2, 5, 8]);

    let nodes = node.bloodline()?.breadth_first().get_nodes().await?;
    let mut found: Vec<_> = nodes
        .iter()
        .map(|node| (node.model.id, node.depth))
        .collect();
    found.sort_unstable();
    assert_eq!(found, [(1, -1), (2, 0), (5, 1), (8, 2)]);
    Ok(())
}

#[laravel::test(app = app)]
async fn children_and_parent_are_one_level() -> laravel::Result<()> {
    let root = category(1).await;
    assert_eq!(ids(root.children()).await, [2, 3, 4, 10]);
    assert_eq!(ids(root.children_and_self()).await, [1, 2, 3, 4, 10]);

    let node = category(5).await;
    assert_eq!(ids(node.parent()).await, [2]);
    assert_eq!(ids(node.parent_and_self()).await, [2, 5]);
    assert_eq!(ids(root.parent()).await, [] as [i64; 0]);
    assert_eq!(ids(root.parent_and_self()).await, [1]);
    Ok(())
}

#[laravel::test(app = app)]
async fn the_root_ancestor_is_the_top_of_the_branch() -> laravel::Result<()> {
    let leaf = category(8).await;
    assert_eq!(ids(leaf.root_ancestor()).await, [1]);
    assert_eq!(ids(leaf.root_ancestor_or_self()).await, [1]);

    let root = category(6).await;
    assert_eq!(ids(root.root_ancestor()).await, [] as [i64; 0]);
    assert_eq!(
        root.root_ancestor_or_self()?.first().await?.map(|c| c.id),
        Some(6)
    );
    Ok(())
}

#[laravel::test(app = app)]
async fn siblings_share_the_parent() -> laravel::Result<()> {
    let node = category(3).await;
    assert_eq!(ids(node.siblings()).await, [2, 4, 10]);
    assert_eq!(ids(node.siblings_and_self()).await, [2, 3, 4, 10]);

    // The siblings of a root are the other roots.
    let root = category(1).await;
    assert_eq!(ids(root.siblings()).await, [6]);
    assert_eq!(ids(root.siblings_and_self()).await, [1, 6]);
    Ok(())
}

#[laravel::test(app = app)]
async fn relationships_are_query_builders() -> laravel::Result<()> {
    let root = category(1).await;
    assert_eq!(root.descendants()?.count().await?, 8);
    assert!(root.descendants()?.exists().await?);

    let deep = root
        .descendants()?
        .filter(Category::depth_column().ge(2))
        .order_by(Category::id)
        .get()
        .await?;
    assert_eq!(deep.iter().map(|c| c.id).collect::<Vec<_>>(), [5, 7, 8, 11]);

    let named = root
        .descendants()?
        .filter(Category::name.eq("Category 7"))
        .first()
        .await?;
    assert_eq!(named.map(|c| c.id), Some(7));

    let page = root
        .descendants()?
        .order_by(Category::id)
        .paginate(3)
        .page(2)
        .await?;
    let json = serde_json::to_value(&page).unwrap();
    assert_eq!(json["total"], 8);
    let items: Vec<i64> = json["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_i64().unwrap())
        .collect();
    assert_eq!(items, [5, 7, 8]);
    Ok(())
}

#[laravel::test(app = app)]
async fn paths_filter_like_columns() -> laravel::Result<()> {
    let root = category(1).await;
    let under_two = root
        .descendants()?
        .filter(Category::path_column().like("2.%"))
        .order_by(Category::id)
        .get()
        .await?;
    assert_eq!(under_two.iter().map(|c| c.id).collect::<Vec<_>>(), [5, 8]);
    Ok(())
}
