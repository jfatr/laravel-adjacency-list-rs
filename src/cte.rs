//! Recursive common table expressions (`WITH RECURSIVE`) as a table that laravel-rust queries can
//! join, the part of [`staudenmeir/laravel-cte`](https://github.com/staudenmeir/laravel-cte) that
//! the adjacency list needs.
//!
//! laravel-rust 0.2's query builder has no `WITH` clause, and the only public way to put SQL it
//! doesn't model into a query is [`db::raw!`](laravel::db::raw). A run-time SQL string reaches
//! `db::raw!` through `AssertSqlSafe`, which copies it verbatim, **without bindings**. So this
//! module writes the whole statement as text and the values in it as literals, escaped by the
//! connection's own [`AnyConnection::escape`]. Identifiers are quoted for the driver here,
//! because the framework's identifier quoting is private.
//!
//! The module only depends on the public `laravel::db` facade and knows nothing about trees, so
//! it can move to its own crate.

use laravel::db::sqlx::AssertSqlSafe;
use laravel::db::{self, AnyConnection, Driver, Literal, Raw, Value};

/// Writes SQL fragments for one connection's dialect: quoted identifiers, escaped literals, and
/// the few expressions that differ between SQLite, PostgreSQL and MySQL/MariaDB.
#[derive(Clone, Debug)]
pub struct Grammar {
    connection: AnyConnection,
}

impl Grammar {
    /// The grammar of `connection`.
    #[must_use]
    pub const fn new(connection: AnyConnection) -> Self {
        Self { connection }
    }

    /// The grammar of the connection named `name`, or of the default connection for `None`.
    ///
    /// # Errors
    ///
    /// Fails when the connection isn't configured.
    pub fn for_connection(name: Option<&str>) -> laravel::Result<Self> {
        let connection = match name {
            Some(name) => db::connection(name)?,
            None => db::default_connection()?,
        };
        Ok(Self::new(connection))
    }

    /// The connection's driver.
    #[must_use]
    pub fn driver(&self) -> Driver {
        self.connection.driver()
    }

    /// `name` quoted as an identifier. A dotted name, such as `schema.table`, quotes each part.
    #[must_use]
    pub fn quote(&self, name: &str) -> String {
        let quote = match self.driver() {
            Driver::MySql | Driver::MariaDb => '`',
            Driver::Postgres | Driver::Sqlite => '"',
        };
        name.split('.')
            .map(|part| {
                let escaped = part.replace(quote, &format!("{quote}{quote}"));
                format!("{quote}{escaped}{quote}")
            })
            .collect::<Vec<_>>()
            .join(".")
    }

    /// The column `column` of `table`, both quoted.
    #[must_use]
    pub fn column(&self, table: &str, column: &str) -> String {
        format!("{}.{}", self.quote(table), self.quote(column))
    }

    /// `value` as an escaped SQL literal.
    ///
    /// # Errors
    ///
    /// Fails for a value that has no literal form here (dates, decimals, JSON, binary, vectors)
    /// and for text that contains a NUL character.
    pub fn literal(&self, value: &Value<'_>) -> laravel::Result<String> {
        let literal: Literal<'_> = match value {
            Value::Boolean(value) => (*value).into(),
            Value::SmallInteger(value) => (*value).into(),
            Value::Integer(value) => (*value).into(),
            Value::BigInteger(value) => (*value).into(),
            Value::UnsignedInteger(value) => (*value).into(),
            Value::Text(value) => value.as_deref().into(),
            Value::Uuid(value) => value.map(|value| value.to_string()).into(),
            Value::Ulid(value) => value.map(|value| value.to_string()).into(),
            other => {
                return Err(laravel::Error::from(crate::Error::UnsupportedKey(format!(
                    "{other:?}"
                ))));
            }
        };
        Ok(self.connection.escape(literal)?.as_str().to_owned())
    }

    /// `text` as an escaped SQL string literal.
    ///
    /// # Errors
    ///
    /// Fails when `text` contains a NUL character.
    pub fn string(&self, text: &str) -> laravel::Result<String> {
        Ok(self.connection.escape(text)?.as_str().to_owned())
    }

    /// `expr` cast to text that a recursive expression may keep growing: `text` on SQLite and
    /// PostgreSQL, `char(65535)` on MySQL, where a recursive column keeps the anchor's length.
    #[must_use]
    pub fn cast_text(&self, expr: &str) -> String {
        match self.driver() {
            Driver::MySql | Driver::MariaDb => format!("cast({expr} as char(65535))"),
            Driver::Postgres | Driver::Sqlite => format!("cast({expr} as text)"),
        }
    }

    /// The concatenation of `parts`: `||` on SQLite and PostgreSQL, `concat()` on MySQL.
    #[must_use]
    pub fn concat(&self, parts: &[String]) -> String {
        match self.driver() {
            Driver::MySql | Driver::MariaDb => format!("concat({})", parts.join(", ")),
            Driver::Postgres | Driver::Sqlite => format!("({})", parts.join(" || ")),
        }
    }

    /// The integer `expr` as digits whose text order is number order, over the whole `i64` and
    /// `u64` range: a sign digit (`0` for a negative, `1` otherwise), then the value left-padded
    /// with zeros to `width` digits. A negative is written as its distance from `i64::MIN`
    /// (`9223372036854775807 + (expr + 1)`), so that `-10` comes before `-2`. The text holds
    /// digits only, so a collation that ignores punctuation keeps the order.
    ///
    /// # Errors
    ///
    /// Fails when the connection can't escape the sign digits, which it always can.
    pub fn padded_integer(&self, expr: &str, width: u8) -> laravel::Result<String> {
        let pad = |expr: &str| match self.driver() {
            Driver::Sqlite => format!("printf('%0{width}d', {expr})"),
            Driver::Postgres => format!("lpad(cast({expr} as text), {width}, '0')"),
            Driver::MySql | Driver::MariaDb => format!("lpad({expr}, {width}, '0')"),
        };
        let negative = self.concat(&[
            self.string("0")?,
            pad(&format!("9223372036854775807 + ({expr} + 1)")),
        ]);
        let positive = self.concat(&[self.string("1")?, pad(expr)]);
        Ok(format!(
            "(case when {expr} < 0 then {negative} else {positive} end)"
        ))
    }
}

/// One common table expression of a [`With`] clause: `name (columns) as (query)`.
#[derive(Clone, Debug)]
pub struct Expression {
    name: String,
    columns: Vec<String>,
    query: String,
}

impl Expression {
    /// An expression `name` with the column names `columns` and the SQL `query`. A recursive
    /// expression's query is its anchor and its recursive part joined with `union all`, see
    /// [`Expression::recursive`].
    #[must_use]
    pub fn new(name: impl Into<String>, columns: Vec<String>, query: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            columns,
            query: query.into(),
        }
    }

    /// A recursive expression: `anchor union all recursive`.
    #[must_use]
    pub fn recursive(
        name: impl Into<String>,
        columns: Vec<String>,
        anchor: &str,
        recursive: &str,
    ) -> Self {
        Self::new(name, columns, format!("{anchor} union all {recursive}"))
    }
}

/// A statement with a `WITH RECURSIVE` clause, which compiles to SQL or to a derived table that
/// a query builder may join.
///
/// ```
/// use laravel_adjacency_list::cte::{Expression, With};
///
/// let numbers = Expression::recursive(
///     "numbers",
///     vec!["n".into()],
///     "select 1",
///     "select n + 1 from numbers where n < 10",
/// );
/// let with = With::new([numbers], "select n from numbers");
/// assert_eq!(
///     with.sql(&|name| format!("\"{name}\"")),
///     "with recursive \"numbers\" (\"n\") as (select 1 union all select n + 1 from numbers \
///      where n < 10) select n from numbers",
/// );
/// ```
#[derive(Clone, Debug)]
pub struct With {
    expressions: Vec<Expression>,
    body: String,
}

impl With {
    /// The statement `with recursive expressions body`. The `recursive` keyword is always
    /// written: SQLite, PostgreSQL and MySQL 8 accept it before non-recursive expressions too.
    #[must_use]
    pub fn new(expressions: impl IntoIterator<Item = Expression>, body: impl Into<String>) -> Self {
        Self {
            expressions: expressions.into_iter().collect(),
            body: body.into(),
        }
    }

    /// The statement's SQL, quoting expression and column names with `quote`.
    #[must_use]
    pub fn sql(&self, quote: &dyn Fn(&str) -> String) -> String {
        let expressions = self
            .expressions
            .iter()
            .map(|expression| {
                let columns = expression
                    .columns
                    .iter()
                    .map(|column| quote(column))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!(
                    "{} ({columns}) as ({})",
                    quote(&expression.name),
                    expression.query
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        format!("with recursive {expressions} {}", self.body)
    }

    /// The statement as a derived table named `alias`, to pass to a query's `join` or to
    /// [`db::table`]: `(with recursive ...) as alias`.
    ///
    /// SQLite, PostgreSQL and MySQL 8 all accept a `WITH` clause inside a derived table.
    #[must_use]
    pub fn into_table(self, grammar: &Grammar, alias: &str) -> Raw {
        let sql = format!(
            "({}) as {}",
            self.sql(&|name| grammar.quote(name)),
            grammar.quote(alias)
        );
        db::raw!(AssertSqlSafe(sql))
    }
}
