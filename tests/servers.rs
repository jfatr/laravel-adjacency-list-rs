//! The same behaviours on PostgreSQL and MySQL 8, which need a server: build with the driver's
//! feature and run the ignored tests with its URL, such as
//!
//! ```sh
//! POSTGRES_URL=postgres://postgres:postgres@localhost/adjacency \
//!     cargo test --features database-postgres --test servers -- --ignored
//! MYSQL_URL=mysql://root:root@localhost/adjacency \
//!     cargo test --features database-mysql --test servers -- --ignored
//! ```

#![allow(missing_docs)]
#![cfg(any(feature = "database-postgres", feature = "database-mysql"))]

mod common;

use common::*;
use laravel_adjacency_list::{HasRecursiveRelationships, RecursiveScopes, to_tree};

/// Every relationship and scope against the seeded trees.
async fn suite() -> laravel::Result<()> {
    let root = category(1).await;
    let leaf = category(8).await;
    assert_eq!(ids(leaf.ancestors()).await, [1, 2, 5]);
    assert_eq!(ids(root.descendants()).await, [2, 3, 4, 5, 7, 8, 10, 11]);
    assert_eq!(ids(category(2).await.bloodline()).await, [1, 2, 5, 8]);
    assert_eq!(ids(leaf.root_ancestor()).await, [1]);
    assert_eq!(ids(category(3).await.siblings()).await, [2, 4, 10]);
    assert_eq!(ids(Category::tree(Some(1))).await, [1, 2, 3, 4, 6, 9, 10]);

    let nodes = Category::tree(None)?.depth_first().get_nodes().await?;
    let order: Vec<i64> = nodes.iter().map(|node| node.model.id).collect();
    assert_eq!(order, [1, 2, 5, 8, 3, 4, 7, 10, 11, 6, 9]);
    assert_eq!(nodes[3].path, "1.2.5.8");
    assert_eq!(nodes[3].depth, 3);

    let leaves = Category::query().is_leaf().order_by(Category::id);
    assert_eq!(ordered_ids(leaves).await, [3, 7, 8, 9, 11]);

    let middle = folder("o'brien").await;
    let bloodline = middle.bloodline()?.order_by(Folder::id).get().await?;
    let slugs: Vec<_> = bloodline
        .iter()
        .map(|folder| folder.slug.as_str())
        .collect();
    assert_eq!(slugs, ["root", "o'brien", "deep"]);
    assert_eq!(to_tree(Folder::tree(None)?.get().await?)?.len(), 2);
    Ok(())
}

#[cfg(feature = "database-postgres")]
#[tokio::test]
#[ignore = "needs a PostgreSQL server in POSTGRES_URL"]
async fn postgres() {
    let url = std::env::var("POSTGRES_URL").expect("POSTGRES_URL");
    on("pgsql", &url).scope(suite).await.unwrap();
}

#[cfg(feature = "database-mysql")]
#[tokio::test]
#[ignore = "needs a MySQL 8 server in MYSQL_URL"]
async fn mysql() {
    let url = std::env::var("MYSQL_URL").expect("MYSQL_URL");
    on("mysql", &url).scope(suite).await.unwrap();
}
