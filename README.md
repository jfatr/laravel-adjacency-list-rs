# laravel-adjacency-list

Recursive tree relationships for [laravel-rust](https://docs.rs/laravel-rust) models, ported from
[`staudenmeir/laravel-adjacency-list`](https://github.com/staudenmeir/laravel-adjacency-list).

A model with a `parent_id` column is an *adjacency list*: each row points to its parent. Reading
a whole branch takes a recursive query, which this crate writes as a `WITH RECURSIVE` common table
expression for SQLite, PostgreSQL and MySQL 8. Ancestors, descendants, the bloodline, siblings
and whole trees come back as the model's own query builder, so you can add filters, eager loads,
ordering or pagination before running them, and read each row's depth and path.

```toml
[dependencies]
laravel = { package = "laravel-rust", version = "0.7", features = ["database-sqlite"] }
laravel-adjacency-list = "0.5"
```

For Laravel Rust 0.5 applications, keep `laravel-adjacency-list` on the 0.4.x series.

Requires Rust 1.99 and laravel-rust 0.7. The dependency on laravel-rust is a caret requirement,
so it combines with any 0.7.x application. Applications still on laravel-rust 0.4 stay on
`laravel-adjacency-list = "0.3"`, which requires laravel-rust 0.4. The crate's `database-sqlite` (default),
`database-postgres` and `database-mysql` features only matter when it is built on its own; an
application already picks its driver on its own `laravel` dependency.

## Model

```rust,ignore
use laravel::db::Builder;
use laravel::model::{BelongsTo, HasMany, model};
use laravel_adjacency_list::HasRecursiveRelationships;

#[model]
pub struct Category {
    pub id: i64,
    pub name: String,
    pub parent_id: Option<i64>,
    // Optional: the framework's own relations give eager-loadable parent and children.
    #[belongs_to(foreign_key = "parent_id")]
    pub parent: BelongsTo<Option<Category>>,
    #[has_many(foreign_key = "parent_id")]
    pub children: HasMany<Category>,
}

impl HasRecursiveRelationships for Category {
    // `#[model]` generates `query()` as an inherent function, which generic code can't call.
    fn new_query() -> Builder<Self> {
        Category::query()
    }
}
```

The trait's constants name the columns and default to PHP's defaults. Override them for custom
keys or names:

| Constant | Default | PHP |
| --- | --- | --- |
| `PARENT_KEY` | `"parent_id"` | `getParentKeyName()` |
| `LOCAL_KEY` | `None` (the model's key) | `getLocalKeyName()` |
| `DEPTH_NAME` | `"depth"` | `getDepthName()` |
| `PATH_NAME` | `"path"` | `getPathName()` |
| `PATH_SEPARATOR` | `"."` | `getPathSeparator()` |
| `EXPRESSION_NAME` | `"laravel_cte"` | `getExpressionName()` |

```rust,ignore
impl HasRecursiveRelationships for Folder {
    const PARENT_KEY: &'static str = "parent_slug";
    const LOCAL_KEY: Option<&'static str> = Some("slug");
    const PATH_SEPARATOR: &'static str = "/";

    fn new_query() -> Builder<Self> {
        Folder::query()
    }
}
```

## Usage

```rust,ignore
use laravel_adjacency_list::{HasRecursiveRelationships, RecursiveScopes, to_tree, with_max_depth};

async fn example(category: Category) -> laravel::Result<()> {
    // Relationships are `laravel::Result<Builder<Category>>`: add clauses, then run them.
    let ancestors = category.ancestors()?.get().await?;
    let count = category.descendants()?.count().await?;
    let named = category
        .descendants()?
        .filter(Category::name.contains("book"))
        .filter(Category::depth_column().le(2)) // the recursive query's `depth`
        .depth_first()
        .paginate(15)
        .await?;
    let root = category.root_ancestor()?.first().await?;

    // Depth and path with each model.
    for node in category.descendants_and_self()?.depth_first().get_nodes().await? {
        println!("{}{} ({})", "  ".repeat(node.depth as usize), node.model.name, node.path);
    }

    // Whole trees, nested; they serialize as the model plus a `children` array.
    let tree = to_tree(Category::tree(None)?.depth_first().get().await?)?;

    // Limit the recursion, as PHP's `Category::withMaxDepth(2, fn () => ...)`.
    let near = with_max_depth(2, || category.descendants())?.get().await?;

    // Scopes on any query of the model.
    let leaves = Category::query().is_leaf().get().await?;
    Ok(())
}
```

### Relationships

Every relationship queries the model's configured connection (`#[model(connection = ..)]`, else
the default), also for a model read with `.connection(..)` and for a `tree_of` query on another
connection.

| Method | Rows | Depth |
| --- | --- | --- |
| `ancestors()` | parent, grandparent, ... up to the root | -1, -2, ... |
| `ancestors_and_self()` | the node and its ancestors | 0, -1, ... |
| `bloodline()` | ancestors, the node and descendants | ..., -1, 0, 1, ... |
| `children()` | the children (no recursion) | — |
| `children_and_self()` | the node and its children | 0, 1 |
| `descendants()` | children, grandchildren, ... | 1, 2, ... |
| `descendants_and_self()` | the node and its descendants | 0, 1, ... |
| `parent()` | the parent (no recursion) | — |
| `parent_and_self()` | the node and its parent | 0, -1 |
| `root_ancestor()` | the root of the node's branch (none for a root) | negative |
| `root_ancestor_or_self()` | the root, or the node when it is one | ≤ 0 |
| `siblings()` | the other nodes with the same parent; the other roots for a root | — |
| `siblings_and_self()` | the same, with the node | — |
| `Category::tree(max_depth)` | every root and its descendants | 0, 1, ... |
| `Category::tree_of(query, max_depth).await` | the nodes `query` matches and their descendants | 0, 1, ... |
| `node.tree_of_node(max_depth)` | the node and its descendants | 0, 1, ... |

The path holds the local keys from the anchor to the row, joined by `PATH_SEPARATOR`: for
`descendants()` of node 1, its grandchild 5 under child 2 has the path `2.5`; `ancestors()` of
node 8 gives `5`, `5.2`, `5.2.1`.

### Scopes (`RecursiveScopes`)

| Method | Effect |
| --- | --- |
| `is_root()` | `parent_id is null` |
| `has_parent()` | `parent_id is not null` |
| `is_leaf()`, `doesnt_have_children()` | no row has this node as its parent |
| `has_children()` | some row has this node as its parent |
| `breadth_first()` | order a recursive query by depth (ancestors' negative depths first) |
| `depth_first()` | order a recursive query by path: with integer keys, each node right before its subtree |
| `get_nodes().await` | run a recursive query and return `Node { model, depth, path }` |

`Category::depth_column()` and `Category::path_column()` are the recursive query's depth and path,
qualified by `EXPRESSION_NAME`, for your own `filter` and `order_by` (PHP's `whereDepth`).

## How it works

`category.descendants()` for the category with key 1 builds the model's query joined with a
derived table that holds the recursive expression (SQLite shown):

```sql
select `categories`.`id`, `categories`.`name`, `categories`.`parent_id` from `categories` inner join (
  with recursive "laravel_recursive" ("laravel_key", "laravel_local", "laravel_parent", "depth", "path", "laravel_order") as (
    select "categories"."id", "categories"."id", "categories"."parent_id", 1,
           cast("categories"."id" as text), cast((case when "categories"."id" < 0
             then ('0' || printf('%020d', 9223372036854775807 + ("categories"."id" + 1)))
             else ('1' || printf('%020d', "categories"."id")) end) as text)
      from "categories" where "categories"."parent_id" = 1
    union all
    select "categories"."id", "categories"."id", "categories"."parent_id", "laravel_recursive"."depth" + 1,
           ("laravel_recursive"."path" || '.' || cast("categories"."id" as text)), (...)
      from "categories" inner join "laravel_recursive"
        on "laravel_recursive"."laravel_local" = "categories"."parent_id"
  ) select * from "laravel_recursive"
) as "laravel_cte" on `laravel_cte`.`laravel_key` = `categories`.`id`
```

- The join keeps the model's own columns (`categories.id`, `categories.name`, ...), so models,
  eager loads, `count`, `exists` and `paginate` behave as on any query of the model, and the
  derived table's `depth` and `path` stay available to `filter` and `order_by`.
- The path is text on every driver (`cast(.. as text)` and `||` on SQLite and PostgreSQL,
  `cast(.. as char(65535))` and `concat()` on MySQL). `depth_first` orders by a second path whose
  integer keys are digits only: a sign digit, then the value zero-padded to 20 digits (a negative as
  its distance from `i64::MIN`), so `1.2` comes before `1.10` and `-10` before `-2` on every driver
  and collation. Text keys order as text, as in PHP, so a sibling whose key sorts between a node and
  its children (`a-b` between `a` and `a.x`) can come between them.
- A maximum depth stops the recursive part. A relationship's own limit (`tree(Some(max))`) adds
  `where depth < max` (`> max` for a negative one), as PHP's `treeOf`; `with_max_depth` uses PHP's
  `withMaxDepth` operator, `< max` for a positive limit and `> max` for zero or a negative one. The
  limits are escaped literals like the keys.
- A text given to `similar_to` (laravel-rust's `ai` feature, tested on PostgreSQL with
  pgvector) works on a relationship and in a `tree_of` query. The framework embeds it when the query runs; the
  expression has no bindings, so the text keeps its place among the query's own.
- laravel-rust repeats a query once on a new connection when its connection is lost, and that
  includes the recursive ones. They only read, so running twice is harmless. In a transaction, and
  when read as a cursor, they fail with the lost connection's error instead. `tree_of` runs two
  queries, each repeated on its own.

### The CTE module, and what laravel-rust 0.5 is missing

laravel-rust 0.5's query builder has no `WITH` clause, and `Source` has no kind for a common table
expression. The only public way to put SQL it doesn't model into a query is `db::raw!`, and for SQL
built at run time (`db::raw!(AssertSqlSafe(sql))`) it copies the text **without bindings**: the
types that would carry bound values into a run-time `Raw` (`Raw::__template`, `__sql`, `__value`)
are `#[doc(hidden)]`. So [`laravel_adjacency_list::cte`](src/cte.rs) writes the whole expression as
text, with:

- identifiers quoted for the driver by the crate (the framework's `push_quoted` is private);
- values (the anchor's key, the path separator, the depths and their limits) written as literals
  escaped by the public `Connection::escape`, which writes MySQL text as a UTF-8 hex literal and
  PostgreSQL text as `E'...'`, independent of the server's escaping settings. Integers, text, UUIDs and ULIDs have a
  literal form; any other key type fails with `Error::UnsupportedKey`. A ULID is written in
  lowercase, as laravel-rust stores and binds it since 0.4; keys stored in uppercase by earlier versions
  must be lowercased as its upgrade guide says, on PostgreSQL and SQLite, or the anchor misses them.

Missing framework APIs, any one of which would let this crate bind its values instead:

1. a public constructor for a run-time `Raw` with bindings (for example `Raw::new(sql).bind(value)`),
   or
2. a CTE builder: `Builder::with_recursive(name, columns, anchor, recursive)` that compiles a
   `with recursive` clause per driver, as `staudenmeir/laravel-cte` adds to Laravel's builder.

The `cte` module (`Grammar`, `Expression`, `With`) only uses the public `laravel::db` facade and
knows nothing about trees, so it can become its own crate, a port of `staudenmeir/laravel-cte`.

Three smaller gaps shape the API: generic code can't start a query of any `M: Model` (`#[model]`
generates `query()` as an inherent function; the generic `__query` is hidden), hence `new_query`;
there is no public way to add relation kinds (`with(Category::descendants)`), hence methods that
return builders instead of eager-loadable relations; and there is no public getter for a model
instance's connection (`__connection` is hidden) or a builder's (`Builder::connection_name` is
`pub(crate)`), hence relationships that query the model's configured connection.

## Compared with laravel-adjacency-list (PHP)

| PHP (`HasRecursiveRelationships`) | Rust (`HasRecursiveRelationships`) | Notes |
| --- | --- | --- |
| `use HasRecursiveRelationships;` | `impl HasRecursiveRelationships for Category { fn new_query() .. }` | |
| `getParentKeyName()`, `getLocalKeyName()`, `getDepthName()`, `getPathName()`, `getPathSeparator()`, `getExpressionName()` | `PARENT_KEY`, `LOCAL_KEY`, `DEPTH_NAME`, `PATH_NAME`, `PATH_SEPARATOR`, `EXPRESSION_NAME` | Constants. |
| `ancestors`, `ancestorsAndSelf`, `bloodline`, `descendants`, `descendantsAndSelf`, `rootAncestor`, `rootAncestorOrSelf` | same names in snake case | Builders (`Result<Builder<M>>`), not relations: no `with(..)`, `has`, `withCount`. |
| `children`, `childrenAndSelf`, `parent`, `parentAndSelf`, `siblings`, `siblingsAndSelf` | same names in snake case | `children` and `parent` are also the framework's own `#[has_many]` / `#[belongs_to]`, which eager-load. |
| `tree($maxDepth)`, `treeOf($constraint, $maxDepth)`, `treeOf($model)` | `tree(max_depth)`, `tree_of(query, max_depth).await`, `tree_of_node(max_depth)` | `tree_of` runs `query` first to read the anchors' keys. |
| `isRoot`, `hasParent`, `isLeaf`, `doesntHaveChildren`, `hasChildren`, `breadthFirst`, `depthFirst` | same names in snake case on `Builder<M>` (`RecursiveScopes`) | |
| `whereDepth($op, $value)` | `.filter(M::depth_column().le(value))` | Any comparison of the depth column. |
| `depth`, `path` attributes on the models | `get_nodes()` → `Node { model, depth, path }` | Models hold their own columns only. `get_nodes` reads no eager loads. |
| `withMaxDepth($max, fn () => ..)` | `with_max_depth(max, \|\| ..)` | Applies to the queries built inside the closure, `tree_of(..)` included although it is awaited later. Zero limits ancestors to the parent, as in PHP. |
| `Collection::toTree()` | `to_tree(models)` → `Vec<TreeNode<M>>` | `TreeNode` serializes with `children`. `to_tree` builds without recursion. Serializing fails beyond 512 levels, like `json_encode`'s default depth; dropping or cloning recurses once per level. |
| `depthFirst` on integer keys | orders numerically on every driver, negative keys included (sign digit and padded path) | PHP: numeric on PostgreSQL and MySQL, text order on SQLite. Text keys order as text in both. |
| Path on PostgreSQL | text joined by the separator | PHP builds an array and joins it after the query. |
| Bound values in the expression | escaped literals | See [the CTE module](#the-cte-module-and-what-laravel-rust-05-is-missing). |
| Relations on the parent's connection | the model's configured connection | A model read with `.connection(..)` or a `tree_of` query on another connection still queries the configured one. |
| SQLite, PostgreSQL, MySQL 8, MariaDB, SQL Server, SingleStore | SQLite, PostgreSQL (tested on 18) and MySQL 8 (tested on 8.4); MariaDB shares MySQL's SQL, untested | laravel-rust has no SQL Server or SingleStore driver. |

### Not ported

- **Graphs** (`HasGraphRelationships`): many-to-many parents through a pivot table, with graph
  ancestors/descendants, pivot columns and cycle-aware paths.
- **Eager loading and relation queries** of the recursive relationships: `with('descendants')`,
  `load`, `has('descendants')`, `whereHas`, `withCount`, `withSum`. laravel-rust 0.5 has no public
  way to add a relation kind. Load them per model, or nest one `tree()` with `to_tree`.
- **Custom paths** (`getCustomPaths()`), `reverse` paths, and **cycle detection**
  (`enableCycleDetection`, `includeCycleStart`).
- **Intermediate scopes and global scopes** on the recursive expression
  (`withInitialQueryConstraint`, `withRecursiveQueryConstraint` other than `withMaxDepth`).
- **`...OfDescendants` relationships** (`hasManyOfDescendants`, `belongsToManyOfDescendants`,
  `morphToManyOfDescendants`, `...AndSelf`) and the **concatenation** with
  `staudenmeir/eloquent-has-many-deep`.
- **Collection helpers** beyond `toTree`: `loadTreePathRelations`, `loadTreeRelationships`.
- **Recursive deletes/updates** through a relationship query (`$node->descendants()->delete()`):
  the builder joins a derived table, and writes through it are neither supported nor tested. Read
  the keys, then write by key: `Category::query().filter(Category::id.is_in(keys))`.
- **IDE helper** (`IdeHelperServiceProvider`).

## Development

`scripts/check` runs every check a change must pass: formatting, clippy with `-D warnings`, the
integration tests (in-memory SQLite), doctests, docs and `cargo publish --dry-run`. The same tests
run on PostgreSQL or MySQL when a server URL is set, with the driver's feature and one thread
(every test refreshes the one server database):

```sh
POSTGRES_URL=postgres://postgres:postgres@localhost/adjacency \
    cargo test --features database-postgres -- --test-threads=1
MYSQL_URL=mysql://root:root@localhost/adjacency \
    cargo test --features database-mysql -- --test-threads=1
```

`tests/sql.rs` checks SQLite's SQL text and always runs on SQLite. `tests/lost_connections.rs` needs
one of the servers, and `tests/vector_searches.rs` needs PostgreSQL with the pgvector extension and a
user that may create it; both print `SKIPPED` when the driver's feature is on without its server.

See [`AGENTS.md`](AGENTS.md) for the conventions.
