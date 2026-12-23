//! Vector searches on recursive queries. laravel-rust 0.5 accepts a text in `similar_to`, leaves its
//! binding empty and embeds it when the query runs, so the text must reach the query that this
//! crate's joins, scopes and `tree_of` build.
//!
//! They need PostgreSQL with the pgvector extension, at `POSTGRES_URL`, and say `SKIPPED` without
//! it. The embeddings come from the framework's fake: no test calls an AI provider.
#![cfg(feature = "database-postgres")]
#![allow(missing_docs)]

mod common;

use common::*;
use laravel::ai::{self, EmbeddingsFake};
use laravel::db::{self, Builder, Vector, values};
use laravel::model::model;
use laravel_adjacency_list::{HasRecursiveRelationships, RecursiveScopes};

const WINE: &str = "Napa Valley wineries";
const RUST: &str = "Rust web framework";
const DIMENSIONS: usize = 8;

#[model]
struct Document {
    id: i64,
    title: String,
    parent_id: Option<i64>,
    embedding: Vector,
}

impl HasRecursiveRelationships for Document {
    fn new_query() -> Builder<Self> {
        Document::query()
    }
}

/// Two trees, each with a wine and a Rust branch, and the fake that embeds the searches' texts:
///
/// ```text
/// 1 (Rust) ─┬─ 2 (wine) ── 4 (wine)      6 (wine) ── 7 (Rust)
///           └─ 3 (Rust) ── 5 (wine)
/// ```
///
/// `None` without a PostgreSQL server; one without pgvector fails the test.
#[track_caller]
fn documents() -> impl Future<Output = laravel::Result<Option<EmbeddingsFake>>> {
    let server = std::env::var("POSTGRES_URL").is_ok();
    if !server {
        skip("set POSTGRES_URL to a server with pgvector to search vectors");
    }
    async move {
        if !server {
            return Ok(None);
        }
        let connection = db::default_connection()?;
        for sql in [
            "create extension if not exists vector",
            "create table documents (id bigint primary key, title text not null, \
             parent_id bigint, embedding vector(8) not null)",
        ] {
            connection.query(sql).unprepared().await?;
        }
        let rows = [
            (1, None, RUST),
            (2, Some(1), WINE),
            (3, Some(1), RUST),
            (4, Some(2), WINE),
            (5, Some(3), WINE),
            (6, None, WINE),
            (7, Some(6), RUST),
        ];
        db::table("documents")
            .insert(rows.map(|(id, parent_id, text)| {
                let embedding = ai::fake_embedding_for(text, DIMENSIONS).to_vec();
                values! {
                    id: id,
                    title: format!("Document {id}"),
                    parent_id: parent_id,
                    embedding: db::vector(embedding),
                }
            }))
            .await?;
        Ok(Some(ai::fake_embeddings().reply_with(|request| {
            request
                .texts()
                .into_iter()
                .map(|text| ai::fake_embedding_for(text, DIMENSIONS))
                .collect::<Vec<_>>()
        })))
    }
}

async fn document(id: i64) -> laravel::Result<Document> {
    Ok(Document::query().find(id).await?.expect("a document"))
}

async fn found(query: Builder<Document>) -> laravel::Result<Vec<i64>> {
    let mut ids: Vec<i64> = query.get().await?.iter().map(|row| row.id).collect();
    ids.sort_unstable();
    Ok(ids)
}

#[laravel::test(app = app)]
async fn relationships_are_searched_by_text() -> laravel::Result<()> {
    let Some(fake) = documents().await? else {
        return Ok(());
    };
    let root = document(1).await?;
    let search = |text: &str| -> laravel::Result<_> {
        Ok(root
            .descendants()?
            .similar_to(Document::embedding, text, 0.9))
    };

    // Document 6 is about wine too, but in the other tree.
    assert_eq!(found(search(WINE)?).await?, [2, 4, 5]);
    assert_eq!(found(search(RUST)?).await?, [3]);
    assert_eq!(search(WINE)?.count().await?, 3);
    assert_eq!(search(WINE)?.paginate(2).await?.total(), 3);
    fake.assert_generated(|request| request.texts().contains(&WINE));

    let ancestors = document(4).await?.ancestors()?;
    let search = ancestors.similar_to(Document::embedding, WINE, 0.9);
    assert_eq!(found(search).await?, [2]);
    Ok(())
}

#[laravel::test(app = app)]
async fn a_text_keeps_its_place_among_other_bindings() -> laravel::Result<()> {
    let Some(_fake) = documents().await? else {
        return Ok(());
    };
    // The text's binding comes after one value and before another. The expression binds nothing.
    let search = |text: &str| -> laravel::Result<_> {
        Ok(Document::tree(None)?
            .filter(Document::depth_column().ge(1))
            .similar_to(Document::embedding, text, 0.9)
            .filter(Document::title.ne("Document 5"))
            .is_leaf())
    };
    let nodes = search(WINE)?.get_nodes().await?;
    let nodes: Vec<_> = nodes
        .iter()
        .map(|node| (node.model.id, node.depth, node.path.as_str()))
        .collect();
    assert_eq!(nodes, [(4, 2, "1.2.4")]);
    assert_eq!(found(search(RUST)?).await?, [7]);
    Ok(())
}

#[laravel::test(app = app)]
async fn trees_start_at_the_nodes_a_text_finds() -> laravel::Result<()> {
    let Some(_fake) = documents().await? else {
        return Ok(());
    };
    let roots = |text: &str| {
        Document::query()
            .is_root()
            .similar_to(Document::embedding, text, 0.9)
    };
    let wine = Document::tree_of(roots(WINE), None).await?;
    assert_eq!(found(wine).await?, [6, 7]);
    let rust = Document::tree_of(roots(RUST), None).await?;
    // One text finds the anchors and another filters their tree.
    let wine_in_rust = rust.similar_to(Document::embedding, WINE, 0.9);
    assert_eq!(found(wine_in_rust).await?, [2, 4, 5]);
    Ok(())
}
