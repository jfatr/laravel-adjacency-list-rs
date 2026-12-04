//! A tree on a custom local key (`slug`), with custom depth, path and expression names and a
//! custom path separator, after the PHP package's tests on custom keys.

#![allow(missing_docs)]

mod common;

use common::*;
use laravel_adjacency_list::{HasRecursiveRelationships, RecursiveScopes, to_tree};

fn slugs(folders: &[Folder]) -> Vec<&str> {
    folders.iter().map(|folder| folder.slug.as_str()).collect()
}

#[laravel::test(app = sqlite)]
async fn recursion_follows_the_custom_keys() -> laravel::Result<()> {
    let deep = folder("deep").await;
    let ancestors = deep.ancestors()?.order_by(Folder::id).get().await?;
    assert_eq!(slugs(&ancestors), ["root", "o'brien"]);

    let root = folder("root").await;
    let nodes = root
        .descendants_and_self()?
        .depth_first()
        .get_nodes()
        .await?;
    let found: Vec<_> = nodes
        .iter()
        .map(|node| (node.model.slug.as_str(), node.depth, node.path.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            ("root", 0, "root"),
            ("o'brien", 1, "root/o'brien"),
            ("deep", 2, "root/o'brien/deep")
        ]
    );
    Ok(())
}

#[laravel::test(app = sqlite)]
async fn quoted_keys_are_escaped() -> laravel::Result<()> {
    // The anchor is the literal 'o''brien': a quote in a key can't break out of the SQL.
    let middle = folder("o'brien").await;
    let below = middle.descendants()?.get().await?;
    assert_eq!(slugs(&below), ["deep"]);
    let bloodline = middle.bloodline()?.order_by(Folder::id).get().await?;
    assert_eq!(slugs(&bloodline), ["root", "o'brien", "deep"]);
    Ok(())
}

#[laravel::test(app = sqlite)]
async fn custom_names_qualify_depth_and_path() -> laravel::Result<()> {
    let root = folder("root").await;
    let second = root
        .descendants()?
        .filter(Folder::depth_column().eq(2))
        .filter(Folder::path_column().eq("o'brien/deep"))
        .get()
        .await?;
    assert_eq!(slugs(&second), ["deep"]);

    let roots = Folder::query().is_root().order_by(Folder::id).get().await?;
    assert_eq!(slugs(&roots), ["root", "other"]);
    let siblings = folder("other").await.siblings()?.get().await?;
    assert_eq!(slugs(&siblings), ["root"]);
    let parent = folder("deep").await.parent()?.first().await?;
    assert_eq!(parent.map(|folder| folder.slug), Some("o'brien".to_owned()));

    let tree = to_tree(Folder::tree(None)?.depth_first().get().await?)?;
    // Text keys sort as text: `other` comes before `root`.
    assert_eq!(tree.len(), 2);
    assert_eq!(tree[0].model.slug, "other");
    assert_eq!(tree[1].children[0].children[0].model.slug, "deep");
    Ok(())
}
