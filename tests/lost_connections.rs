//! laravel-rust 0.5 repeats a query once when its connection drops. These tests drop it once the
//! server has run a recursive query, and lose the reply.
//!
//! They need a server, because SQLite has no connection to lose: set `POSTGRES_URL` or `MYSQL_URL`
//! with the driver's feature. Without one they check nothing, and say `SKIPPED`.
#![cfg(any(feature = "database-postgres", feature = "database-mysql"))]
#![allow(missing_docs)]

mod common;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use common::skip;
use laravel::Application;
use laravel::config::database::ConnectionConfig;
use laravel::db::{self, Builder};
use laravel::model::model;
use laravel_adjacency_list::{HasRecursiveRelationships, RecursiveScopes};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

#[model(connection = "proxied")]
struct Branch {
    id: i64,
    parent_id: Option<i64>,
}

impl HasRecursiveRelationships for Branch {
    fn new_query() -> Builder<Self> {
        Branch::query()
    }
}

/// No `refresh_database`: it runs each test in a transaction, where the framework repeats nothing.
fn app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DB_CONNECTION", "sqlite")
        .with_env("DATABASE_URL", "sqlite::memory:")
        .create()
}

/// A proxy in front of the database server that can lose a reply.
#[derive(Clone, Default)]
struct Proxy(Arc<Mutex<Fault>>);

#[derive(Default)]
struct Fault {
    /// Part of the statement whose reply is lost, until it's prepared.
    statement: Option<&'static str>,
    lost: usize,
}

impl Proxy {
    fn fault(&self) -> MutexGuard<'_, Fault> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Lose the reply to the next execution of a statement that contains `statement`.
    fn lose_reply_to(&self, statement: &'static str) -> laravel::Result<()> {
        // A new connection has no prepared statements, so the statement's text goes by again.
        db::connection("proxied")?.disconnect();
        self.fault().statement = Some(statement);
        Ok(())
    }

    /// How many replies were lost so far.
    fn lost(&self) -> usize {
        self.fault().lost
    }

    /// Whether `sent` prepares the statement to fail, which disarms the fault: the statement's
    /// second run, on a new connection, goes through.
    fn prepares(&self, sent: &[u8]) -> bool {
        let mut fault = self.fault();
        let found = fault.statement.is_some_and(|statement| {
            sent.windows(statement.len())
                .any(|window| window == statement.as_bytes())
        });
        if found {
            fault.statement = None;
        }
        found
    }

    async fn serve(self, mut client: TcpStream, server: String) -> std::io::Result<()> {
        let mut server = TcpStream::connect(server).await?;
        let (mut from_client, mut from_server) = (vec![0; 65536], vec![0; 65536]);
        // Both drivers prepare a statement in one round trip and execute it in the next.
        let mut prepared = false;
        loop {
            tokio::select! {
                read = client.read(&mut from_client) => {
                    let sent = &from_client[..read?];
                    if sent.is_empty() {
                        return Ok(());
                    }
                    server.write_all(sent).await?;
                    if prepared {
                        // The server replies once it has run the statement.
                        if server.read(&mut from_server).await? > 0 {
                            self.fault().lost += 1;
                        }
                        return Ok(());
                    }
                    prepared = self.prepares(sent);
                }
                read = server.read(&mut from_server) => {
                    let replied = &from_server[..read?];
                    if replied.is_empty() {
                        return Ok(());
                    }
                    client.write_all(replied).await?;
                }
            }
        }
    }
}

/// `url` pointed at `port` on this machine without TLS, which would hide the statements from the
/// proxy, and the server it named.
fn through(url: &str, port: u16) -> (String, String) {
    let mysql = url.starts_with("mysql");
    let start = url.find("://").expect("a URL") + 3;
    let end = url[start..].find('/').map_or(url.len(), |at| start + at);
    let host = url[start..end]
        .rfind('@')
        .map_or(start, |at| start + at + 1);
    let mut server = url[host..end].to_owned();
    if !server.contains(':') {
        server.push_str(if mysql { ":3306" } else { ":5432" });
    }
    let path = url[end..].split('?').next().unwrap_or_default();
    let plain = if mysql {
        "ssl-mode=disabled"
    } else {
        "sslmode=disable"
    };
    (
        format!("{}127.0.0.1:{port}{path}?{plain}", &url[..host]),
        server,
    )
}

/// The `proxied` connection with the branches, or `None` without a server:
///
/// ```text
/// 1 ─┬─ 2 ── 4      5
///    └─ 3
/// ```
async fn proxied() -> laravel::Result<Option<Proxy>> {
    let Ok(url) = std::env::var("POSTGRES_URL").or_else(|_| std::env::var("MYSQL_URL")) else {
        skip("set POSTGRES_URL or MYSQL_URL to lose a server's connection");
        return Ok(None);
    };
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let (url, server) = through(&url, listener.local_addr()?.port());
    let proxy = Proxy::default();
    let serving = proxy.clone();
    tokio::spawn(async move {
        while let Ok((client, _)) = listener.accept().await {
            tokio::spawn(serving.clone().serve(client, server.clone()));
        }
    });

    db::manager().add_connection("proxied", ConnectionConfig::new(url));
    let connection = db::connection("proxied")?;
    for sql in [
        "drop table if exists branches",
        "create table branches (id bigint primary key, parent_id bigint)",
        "insert into branches (id, parent_id) values (1, null), (2, 1), (3, 1), (4, 2), (5, null)",
    ] {
        connection.query(sql).unprepared().await?;
    }
    Ok(Some(proxy))
}

/// The rows of a depth-first recursive query, with their depths and paths.
async fn nodes(query: Builder<Branch>) -> laravel::Result<Vec<(i64, i64, String)>> {
    let nodes = query.depth_first().get_nodes().await?;
    Ok(nodes
        .into_iter()
        .map(|node| (node.model.id, node.depth, node.path))
        .collect())
}

fn node(id: i64, depth: i64, path: &str) -> (i64, i64, String) {
    (id, depth, path.to_owned())
}

#[laravel::test(app = app)]
async fn a_recursive_query_is_repeated() -> laravel::Result<()> {
    let Some(proxy) = proxied().await? else {
        return Ok(());
    };
    let root = Branch::query().find(1).await?.expect("a branch");

    proxy.lose_reply_to("with recursive")?;
    assert_eq!(
        nodes(root.descendants()?).await?,
        [node(2, 1, "2"), node(4, 2, "2.4"), node(3, 1, "3")],
        "each row once"
    );
    assert_eq!(proxy.lost(), 1, "the query ran twice");

    proxy.lose_reply_to("with recursive")?;
    assert_eq!(root.descendants()?.count().await?, 3);
    assert_eq!(proxy.lost(), 2);
    Ok(())
}

#[laravel::test(app = app)]
async fn both_queries_of_tree_of_are_repeated() -> laravel::Result<()> {
    let Some(proxy) = proxied().await? else {
        return Ok(());
    };
    // The query that reads the anchors, then the recursive one.
    proxy.lose_reply_to("select")?;
    let tree = Branch::tree_of(Branch::query().filter(Branch::id.eq(2)), None).await?;
    assert_eq!(proxy.lost(), 1);
    proxy.lose_reply_to("with recursive")?;
    assert_eq!(nodes(tree).await?, [node(2, 0, "2"), node(4, 1, "2.4")]);
    assert_eq!(proxy.lost(), 2);
    Ok(())
}

#[laravel::test(app = app)]
async fn a_recursive_query_in_a_transaction_is_not_repeated() -> laravel::Result<()> {
    let Some(proxy) = proxied().await? else {
        return Ok(());
    };
    proxy.lose_reply_to("with recursive")?;
    let failed = db::connection("proxied")?
        .transaction(async |_tx| Branch::tree(None)?.get().await)
        .await;
    let error = failed.unwrap_err();
    assert!(db::is_lost_connection(&error), "{error}");
    assert_eq!(proxy.lost(), 1);

    // The next query gets a new connection.
    assert_eq!(Branch::tree(None)?.count().await?, 5);
    Ok(())
}
