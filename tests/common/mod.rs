#![allow(dead_code)]

use std::sync::{Arc, Mutex};

use laravel::Application;
use laravel::db::{self, Builder, values};
use laravel::model::{create, model};
use laravel::str::Ulid;
use laravel_adjacency_list::HasRecursiveRelationships;

#[model]
pub struct Category {
    pub id: i64,
    pub name: String,
    pub parent_id: Option<i64>,
}

impl HasRecursiveRelationships for Category {
    fn new_query() -> Builder<Self> {
        Category::query()
    }
}

/// A tree on custom keys and names: `parent_slug` points to `slug`.
#[model]
pub struct Folder {
    pub id: i64,
    pub slug: String,
    pub parent_slug: Option<String>,
}

impl HasRecursiveRelationships for Folder {
    const PARENT_KEY: &'static str = "parent_slug";
    const LOCAL_KEY: Option<&'static str> = Some("slug");
    const DEPTH_NAME: &'static str = "level";
    const PATH_NAME: &'static str = "trail";
    const PATH_SEPARATOR: &'static str = "/";
    const EXPRESSION_NAME: &'static str = "folder_tree";

    fn new_query() -> Builder<Self> {
        Folder::query()
    }
}

/// A tree on ULID keys, which laravel-rust stores, binds and displays in lowercase.
#[model]
pub struct UlidNode {
    pub id: Ulid,
    pub parent_id: Option<Ulid>,
}

impl HasRecursiveRelationships for UlidNode {
    fn new_query() -> Builder<Self> {
        UlidNode::query()
    }
}

db::migrations!(pub fn migrations = "tests/migrations");

/// The application the behaviour tests run on: PostgreSQL when `POSTGRES_URL` is set, else MySQL
/// when `MYSQL_URL` is set, else in-memory SQLite. A server run needs the driver's feature and
/// `--test-threads=1`, because every test refreshes the one server database.
pub fn app() -> Application {
    if let Ok(url) = std::env::var("POSTGRES_URL") {
        on("pgsql", &url)
    } else if let Ok(url) = std::env::var("MYSQL_URL") {
        on("mysql", &url)
    } else {
        sqlite()
    }
}

/// An application on an in-memory SQLite database with the seeded trees.
pub fn sqlite() -> Application {
    on("sqlite", "sqlite::memory:")
}

/// An application on the database at `url`, seeded with the trees.
pub fn on(connection: &str, url: &str) -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DB_CONNECTION", connection)
        .with_env("DATABASE_URL", url)
        .with_migrations(migrations())
        .refresh_database()
        .seed(seed)
        .create()
}

/// The categories, by id:
///
/// ```text
/// 1 ─┬─ 2 ── 5 ── 8          6 ── 9
///    ├─ 3
///    ├─ 4 ── 7
///    └─ 10 ── 11
/// ```
///
/// Ten and eleven sort before two as text, so depth-first order checks that keys sort as numbers.
/// The seed inserts these ids explicitly, so the tree is the same in every test on every driver.
pub const CATEGORIES: [(i64, Option<i64>); 11] = [
    (1, None),
    (2, Some(1)),
    (3, Some(1)),
    (4, Some(1)),
    (5, Some(2)),
    (6, None),
    (7, Some(4)),
    (8, Some(5)),
    (9, Some(6)),
    (10, Some(1)),
    (11, Some(10)),
];

/// The folders, by slug: `root/o'brien/deep` and `other`. The quote checks that key literals
/// are escaped.
pub const FOLDERS: [(&str, Option<&str>); 4] = [
    ("root", None),
    ("o'brien", Some("root")),
    ("deep", Some("o'brien")),
    ("other", None),
];

async fn seed() -> laravel::Result<()> {
    // Explicit ids: on PostgreSQL and MySQL the database outlives each test, and its
    // auto-increment keeps counting, so generated ids would drift from the parent ids.
    db::table("categories")
        .insert(CATEGORIES.map(|(id, parent_id)| {
            values! { id: id, name: format!("Category {id}"), parent_id: parent_id }
        }))
        .await?;
    for (slug, parent_slug) in FOLDERS {
        create!(Folder {
            slug: slug.to_owned(),
            parent_slug: parent_slug.map(str::to_owned),
        })
        .await?;
    }
    Ok(())
}

pub async fn category(id: i64) -> Category {
    Category::query().find(id).await.unwrap().unwrap()
}

pub async fn folder(slug: &str) -> Folder {
    Folder::query()
        .filter(Folder::slug.eq(slug))
        .first()
        .await
        .unwrap()
        .unwrap()
}

/// The ids of `query`'s categories, sorted.
pub async fn ids(query: laravel::Result<Builder<Category>>) -> Vec<i64> {
    let mut ids: Vec<i64> = query
        .unwrap()
        .get()
        .await
        .unwrap()
        .iter()
        .map(|c| c.id)
        .collect();
    ids.sort_unstable();
    ids
}

/// The ids of `query`'s categories, in the query's order.
pub async fn ordered_ids(query: Builder<Category>) -> Vec<i64> {
    query.get().await.unwrap().iter().map(|c| c.id).collect()
}

/// Say on the terminal that the calling test checks nothing, and why: a passing test's own output is
/// hidden.
#[track_caller]
pub fn skip(reason: &str) {
    use std::io::Write as _;
    let test = std::panic::Location::caller();
    writeln!(std::io::stderr(), "SKIPPED {test}: {reason}").unwrap();
}

/// Record the SQL of every query from now on.
pub fn record_queries() -> Arc<Mutex<Vec<String>>> {
    let queries = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&queries);
    db::listen(move |query| recorded.lock().unwrap().push(query.sql.clone()));
    queries
}
