//! [`RecursiveScopes`]: PHP's query scopes, as methods of the model's query builder.

use std::future::Future;

use laravel::db::{self, Builder, col};

use crate::node::Node;
use crate::recursive::{HasRecursiveRelationships, ORDER, qualified};

/// The scopes of `HasRecursiveRelationshipScopes`, on any query of a
/// [`HasRecursiveRelationships`] model.
///
/// [`is_root`](Self::is_root), [`has_parent`](Self::has_parent), [`is_leaf`](Self::is_leaf)
/// and [`has_children`](Self::has_children) work on any query of the model. The others read
/// the depth and path of a recursive query, such as [`HasRecursiveRelationships::tree`] or
/// [`HasRecursiveRelationships::descendants`], and fail on another query when it runs.
///
/// ```no_run
/// # use laravel::model::model;
/// # use laravel::db::Builder;
/// # #[model] pub struct Category { pub id: i64, pub parent_id: Option<i64> }
/// # impl laravel_adjacency_list::HasRecursiveRelationships for Category {
/// #     fn new_query() -> Builder<Self> { Category::query() }
/// # }
/// use laravel_adjacency_list::{HasRecursiveRelationships, RecursiveScopes};
///
/// # async fn example() -> laravel::Result<()> {
/// let leaves = Category::query().is_leaf().get().await?;
/// let tree = Category::tree(None)?.depth_first().get().await?;
/// let shallow = Category::tree(None)?
///     .filter(Category::depth_column().le(1))
///     .breadth_first()
///     .get()
///     .await?;
/// # Ok(()) }
/// ```
pub trait RecursiveScopes<M: HasRecursiveRelationships>: Sized {
    /// The nodes without a parent.
    #[must_use]
    // PHP's scope name: a filter on the query, not a predicate.
    #[allow(clippy::wrong_self_convention)]
    fn is_root(self) -> Self;

    /// The nodes with a parent.
    #[must_use]
    fn has_parent(self) -> Self;

    /// The nodes without children.
    #[must_use]
    // PHP's scope name: a filter on the query, not a predicate.
    #[allow(clippy::wrong_self_convention)]
    fn is_leaf(self) -> Self;

    /// The nodes without children, as [`is_leaf`](Self::is_leaf).
    #[must_use]
    fn doesnt_have_children(self) -> Self {
        self.is_leaf()
    }

    /// The nodes with at least one child.
    #[must_use]
    fn has_children(self) -> Self;

    /// Order a recursive query by depth, shallowest first.
    #[must_use]
    fn breadth_first(self) -> Self;

    /// Order a recursive query by path. Integer keys sort as numbers (see
    /// [`HasRecursiveRelationships::integer_local_key`]), so each node comes right before its
    /// subtree. Text keys sort as text, as in PHP: a sibling whose key sorts between a node and
    /// its children (`a-b` between `a` and `a.x`) can come between them.
    #[must_use]
    fn depth_first(self) -> Self;

    /// Run a recursive query and return each model with its depth and path. The models are
    /// read from the query's rows, without its eager loads.
    ///
    /// # Errors
    ///
    /// Fails when the query fails or isn't recursive.
    fn get_nodes(self) -> impl Future<Output = laravel::Result<Vec<Node<M>>>> + Send;
}

impl<M: HasRecursiveRelationships> RecursiveScopes<M> for Builder<M> {
    fn is_root(self) -> Self {
        self.filter(qualified::<M>(M::PARENT_KEY).is_null())
    }

    fn has_parent(self) -> Self {
        self.filter(qualified::<M>(M::PARENT_KEY).is_not_null())
    }

    fn is_leaf(self) -> Self {
        self.filter(qualified::<M>(M::local_key_name()).is_not_in(parents::<M>()))
    }

    fn has_children(self) -> Self {
        self.filter(qualified::<M>(M::local_key_name()).is_in(parents::<M>()))
    }

    fn breadth_first(self) -> Self {
        self.order_by(M::depth_column().asc())
    }

    fn depth_first(self) -> Self {
        self.order_by(col(format!("{}.{ORDER}", M::EXPRESSION_NAME)).asc())
    }

    fn get_nodes(self) -> impl Future<Output = laravel::Result<Vec<Node<M>>>> + Send {
        let rows = self
            .select_column(col(format!("{}.*", M::META.table)))
            .add_select([
                M::depth_column().alias(crate::node::DEPTH),
                M::path_column().alias(crate::node::PATH),
            ]);
        async move { rows.get::<Node<M>>().await }
    }
}

/// The parent keys in use: the nodes with children.
fn parents<M: HasRecursiveRelationships>() -> Builder {
    db::table(M::META.table)
        .select([M::PARENT_KEY])
        .filter(col(M::PARENT_KEY).is_not_null())
}
