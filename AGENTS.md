# Conventions for laravel-adjacency-list

This crate is a package for [laravel-rust](https://docs.rs/laravel-rust), a port of
[`staudenmeir/laravel-adjacency-list`](https://github.com/staudenmeir/laravel-adjacency-list). It follows
the conventions of Spatie's laravel-rust packages (`spatie-laravel-query-builder`,
`spatie-laravel-permission`) and of the framework itself. Review every change against these rules.

## Rust API

1. Follow the [Rust API Guidelines](https://rust-lang.github.io/api-guidelines/).
2. Every public type implements `Debug` (the `missing_debug_implementations` lint enforces it).
3. Every public item has documentation (`missing_docs`). A public function whose result fails documents
   its failures in an `# Errors` section (`clippy::missing_errors_doc`, part of `clippy::pedantic`).
4. Expected failures return `laravel::Error`, never panic. A panic is acceptable only for a broken
   invariant of this crate, with `unreachable!` and the reason.
5. No `unsafe` (`unsafe_code = "forbid"`).

## laravel-rust

6. Depend on `laravel-rust` with a caret requirement (`version = "0.5"`), never an exact pin (`=0.5.x`):
   an exact pin cannot be combined with applications on a newer patch.
7. Use the framework's public facade (`laravel::…`), never `laravel-rust-database` directly and never a
   `#[doc(hidden)]` item (`__name`). Today the crate needs none: the model's query comes from the
   implementor's `new_query`, and column values from the public `Model::META.columns`.
8. Reuse what the framework owns: relationships return the model's own `Builder<M>`, so filters, eager
   loads, counts and pagination are the framework's. Literals are escaped by `Connection::escape`.
   Never rebuild a paginator, an escaper or a model reader by hand.
9. The `WITH RECURSIVE` SQL lives in `src/cte.rs` and only there. It knows nothing about trees and only
   uses the public `laravel::db` facade, so it can become its own crate (a port of
   `staudenmeir/laravel-cte`). Every SQL difference between drivers is a `match` on `Driver` in its
   `Grammar`.
10. Values reach the recursive expression as escaped literals, because `db::raw!` takes run-time SQL
    only without bindings. Never format an unescaped value into SQL; identifiers go through
    `Grammar::quote`. When laravel-rust gains bindings for run-time raw SQL or a CTE builder, switch to
    it and drop the literals.

## Behaviour

11. Behaviour follows the PHP package unless the README's comparison table says otherwise: the same
    rows, depths (negative for ancestors) and paths for each relationship.
12. A relationship is a query builder. It must stay composable with `filter`, `order_by`, `count`,
    `paginate` and the scopes, and its models must hold only the model's own columns.

## Tests and docs

13. A bug fix comes with a regression test. Integration tests run a real laravel-rust application on
    in-memory SQLite (`tests/common`) against a fixed tree. The same tests run on PostgreSQL or MySQL
    when `POSTGRES_URL` or `MYSQL_URL` is set (`common::app`); only `tests/sql.rs`, which checks
    SQLite's SQL text, is SQLite-only. `tests/lost_connections.rs` needs either server, and
    `tests/vector_searches.rs` PostgreSQL with pgvector: run both servers before a release.
14. A change to the public API or to the SQL updates the README example and the comparison table
    with the PHP package, including the list of what is not ported.
15. `Cargo.lock` stays committed, including for this library, so CI and advisory checks are reproducible.
16. Nothing is pushed or published without the maintainer's say-so.
17. `scripts/check` must pass: formatting, clippy with `-D warnings`, tests, doctests, docs with
    `-D warnings`, and `cargo publish --dry-run`.
