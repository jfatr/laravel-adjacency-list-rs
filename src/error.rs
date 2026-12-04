//! The crate's errors. They travel inside [`laravel::Error`]; recover them with
//! `error.downcast_ref::<laravel_adjacency_list::Error>()`.

/// Why a recursive query couldn't be built. Database failures keep the framework's own error.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, laravel::errors::Status)]
pub enum Error {
    /// A key or parent key column that the trait names isn't a column of the model. Responds
    /// with `500`.
    #[error("`{model}` has no column `{column}`.")]
    #[status(500)]
    UnknownColumn {
        /// The model's name.
        model: &'static str,
        /// The column the trait names.
        column: &'static str,
    },
    /// A key value has no SQL literal form. The recursive expression is plain SQL, so its key
    /// values are written as literals: integers, text, UUIDs and ULIDs. Responds with `500`.
    #[error("A recursive query can't use the key value {0} as a literal.")]
    #[status(500)]
    UnsupportedKey(String),
}
