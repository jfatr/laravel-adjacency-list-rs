//! Recursive relationships for self-referencing [Laravel for Rust](https://crates.io/crates/laravel-rust)
//! models (adjacency lists): a port of
//! [`staudenmeir/laravel-adjacency-list`](https://github.com/staudenmeir/laravel-adjacency-list).
//!
//! Implement [`HasRecursiveRelationships`] for a model with a `parent_id` column to query its
//! ancestors, descendants, bloodline, siblings and whole trees with the model's own query
//! builder. The recursive queries join a `WITH RECURSIVE` expression that the [`cte`] module
//! writes for SQLite, PostgreSQL and MySQL 8. [`RecursiveScopes`] adds PHP's scopes (`is_root`,
//! `is_leaf`, `breadth_first`, `depth_first`, ...) to the query builder, and [`to_tree`] nests a
//! list of models.
//!
//! See the README for a full example and a comparison with the PHP package.

pub mod cte;
mod error;
mod node;
mod recursive;
mod scopes;

pub use error::Error;
pub use node::{Node, TreeNode, to_tree};
pub use recursive::{HasRecursiveRelationships, with_max_depth};
pub use scopes::RecursiveScopes;
