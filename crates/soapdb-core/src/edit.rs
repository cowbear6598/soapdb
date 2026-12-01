use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::meta::{ColumnInfo, TableRef};
use crate::session::{ResultSet, Session, quote};
use crate::value::Cell;
use crate::{Error, Result};

#[derive(Debug, Clone, Deserialize)]
pub struct PageRequest {
    pub table: TableRef,
    /// A raw `WHERE` condition, as typed in the filter box.
    #[serde(default)]
    pub filter: String,
    /// A raw `ORDER BY` list; empty orders by the primary key.
    #[serde(default)]
    pub order: String,
    pub offset: u64,
    pub limit: u64,
}

/// One edited row. `original` holds the row as loaded, column name → value,
/// and is how the row is found again.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Change {
    Insert { values: BTreeMap<String, Cell> },
    Update { original: BTreeMap<String, Cell>, values: BTreeMap<String, Cell> },
    Delete { original: BTreeMap<String, Cell> },
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Statement {
    pub sql: String,
    pub params: Vec<String>,
}

fn select_list(columns: &[ColumnInfo]) -> String {
    columns
        .iter()
        .map(|c| match c.clr {
            // geography, hierarchyid, …: tiberius can't read them, but their text form is useful.
            true => format!("{0}.ToString() AS {0}", quote(&c.name)),
            false => quote(&c.name),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn where_clause(filter: &str) -> String {
    // On its own lines so a trailing `--` comment in the filter can't swallow the rest.
    match filter.trim() {
        "" => String::new(),
        f => format!("\nWHERE (\n{f}\n)"),
    }
}

pub fn page_sql(req: &PageRequest, columns: &[ColumnInfo]) -> String {
    let mut pk: Vec<&ColumnInfo> = columns.iter().filter(|c| c.primary_key.is_some()).collect();
    pk.sort_by_key(|c| c.primary_key);
    let order = match req.order.trim() {
        "" if pk.is_empty() => "(SELECT NULL)".to_string(),
        "" => pk.iter().map(|c| quote(&c.name)).collect::<Vec<_>>().join(", "),
        o => format!("\n{o}\n"),
    };
    format!(
        "SELECT {} FROM {}{}\nORDER BY {order}\nOFFSET {} ROWS FETCH NEXT {} ROWS ONLY",
        select_list(columns),
        req.table.sql(),
        where_clause(&req.filter),
        req.offset,
        req.limit.max(1),
    )
}

/// The rows, and the SQL that read them (for "open in console").
pub async fn page(
    session: &mut Session,
    req: &PageRequest,
    columns: &[ColumnInfo],
    cancel: &CancellationToken,
) -> Result<(String, ResultSet)> {
    let sql = page_sql(req, columns);
    let (mut out, err) = session.run(&sql, req.limit as usize, cancel).await;
    if let Some(e) = err {
        return Err(e);
    }
    let set = out.results.pop().ok_or_else(|| Error::Invalid("the query returned no result".into()))?;
    Ok((sql, set))
}

pub async fn count(session: &mut Session, table: &TableRef, filter: &str) -> Result<u64> {
    let sql = format!("SELECT COUNT_BIG(*) FROM {}{}", table.sql(), where_clause(filter));
    let rows = session.query(&sql, &[]).await?;
    Ok(rows.first().and_then(|r| r.get::<i64, _>(0)).unwrap_or(0) as u64)
}

/// An expression turning the nvarchar parameter `@Pn` into the column's type,
/// reading the text exactly as `value::cell` writes it.
fn convert_expr(col: &ColumnInfo, n: usize) -> String {
    let p = format!("@P{n}");
    match col.base_name() {
        "binary" | "varbinary" | "image" => format!("CONVERT(varbinary(max), {p}, 1)"),
        "datetime" | "smalldatetime" | "datetime2" | "date" | "time" | "datetimeoffset" => {
            format!("CONVERT({}, {p}, 121)", col.base_type)
        }
        "text" => format!("CAST({p} AS varchar(max))"),
        "ntext" => format!("CAST({p} AS nvarchar(max))"),
        "sql_variant" => p,
        _ => format!("CAST({p} AS {})", col.base_type),
    }
}

struct Builder<'a> {
    columns: &'a [ColumnInfo],
    params: Vec<String>,
}

impl<'a> Builder<'a> {
    fn column(&self, name: &str) -> Result<&'a ColumnInfo> {
        self.columns.iter().find(|c| c.name == name).ok_or_else(|| Error::Invalid(format!("unknown column {name}")))
    }

    fn value(&mut self, col: &ColumnInfo, v: &Cell) -> String {
        match v {
            None => "NULL".into(),
            Some(text) => {
                self.params.push(text.clone());
                convert_expr(col, self.params.len())
            }
        }
    }

    fn writable(&self, name: &str) -> Result<&'a ColumnInfo> {
        let col = self.column(name)?;
        if !col.writable {
            return Err(Error::Invalid(format!("column {name} is read-only")));
        }
        Ok(col)
    }

    /// Primary key columns, or every comparable column when there is no key.
    fn key(&mut self, original: &BTreeMap<String, Cell>) -> Result<String> {
        let mut key: Vec<&ColumnInfo> = self.columns.iter().filter(|c| c.primary_key.is_some()).collect();
        if key.is_empty() {
            key = self.columns.iter().filter(|c| c.comparable()).collect();
        }
        if key.is_empty() {
            return Err(Error::Invalid("this table has no primary key or comparable columns to find rows by".into()));
        }
        let mut parts = Vec::new();
        for col in key {
            let v = original.get(&col.name).ok_or_else(|| Error::Invalid(format!("missing original value of {}", col.name)))?;
            parts.push(match v {
                None => format!("{} IS NULL", quote(&col.name)),
                Some(_) => format!("{} = {}", quote(&col.name), self.value(col, v)),
            });
        }
        Ok(parts.join(" AND "))
    }
}

pub fn statement(table: &TableRef, columns: &[ColumnInfo], change: &Change) -> Result<Statement> {
    let mut b = Builder { columns, params: Vec::new() };
    let t = table.sql();
    let sql = match change {
        Change::Insert { values } => {
            let (mut names, mut exprs) = (Vec::new(), Vec::new());
            for (name, v) in values {
                let col = b.writable(name)?;
                names.push(quote(name));
                exprs.push(b.value(col, v));
            }
            match names.is_empty() {
                true => format!("INSERT INTO {t} DEFAULT VALUES"),
                false => format!("INSERT INTO {t} ({}) VALUES ({})", names.join(", "), exprs.join(", ")),
            }
        }
        Change::Update { original, values } => {
            if values.is_empty() {
                return Err(Error::Invalid("nothing to update".into()));
            }
            let mut sets = Vec::new();
            for (name, v) in values {
                let col = b.writable(name)?;
                sets.push(format!("{} = {}", quote(name), b.value(col, v)));
            }
            let key = b.key(original)?;
            format!("UPDATE TOP (2) {t} SET {} WHERE {key}", sets.join(", "))
        }
        Change::Delete { original } => {
            let key = b.key(original)?;
            format!("DELETE TOP (2) FROM {t} WHERE {key}")
        }
    };
    Ok(Statement { sql, params: b.params })
}

/// Applies all changes in one transaction. Each UPDATE or DELETE must hit
/// exactly one row; otherwise everything is rolled back.
/// (`TOP (2)` caps the damage of a key that matches many rows before the rollback.)
pub async fn apply(session: &mut Session, table: &TableRef, columns: &[ColumnInfo], changes: &[Change]) -> Result<u64> {
    let statements = changes.iter().map(|c| statement(table, columns, c)).collect::<Result<Vec<_>>>()?;
    let r = run_in_transaction(session, &statements, changes).await;
    if r.as_ref().is_err_and(|e| !e.is_fatal()) {
        let _ = session.client.rollback_transaction().await;
    }
    session.track(r)
}

async fn run_in_transaction(session: &mut Session, statements: &[Statement], changes: &[Change]) -> Result<u64> {
    session.client.begin_transaction().await?;
    let mut total = 0;
    for (i, (st, change)) in statements.iter().zip(changes).enumerate() {
        let mut q = tiberius::Query::new(st.sql.as_str());
        for p in &st.params {
            q.bind(p.as_str());
        }
        let n = match q.execute(&mut session.client).await.map_err(Error::from) {
            Ok(r) => r.total(),
            Err(e) if e.is_fatal() => return Err(e),
            Err(e) => return Err(Error::Invalid(format!("change {}: {e}. Nothing was saved.", i + 1))),
        };
        if n != 1 && matches!(change, Change::Update { .. } | Change::Delete { .. }) {
            return Err(Error::Conflict(format!(
                "change {} would affect {} rows instead of 1 (the row was changed or removed, or the key is not unique). Nothing was saved.",
                i + 1,
                if n == 0 { "0" } else { "several" },
            )));
        }
        total += n;
    }
    session.client.commit_transaction().await?;
    Ok(total)
}
