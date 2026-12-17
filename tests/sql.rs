//! The SQL that recursive queries send, and the keys they refuse, on in-memory SQLite.

#![allow(missing_docs)]

mod common;

use common::*;
use laravel::model::create;
use laravel_adjacency_list::{Error, HasRecursiveRelationships};

#[laravel::test(app = sqlite)]
async fn recursive_queries_join_a_with_recursive_table() -> laravel::Result<()> {
    let leaf = category(8).await;
    let queries = record_queries();
    leaf.ancestors()?.get().await?;
    let sql = queries.lock().unwrap().last().cloned().unwrap();
    assert!(
        sql.starts_with(
            "select `categories`.`id`, `categories`.`name`, `categories`.`parent_id` from `categories` \
             inner join (with recursive \"laravel_recursive\""
        ),
        "{sql}"
    );
    // The anchor is the parent's key, written as a literal.
    assert!(
        sql.contains("where \"categories\".\"id\" = 5 union all select"),
        "{sql}"
    );
    assert!(
        sql.contains(") as \"laravel_cte\" on `laravel_cte`.`laravel_key` = `categories`.`id`"),
        "{sql}"
    );
    Ok(())
}

#[laravel::test(app = sqlite)]
async fn a_key_without_a_literal_form_is_refused() -> laravel::Result<()> {
    let folder = create!(Folder {
        slug: "nul\0byte".to_owned(),
        parent_slug: None,
    })
    .await?;
    // Text with a NUL character has no SQL literal: the build fails instead of sending it.
    assert!(folder.descendants().is_err());

    let missing = Error::UnknownColumn {
        model: "Category",
        column: "parent_id",
    };
    assert_eq!(missing.to_string(), "`Category` has no column `parent_id`.");
    Ok(())
}

#[laravel::test(app = sqlite)]
async fn ulid_anchors_are_lowercase_literals() -> laravel::Result<()> {
    // laravel-rust 0.4 stores a `Ulid` in lowercase: the anchor's literal must match it.
    let root = create!(UlidNode { parent_id: None }).await?;
    let queries = record_queries();
    root.descendants()?.get().await?;
    let sql = queries.lock().unwrap().last().cloned().unwrap();
    let literal = format!("= '{}'", root.id);
    assert_eq!(literal, literal.to_lowercase());
    assert!(sql.contains(&literal), "{sql}");
    Ok(())
}
