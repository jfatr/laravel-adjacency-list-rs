//! The [`HasRecursiveRelationships`] trait: recursive relationships of a self-referencing model.

use std::any::TypeId;
use std::cell::Cell;
use std::future::Future;

use laravel::db::{self, Builder, Expr, Value, col};
use laravel::model::Model;

use crate::Error;
use crate::cte::{Expression, Grammar, With};

/// The key column of the recursive expression: the model's primary key.
pub(crate) const KEY: &str = "laravel_key";
/// The local key column of the recursive expression.
const LOCAL: &str = "laravel_local";
/// The parent key column of the recursive expression.
const PARENT: &str = "laravel_parent";
/// The column that [`depth_first`](crate::RecursiveScopes::depth_first) orders by: the path with
/// integer keys padded, so that text order is number order.
pub(crate) const ORDER: &str = "laravel_order";
/// The name of the recursive expression inside the derived table.
const RECURSIVE: &str = "laravel_recursive";
/// Digits of a padded integer key's magnitude: `u64::MAX` has 20.
/// [`Grammar::padded_integer`] adds a sign digit.
const PAD: u8 = 20;

thread_local! {
    static MAX_DEPTH: Cell<Option<i64>> = const { Cell::new(None) };
}

/// Limit the recursive queries that `build` creates to `max_depth` levels, as PHP's
/// `Model::withMaxDepth($maxDepth, $query)` does.
///
/// A positive `max_depth` limits descendants (`depth < max_depth` for each level the recursion
/// adds), and zero or a negative one limits ancestors (`depth > max_depth`), with PHP's operator:
/// `with_max_depth(0, || node.ancestors())` returns the parent only. The limit applies to the
/// queries built inside `build`, not to ones built later; [`tree_of`] reads it when it is called,
/// so `with_max_depth(1, || Category::tree_of(query, None))` is limited although it is awaited
/// after `build` returned.
///
/// [`tree_of`]: HasRecursiveRelationships::tree_of
///
/// ```no_run
/// # use laravel::model::model;
/// # use laravel::db::Builder;
/// # #[model] pub struct Category { pub id: i64, pub parent_id: Option<i64> }
/// # impl laravel_adjacency_list::HasRecursiveRelationships for Category {
/// #     fn new_query() -> Builder<Self> { Category::query() }
/// # }
/// use laravel_adjacency_list::{HasRecursiveRelationships, with_max_depth};
///
/// # async fn example(category: Category) -> laravel::Result<()> {
/// let near = with_max_depth(2, || category.descendants())?.get().await?;
/// # Ok(()) }
/// ```
pub fn with_max_depth<T>(max_depth: i64, build: impl FnOnce() -> T) -> T {
    struct Restore(Option<i64>);
    impl Drop for Restore {
        fn drop(&mut self) {
            MAX_DEPTH.with(|cell| cell.set(self.0));
        }
    }
    let _restore = Restore(MAX_DEPTH.with(|cell| cell.replace(Some(max_depth))));
    build()
}

/// Which way the recursion walks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Direction {
    /// From a node to its parent: ancestors.
    Up,
    /// From a node to its children: descendants.
    Down,
    /// Both ways from the anchor: the bloodline.
    Both,
}

/// A self-referencing model (an adjacency list) with recursive relationships: ancestors,
/// descendants, bloodline, siblings and whole trees.
///
/// Implement it with the one method that generic code can't write, `new_query`, which returns
/// the model's own query. The constants name the columns and default to PHP's defaults:
///
/// ```
/// use laravel::db::Builder;
/// use laravel::model::model;
/// use laravel_adjacency_list::HasRecursiveRelationships;
///
/// #[model]
/// pub struct Category {
///     pub id: i64,
///     pub name: String,
///     pub parent_id: Option<i64>,
/// }
///
/// impl HasRecursiveRelationships for Category {
///     fn new_query() -> Builder<Self> {
///         Category::query()
///     }
/// }
/// ```
///
/// Each relationship returns the model's query builder, so you may add conditions, eager loads,
/// ordering or pagination before running it. The recursive ones join a `WITH RECURSIVE` derived
/// table named [`EXPRESSION_NAME`](Self::EXPRESSION_NAME), whose
/// [`depth_column`](Self::depth_column) and [`path_column`](Self::path_column) you may filter
/// and order by. They fail only when the model's connection isn't configured or a key value has
/// no literal form (see [`Error::UnsupportedKey`]).
///
/// Every relationship queries the model's configured connection (`#[model(connection = ..)]`,
/// else the default), also for a model read from another connection with `.connection(..)`,
/// unlike the framework's own writes of that model and unlike PHP, whose relations follow the
/// parent's connection: laravel-rust 0.2 has no public way to read a model's or a builder's
/// connection.
pub trait HasRecursiveRelationships: Model {
    /// A new query of the model, `Self::query()`. `#[model]` generates `query` as an inherent
    /// function, which generic code can't call.
    fn new_query() -> Builder<Self>;

    /// The column that holds the parent's local key, `NULL` for a root.
    const PARENT_KEY: &'static str = "parent_id";
    /// The column that children's parent keys point to. `None` uses the model's key.
    const LOCAL_KEY: Option<&'static str> = None;
    /// The name of the depth column of recursive queries.
    const DEPTH_NAME: &'static str = "depth";
    /// The name of the path column of recursive queries.
    const PATH_NAME: &'static str = "path";
    /// The separator between the local keys of a path.
    const PATH_SEPARATOR: &'static str = ".";
    /// The name of the recursive expression, which qualifies its depth and path columns.
    const EXPRESSION_NAME: &'static str = "laravel_cte";

    /// The local key column: [`LOCAL_KEY`](Self::LOCAL_KEY) or the model's key.
    #[must_use]
    fn local_key_name() -> &'static str {
        Self::LOCAL_KEY.unwrap_or_else(|| Self::META.key.name())
    }

    /// Whether the local key holds integers, which [`depth_first`](crate::RecursiveScopes::depth_first)
    /// pads to order numerically. The default answers from the key's type when
    /// [`LOCAL_KEY`](Self::LOCAL_KEY) is `None`, and `false` for another column.
    #[must_use]
    fn integer_local_key() -> bool {
        Self::LOCAL_KEY.is_none()
            && [
                TypeId::of::<i16>(),
                TypeId::of::<i32>(),
                TypeId::of::<i64>(),
                TypeId::of::<u16>(),
                TypeId::of::<u32>(),
                TypeId::of::<u64>(),
            ]
            .contains(&TypeId::of::<Self::Key>())
    }

    /// The depth column of a recursive query, qualified by the expression's name: 0 for the
    /// anchor, negative for ancestors, positive for descendants.
    #[must_use]
    fn depth_column() -> Expr {
        col(format!("{}.{}", Self::EXPRESSION_NAME, Self::DEPTH_NAME))
    }

    /// The path column of a recursive query, qualified by the expression's name: the local keys
    /// from the anchor to the row, joined by [`PATH_SEPARATOR`](Self::PATH_SEPARATOR).
    #[must_use]
    fn path_column() -> Expr {
        col(format!("{}.{}", Self::EXPRESSION_NAME, Self::PATH_NAME))
    }

    /// The node's local key.
    ///
    /// # Errors
    ///
    /// Fails with [`Error::UnknownColumn`] when the local key isn't a column of the model.
    fn local_key_value(&self) -> laravel::Result<Value<'_>> {
        column_value(self, Self::local_key_name())
    }

    /// The node's parent key, a NULL value for a root.
    ///
    /// # Errors
    ///
    /// Fails with [`Error::UnknownColumn`] when the parent key isn't a column of the model.
    fn parent_key_value(&self) -> laravel::Result<Value<'_>> {
        column_value(self, Self::PARENT_KEY)
    }

    // -------------------------------------------------------------------------------------
    // Recursive relationships
    // -------------------------------------------------------------------------------------

    /// The node's ancestors: its parent (depth -1), grandparent (-2), and so on up to the root.
    ///
    /// # Errors
    ///
    /// See the [trait documentation](Self).
    fn ancestors(&self) -> laravel::Result<Builder<Self>> {
        let anchor = Anchor::LocalIs(self.parent_key_value()?.into_owned());
        recursive::<Self>(Direction::Up, &anchor, -1, None)
    }

    /// The node (depth 0) and its ancestors.
    ///
    /// # Errors
    ///
    /// See the [trait documentation](Self).
    fn ancestors_and_self(&self) -> laravel::Result<Builder<Self>> {
        let anchor = Anchor::LocalIs(self.local_key_value()?.into_owned());
        recursive::<Self>(Direction::Up, &anchor, 0, None)
    }

    /// The node's ancestors, its descendants and the node itself (depth 0).
    ///
    /// # Errors
    ///
    /// See the [trait documentation](Self).
    fn bloodline(&self) -> laravel::Result<Builder<Self>> {
        let anchor = Anchor::LocalIs(self.local_key_value()?.into_owned());
        recursive::<Self>(Direction::Both, &anchor, 0, None)
    }

    /// The node's descendants: its children (depth 1), grandchildren (2), and so on.
    ///
    /// # Errors
    ///
    /// See the [trait documentation](Self).
    fn descendants(&self) -> laravel::Result<Builder<Self>> {
        let anchor = Anchor::ParentIs(self.local_key_value()?.into_owned());
        recursive::<Self>(Direction::Down, &anchor, 1, None)
    }

    /// The node (depth 0) and its descendants.
    ///
    /// # Errors
    ///
    /// See the [trait documentation](Self).
    fn descendants_and_self(&self) -> laravel::Result<Builder<Self>> {
        let anchor = Anchor::LocalIs(self.local_key_value()?.into_owned());
        recursive::<Self>(Direction::Down, &anchor, 0, None)
    }

    /// The node (depth 0) and its children (depth 1), as a recursive query.
    ///
    /// # Errors
    ///
    /// See the [trait documentation](Self).
    fn children_and_self(&self) -> laravel::Result<Builder<Self>> {
        let anchor = Anchor::LocalIs(self.local_key_value()?.into_owned());
        recursive::<Self>(Direction::Down, &anchor, 0, Some(1))
    }

    /// The node (depth 0) and its parent (depth -1), as a recursive query.
    ///
    /// # Errors
    ///
    /// See the [trait documentation](Self).
    fn parent_and_self(&self) -> laravel::Result<Builder<Self>> {
        let anchor = Anchor::LocalIs(self.local_key_value()?.into_owned());
        recursive::<Self>(Direction::Up, &anchor, 0, Some(-1))
    }

    /// The node's root: the ancestor without a parent. Run it with `first`. A root has none.
    ///
    /// # Errors
    ///
    /// See the [trait documentation](Self).
    fn root_ancestor(&self) -> laravel::Result<Builder<Self>> {
        Ok(self
            .ancestors()?
            .filter(qualified::<Self>(Self::PARENT_KEY).is_null()))
    }

    /// The node's root, or the node itself when it is a root. Run it with `first`.
    ///
    /// # Errors
    ///
    /// See the [trait documentation](Self).
    fn root_ancestor_or_self(&self) -> laravel::Result<Builder<Self>> {
        Ok(self
            .ancestors_and_self()?
            .filter(qualified::<Self>(Self::PARENT_KEY).is_null()))
    }

    /// The tree of every root, depth 0, with their descendants, as PHP's `Model::tree()`.
    /// `max_depth` stops the recursion after that many levels below the roots.
    ///
    /// # Errors
    ///
    /// See the [trait documentation](Self).
    fn tree(max_depth: Option<i64>) -> laravel::Result<Builder<Self>> {
        recursive::<Self>(Direction::Down, &Anchor::IsRoot, 0, max_depth)
    }

    /// The trees under this node: the node at depth 0 and its descendants, as PHP's
    /// `Model::treeOf($model)`. `max_depth` stops the recursion after that many levels.
    ///
    /// # Errors
    ///
    /// See the [trait documentation](Self).
    fn tree_of_node(&self, max_depth: Option<i64>) -> laravel::Result<Builder<Self>> {
        let anchor = Anchor::LocalIs(self.local_key_value()?.into_owned());
        recursive::<Self>(Direction::Down, &anchor, 0, max_depth)
    }

    /// The trees under the nodes that `constraint` matches, at depth 0, with their descendants,
    /// as PHP's `Model::treeOf(fn ($query) => ...)`.
    ///
    /// The expression is plain SQL (see [`cte`](crate::cte)), so `constraint` runs first to read
    /// the matching nodes' local keys, which the expression then lists as literals.
    ///
    /// `constraint` runs on its own connection, but the returned builder reads the model's
    /// configured connection (see the [trait documentation](Self)): with a connection per tenant,
    /// give the model that connection.
    ///
    /// # Errors
    ///
    /// Fails when `constraint` fails, and as the [trait documentation](Self) says.
    fn tree_of(
        constraint: Builder<Self>,
        max_depth: Option<i64>,
    ) -> impl Future<Output = laravel::Result<Builder<Self>>> + Send {
        // Read `with_max_depth`'s limit now: the future runs after its closure returned.
        let ambient_max_depth = MAX_DEPTH.with(Cell::get);
        async move {
            let nodes = constraint.get().await?;
            let mut keys = Vec::with_capacity(nodes.len());
            for node in &nodes {
                keys.push(node.local_key_value()?.into_owned());
            }
            build_recursive::<Self>(
                Direction::Down,
                &Anchor::LocalIn(keys),
                0,
                max_depth,
                ambient_max_depth,
            )
        }
    }

    // -------------------------------------------------------------------------------------
    // Direct relationships
    // -------------------------------------------------------------------------------------

    /// The node's parent. Run it with `first`. A root has none.
    ///
    /// A `#[belongs_to(foreign_key = "parent_id")]` field gives the same, with eager loading.
    ///
    /// # Errors
    ///
    /// Fails with [`Error::UnknownColumn`] when a key isn't a column of the model.
    fn parent(&self) -> laravel::Result<Builder<Self>> {
        let parent = self.parent_key_value()?.into_owned();
        let query = Self::new_query();
        Ok(if is_null(&parent) {
            query.filter(db::raw!("1 = 0"))
        } else {
            query.filter(qualified::<Self>(Self::local_key_name()).eq(parent))
        })
    }

    /// The node's children.
    ///
    /// A `#[has_many(foreign_key = "parent_id")]` field gives the same, with eager loading.
    ///
    /// # Errors
    ///
    /// Fails with [`Error::UnknownColumn`] when a key isn't a column of the model.
    fn children(&self) -> laravel::Result<Builder<Self>> {
        let local = self.local_key_value()?.into_owned();
        Ok(Self::new_query().filter(qualified::<Self>(Self::PARENT_KEY).eq(local)))
    }

    /// The other nodes with the same parent. The siblings of a root are the other roots.
    ///
    /// # Errors
    ///
    /// Fails with [`Error::UnknownColumn`] when a key isn't a column of the model.
    fn siblings(&self) -> laravel::Result<Builder<Self>> {
        let local = self.local_key_value()?.into_owned();
        Ok(self
            .siblings_and_self()?
            .filter(qualified::<Self>(Self::local_key_name()).ne(local)))
    }

    /// The nodes with the same parent, this one included.
    ///
    /// # Errors
    ///
    /// Fails with [`Error::UnknownColumn`] when a key isn't a column of the model.
    fn siblings_and_self(&self) -> laravel::Result<Builder<Self>> {
        // `eq` with a NULL value compiles to `is null`, so a root's siblings are the roots.
        let parent = self.parent_key_value()?.into_owned();
        Ok(Self::new_query().filter(qualified::<Self>(Self::PARENT_KEY).eq(parent)))
    }
}

/// `column` of `M`'s table.
pub(crate) fn qualified<M: Model>(column: &str) -> Expr {
    col(format!("{}.{column}", M::META.table))
}

/// The value of `M`'s column `column` in `model`, read through the model's public metadata.
fn column_value<'a, M: Model>(model: &'a M, column: &'static str) -> laravel::Result<Value<'a>> {
    M::META
        .columns
        .iter()
        .find(|field| field.name == column)
        .map(|field| (field.value)(model))
        .ok_or_else(|| {
            Error::UnknownColumn {
                model: M::META.name,
                column,
            }
            .into()
        })
}

/// Whether `value` is SQL NULL.
pub(crate) fn is_null(value: &Value<'_>) -> bool {
    match value {
        Value::Boolean(value) => value.is_none(),
        Value::SmallInteger(value) => value.is_none(),
        Value::Integer(value) => value.is_none(),
        Value::BigInteger(value) => value.is_none(),
        Value::UnsignedInteger(value) => value.is_none(),
        Value::Real(value) => value.is_none(),
        Value::Double(value) => value.is_none(),
        Value::Text(value) => value.is_none(),
        Value::Binary(value) => value.is_none(),
        Value::Date(value) => value.is_none(),
        Value::Time(value) => value.is_none(),
        Value::DateTime(value) => value.is_none(),
        Value::Timestamp(value) => value.is_none(),
        Value::Decimal(value) => value.is_none(),
        Value::Json(value) => value.is_none(),
        Value::Uuid(value) => value.is_none(),
        Value::Ulid(value) => value.is_none(),
        Value::Vector(value) => value.is_none(),
        // A future kind of value: `Literal` rejects it, so it never reaches SQL as NULL.
        _ => false,
    }
}

/// The rows the recursion starts from.
#[derive(Debug)]
enum Anchor {
    /// The row whose local key is the value. A NULL value matches no row.
    LocalIs(Value<'static>),
    /// The rows whose parent key is the value. A NULL value matches no row.
    ParentIs(Value<'static>),
    /// The rows whose local key is one of the values.
    LocalIn(Vec<Value<'static>>),
    /// The rows without a parent.
    IsRoot,
}

impl Anchor {
    /// The anchor's condition on `M`'s table, as SQL.
    fn sql<M: HasRecursiveRelationships>(&self, grammar: &Grammar) -> laravel::Result<String> {
        let table = M::META.table;
        let local = grammar.column(table, M::local_key_name());
        let parent = grammar.column(table, M::PARENT_KEY);
        Ok(match self {
            Self::LocalIs(value) | Self::ParentIs(value) if is_null(value) => "1 = 0".to_owned(),
            Self::LocalIs(value) => format!("{local} = {}", grammar.literal(value)?),
            Self::ParentIs(value) => format!("{parent} = {}", grammar.literal(value)?),
            Self::LocalIn(values) if values.is_empty() => "1 = 0".to_owned(),
            Self::LocalIn(values) => {
                let list = values
                    .iter()
                    .map(|value| grammar.literal(value))
                    .collect::<laravel::Result<Vec<_>>>()?;
                format!("{local} in ({})", list.join(", "))
            }
            Self::IsRoot => format!("{parent} is null"),
        })
    }
}

/// `M`'s query joined with the recursive expression that walks `direction` from `anchor`,
/// starting at `initial_depth`. `max_depth` and the current [`with_max_depth`] stop the recursion.
fn recursive<M: HasRecursiveRelationships>(
    direction: Direction,
    anchor: &Anchor,
    initial_depth: i64,
    max_depth: Option<i64>,
) -> laravel::Result<Builder<M>> {
    build_recursive::<M>(
        direction,
        anchor,
        initial_depth,
        max_depth,
        MAX_DEPTH.with(Cell::get),
    )
}

/// [`recursive`] with the [`with_max_depth`] limit read by the caller: `max_depth` is the
/// relationship's own limit (`depth < max`, `> max` when negative, as PHP's `treeOf`), and
/// `ambient_max_depth` is `with_max_depth`'s (`depth < max` when positive, `> max` otherwise, as
/// PHP's `withMaxDepth`).
fn build_recursive<M: HasRecursiveRelationships>(
    direction: Direction,
    anchor: &Anchor,
    initial_depth: i64,
    max_depth: Option<i64>,
    ambient_max_depth: Option<i64>,
) -> laravel::Result<Builder<M>> {
    let grammar = Grammar::for_connection(M::META.connection)?;
    let g = &grammar;
    let table = M::META.table;
    let name = M::EXPRESSION_NAME;
    let key = g.column(table, M::META.key.name());
    let local = g.column(table, M::local_key_name());
    let parent = g.column(table, M::PARENT_KEY);
    let cte = |column: &str| g.column(RECURSIVE, column);
    let (depth, path, order) = (cte(M::DEPTH_NAME), cte(M::PATH_NAME), cte(ORDER));
    let separator = g.string(M::PATH_SEPARATOR)?;
    let order_separator = g.string(".")?;

    let segment = g.cast_text(&local);
    let order_segment = if M::integer_local_key() {
        g.cast_text(&g.padded_integer(&local, PAD)?)
    } else {
        segment.clone()
    };

    let integer = |value: i64| g.literal(&Value::BigInteger(Some(value)));
    let initial_depth = integer(initial_depth)?;
    let anchor_query = format!(
        "select {key}, {local}, {parent}, {initial_depth}, {segment}, {order_segment} from {} where {}",
        g.quote(table),
        anchor.sql::<M>(g)?,
    );

    let (join, next_depth, mut constraints) = match direction {
        Direction::Down => (
            format!("{} = {parent}", cte(LOCAL)),
            format!("{depth} + 1"),
            Vec::new(),
        ),
        Direction::Up => (
            format!("{} = {local}", cte(PARENT)),
            format!("{depth} - 1"),
            Vec::new(),
        ),
        Direction::Both => (
            format!("({} = {local} or {} = {parent})", cte(PARENT), cte(LOCAL)),
            format!(
                "{depth} + (case when {parent} = {} then 1 else -1 end)",
                cte(LOCAL)
            ),
            vec![format!(
                "({depth} = 0 or ({} = {local} and {depth} < 0) or ({} = {parent} and {depth} > 0))",
                cte(PARENT),
                cte(LOCAL),
            )],
        ),
    };
    if let Some(limit) = max_depth {
        let operator = if limit < 0 { ">" } else { "<" };
        constraints.push(format!("{depth} {operator} {}", integer(limit)?));
    }
    if let Some(limit) = ambient_max_depth {
        let operator = if limit > 0 { "<" } else { ">" };
        constraints.push(format!("{depth} {operator} {}", integer(limit)?));
    }
    let filter = if constraints.is_empty() {
        String::new()
    } else {
        format!(" where {}", constraints.join(" and "))
    };
    let recursive_query = format!(
        "select {key}, {local}, {parent}, {next_depth}, {}, {} from {} inner join {} on {join}{filter}",
        g.concat(&[path, separator, g.cast_text(&local)]),
        g.concat(&[order, order_separator, order_segment]),
        g.quote(table),
        g.quote(RECURSIVE),
    );

    let columns = [KEY, LOCAL, PARENT, M::DEPTH_NAME, M::PATH_NAME, ORDER]
        .map(str::to_owned)
        .to_vec();
    let with = With::new(
        [Expression::recursive(
            RECURSIVE,
            columns,
            &anchor_query,
            &recursive_query,
        )],
        format!("select * from {}", g.quote(RECURSIVE)),
    );

    Ok(M::new_query().join(
        with.into_table(g, name),
        col(format!("{name}.{KEY}")).eq(col(format!("{table}.{}", M::META.key.name()))),
    ))
}
