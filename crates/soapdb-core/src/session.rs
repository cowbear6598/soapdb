//! Every console and table tab gets its own connection, like Rider,
//! so a long query in one never blocks another.

use std::time::Duration;

use futures_util::TryStreamExt;
use serde::Serialize;
use tiberius::{AuthMethod, Client, Config, EncryptionLevel, QueryItem, SqlBrowser};
use tokio::net::TcpStream;
use tokio_util::compat::{Compat, TokioAsyncWriteCompatExt};
use tokio_util::sync::CancellationToken;

use crate::profile::{Encryption, Profile};
use crate::script;
use crate::value::{self, Cell, ResultColumn};
use crate::{Error, Result};

pub type Conn = Client<Compat<TcpStream>>;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

pub const LOGIN_FAILED: u32 = 18456;
pub const CANNOT_OPEN_DATABASE: u32 = 4060;

pub struct Session {
    pub(crate) client: Conn,
    /// Set once a connection error is seen; the owner reconnects instead of reusing it.
    broken: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ResultSet {
    pub columns: Vec<ResultColumn>,
    pub rows: Vec<Vec<Cell>>,
    /// Rows the server sent; more than `rows.len()` when the result was cut at the row limit.
    pub total: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct SessionInfo {
    pub database: String,
    /// `@@TRANCOUNT`: open transactions that still need a COMMIT or ROLLBACK.
    pub transactions: i32,
}

/// What one batch produced. `affected` is only known for a single plain DML statement.
#[derive(Debug, Default)]
pub struct BatchOutput {
    pub results: Vec<ResultSet>,
    pub affected: Option<u64>,
}

fn config(profile: &Profile, password: &str, database: Option<&str>) -> Config {
    let mut c = Config::new();
    let (host, instance) = profile.host_and_instance();
    c.host(host);
    if let Some(port) = profile.port {
        c.port(port);
    }
    if let Some(i) = instance {
        c.instance_name(i);
    }
    if let Some(db) = database.or(profile.database.as_deref()).filter(|d| !d.trim().is_empty()) {
        c.database(db.trim());
    }
    c.application_name("soapdb");
    c.authentication(AuthMethod::sql_server(&profile.user, password));
    c.encryption(match profile.encryption {
        Encryption::On => EncryptionLevel::On,
        Encryption::Required => EncryptionLevel::Required,
        Encryption::Off => EncryptionLevel::Off,
        Encryption::NotSupported => EncryptionLevel::NotSupported,
    });
    if profile.trust_server_certificate {
        c.trust_cert();
    }
    c
}

impl Session {
    pub async fn connect(profile: &Profile, password: &str, database: Option<&str>) -> Result<Self> {
        let mut config = config(profile, password, database);
        let attempt = async {
            // Azure SQL may redirect to another node once.
            for _ in 0..2 {
                let tcp = TcpStream::connect_named(&config).await?;
                tcp.set_nodelay(true)?;
                match Client::connect(config.clone(), tcp.compat_write()).await {
                    Ok(client) => return Ok(Session { client, broken: false }),
                    Err(tiberius::error::Error::Routing { host, port }) => {
                        config.host(host);
                        config.port(port);
                    }
                    Err(e) => return Err(Error::from(e)),
                }
            }
            Err(Error::Connection("too many redirects".into()))
        };
        tokio::time::timeout(CONNECT_TIMEOUT, attempt)
            .await
            .unwrap_or_else(|_| Err(Error::Connection(format!("timed out after {}s", CONNECT_TIMEOUT.as_secs()))))
    }

    pub fn is_broken(&self) -> bool {
        self.broken
    }

    pub(crate) fn track<T>(&mut self, r: Result<T>) -> Result<T> {
        if r.as_ref().is_err_and(Error::is_fatal) {
            self.broken = true;
        }
        r
    }

    pub async fn info(&mut self) -> Result<SessionInfo> {
        let rows = self.query("SELECT DB_NAME(), @@TRANCOUNT", &[]).await?;
        let row = rows.first().ok_or_else(|| Error::Invalid("no session info".into()))?;
        Ok(SessionInfo { database: text(row, 0), transactions: row.get::<i32, _>(1).unwrap_or(0) })
    }

    /// A plain batch, not `query`: `USE` inside sp_executesql wouldn't outlive the call.
    pub async fn use_database(&mut self, database: &str) -> Result<()> {
        let sql = format!("USE {}", quote(database));
        let r = async { Ok(self.client.simple_query(sql).await?.into_results().await.map(drop)?) }.await;
        self.track(r)
    }

    /// Runs one batch, keeping at most `max_rows` rows of each result.
    /// On cancel, tells the server to stop and returns `Error::Cancelled`.
    /// Results that arrived before an error are returned along with it.
    pub async fn run(&mut self, sql: &str, max_rows: usize, cancel: &CancellationToken) -> (BatchOutput, Option<Error>) {
        let mut out = BatchOutput::default();
        let outcome = cancel.run_until_cancelled(collect(&mut self.client, sql, max_rows, &mut out)).await;
        let err = match outcome {
            Some(r) => r.err(),
            None => {
                // Ask the server to stop, then make sure the connection still lines up
                // requests with responses: if the cancel acknowledgement went astray, every
                // later query would get the previous one's result.
                let _ = tokio::time::timeout(Duration::from_secs(10), self.client.cancel_query()).await;
                Some(match self.in_sync().await {
                    true => Error::Cancelled,
                    false => {
                        Error::Connection("Cancelled. The connection had to be reopened, so any open transaction was rolled back.".into())
                    }
                })
            }
        };
        if let Some(e) = &err {
            self.broken |= e.is_fatal();
        }
        (out, err)
    }

    /// Whether the server still answers. A session that doesn't is broken from here on.
    pub async fn ping(&mut self) -> bool {
        let alive = self.in_sync().await;
        self.broken |= !alive;
        alive
    }

    async fn in_sync(&mut self) -> bool {
        let marker = uuid::Uuid::new_v4().to_string();
        let check = async {
            let row = self.client.simple_query(format!("SELECT N'{marker}'")).await?.into_row().await?;
            Ok::<_, tiberius::error::Error>(row.and_then(|r| r.get::<&str, _>(0).map(str::to_string)))
        };
        matches!(tokio::time::timeout(Duration::from_secs(5), check).await, Ok(Ok(Some(m))) if m == marker)
    }

    /// For queries soapdb writes itself; parameters are `@P1`, `@P2`, ….
    pub(crate) async fn query(&mut self, sql: &str, params: &[&dyn tiberius::ToSql]) -> Result<Vec<tiberius::Row>> {
        let r = async { Ok(self.client.query(sql, params).await?.into_first_result().await?) }.await;
        self.track(r)
    }

    pub async fn close(self) {
        let _ = self.client.close().await;
    }
}

async fn collect(client: &mut Conn, sql: &str, max_rows: usize, out: &mut BatchOutput) -> Result<()> {
    if script::is_plain_dml(sql) {
        let r = client.execute(sql, &[]).await?;
        out.affected = Some(r.total());
        return Ok(());
    }
    let mut stream = client.simple_query(sql).await?;
    while let Some(item) = stream.try_next().await? {
        match item {
            QueryItem::Metadata(meta) => out.results.push(ResultSet {
                columns: meta.columns().iter().map(ResultColumn::from_column).collect(),
                rows: Vec::new(),
                total: 0,
            }),
            QueryItem::Row(row) => {
                let Some(set) = out.results.last_mut() else { continue };
                set.total += 1;
                if set.rows.len() < max_rows {
                    set.rows.push(row.cells().map(|(_, d)| value::cell(d)).collect());
                }
            }
        }
    }
    Ok(())
}

pub fn quote(name: &str) -> String {
    format!("[{}]", name.replace(']', "]]"))
}

pub fn literal(text: &str) -> String {
    format!("N'{}'", text.replace('\'', "''"))
}

pub(crate) fn text(row: &tiberius::Row, i: usize) -> String {
    row.get::<&str, _>(i).unwrap_or_default().to_string()
}
