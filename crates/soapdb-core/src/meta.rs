//! Schema browsing. Every query names the database explicitly (`[db].sys.…`),
//! so one metadata session can serve all databases on the server.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::Result;
use crate::session::{Session, quote, text};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TableRef {
    pub database: String,
    pub schema: String,
    pub name: String,
}

impl TableRef {
    /// `[db].[schema].[name]`
    pub fn sql(&self) -> String {
        format!("{}.{}.{}", quote(&self.database), quote(&self.schema), quote(&self.name))
    }

    fn db(&self) -> String {
        quote(&self.database)
    }
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ObjectKind {
    Table,
    View,
    Procedure,
    Function,
}

#[derive(Debug, Clone, Serialize)]
pub struct DbObject {
    pub schema: String,
    pub name: String,
    pub kind: ObjectKind,
}

#[derive(Debug, Clone, Serialize)]
pub struct Database {
    pub name: String,
    /// Offline, restoring, or no access: shown but not expandable.
    pub available: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ColumnInfo {
    pub name: String,
    /// As declared, e.g. `nvarchar(50)` or an alias type name.
    pub data_type: String,
    /// The system type it is stored as, with length: what values are converted to.
    pub base_type: String,
    pub nullable: bool,
    pub identity: bool,
    pub computed: bool,
    /// Position in the primary key, from 1.
    pub primary_key: Option<u8>,
    pub default: Option<String>,
    /// CLR types (geography, hierarchyid, …): read as text, not editable.
    pub clr: bool,
    /// A grid edit can set it. Sent to the UI so it doesn't need its own copy of the rule.
    pub writable: bool,
}

impl ColumnInfo {
    pub fn base_name(&self) -> &str {
        self.base_type.split('(').next().unwrap_or("")
    }

    /// Can appear in `WHERE col = value` to find a row again.
    pub fn comparable(&self) -> bool {
        !self.clr && !matches!(self.base_name(), "text" | "ntext" | "image" | "xml" | "sql_variant" | "float" | "real")
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct IndexInfo {
    pub name: String,
    pub primary_key: bool,
    pub unique: bool,
    pub clustered: bool,
    pub columns: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ForeignKey {
    pub name: String,
    pub columns: Vec<String>,
    pub ref_schema: String,
    pub ref_table: String,
    pub ref_columns: Vec<String>,
}

pub async fn databases(session: &mut Session) -> Result<Vec<Database>> {
    let rows = session
        .query(
            "SELECT name, CAST(CASE WHEN state = 0 AND HAS_DBACCESS(name) = 1 THEN 1 ELSE 0 END AS bit)
             FROM sys.databases ORDER BY CASE WHEN database_id <= 4 THEN 1 ELSE 0 END, name",
            &[],
        )
        .await?;
    Ok(rows.iter().map(|r| Database { name: text(r, 0), available: r.get::<bool, _>(1).unwrap_or(false) }).collect())
}

#[derive(Debug, Clone, Serialize)]
pub struct Objects {
    /// Every user schema, empty ones too.
    pub schemas: Vec<String>,
    pub objects: Vec<DbObject>,
}

/// Tables, views, procedures and functions.
pub async fn objects(session: &mut Session, database: &str) -> Result<Objects> {
    let db = quote(database);
    let schemas = session
        .query(
            &format!(
                "SELECT s.name FROM {db}.sys.schemas s
                 WHERE s.schema_id < 16384 AND s.name NOT IN ('guest', 'INFORMATION_SCHEMA', 'sys')
                 ORDER BY CASE WHEN s.name = 'dbo' THEN 0 ELSE 1 END, s.name"
            ),
            &[],
        )
        .await?;
    let rows = session
        .query(
            &format!(
                "SELECT s.name, o.name, RTRIM(o.type) FROM {db}.sys.objects o
                 JOIN {db}.sys.schemas s ON s.schema_id = o.schema_id
                 WHERE o.type IN ('U', 'V', 'P', 'PC', 'FN', 'IF', 'TF', 'FS', 'FT') AND o.is_ms_shipped = 0
                 ORDER BY s.name, o.name"
            ),
            &[],
        )
        .await?;
    let objects = rows
        .iter()
        .map(|r| DbObject {
            schema: text(r, 0),
            name: text(r, 1),
            kind: match r.get::<&str, _>(2).unwrap_or("") {
                "U" => ObjectKind::Table,
                "V" => ObjectKind::View,
                "P" | "PC" => ObjectKind::Procedure,
                _ => ObjectKind::Function,
            },
        })
        .collect();
    Ok(Objects { schemas: schemas.iter().map(|r| text(r, 0)).collect(), objects })
}

fn full_type(name: &str, max_length: i16, precision: u8, scale: u8) -> String {
    match name {
        "varchar" | "char" | "varbinary" | "binary" => {
            format!("{name}({})", if max_length == -1 { "max".into() } else { max_length.to_string() })
        }
        "nvarchar" | "nchar" => format!("{name}({})", if max_length == -1 { "max".into() } else { (max_length / 2).to_string() }),
        "decimal" | "numeric" => format!("{name}({precision},{scale})"),
        "datetime2" | "time" | "datetimeoffset" => format!("{name}({scale})"),
        _ => name.to_string(),
    }
}

pub async fn columns(session: &mut Session, table: &TableRef) -> Result<Vec<ColumnInfo>> {
    let db = table.db();
    let rows = session
        .query(
            &format!(
                "SELECT c.name, t.name, bt.name, c.max_length, c.precision, c.scale,
                        c.is_nullable, c.is_identity, c.is_computed, ic.key_ordinal, dc.definition,
                        t.is_assembly_type, t.is_user_defined
                 FROM {db}.sys.columns c
                 JOIN {db}.sys.types t ON t.user_type_id = c.user_type_id
                 LEFT JOIN {db}.sys.types bt ON bt.user_type_id = t.system_type_id
                 LEFT JOIN {db}.sys.indexes i ON i.object_id = c.object_id AND i.is_primary_key = 1
                 LEFT JOIN {db}.sys.index_columns ic
                   ON ic.object_id = i.object_id AND ic.index_id = i.index_id AND ic.column_id = c.column_id
                 LEFT JOIN {db}.sys.default_constraints dc ON dc.object_id = c.default_object_id
                 WHERE c.object_id = OBJECT_ID(@P1)
                 ORDER BY c.column_id"
            ),
            &[&table.sql()],
        )
        .await?;
    Ok(rows
        .iter()
        .map(|r| {
            let (ml, p, sc) = (r.get::<i16, _>(3).unwrap_or(0), r.get::<u8, _>(4).unwrap_or(0), r.get::<u8, _>(5).unwrap_or(0));
            let clr = r.get::<bool, _>(11).unwrap_or(false);
            let user_defined = r.get::<bool, _>(12).unwrap_or(false);
            let type_name = text(r, 1);
            let base = if clr { type_name.clone() } else { r.get::<&str, _>(2).map(str::to_string).unwrap_or_else(|| type_name.clone()) };
            let base_type = full_type(&base, ml, p, sc);
            let (identity, computed) = (r.get::<bool, _>(7).unwrap_or(false), r.get::<bool, _>(8).unwrap_or(false));
            let writable = !computed && !identity && !clr && !matches!(base.as_str(), "timestamp" | "rowversion");
            ColumnInfo {
                name: text(r, 0),
                data_type: if user_defined { type_name } else { base_type.clone() },
                base_type,
                nullable: r.get::<bool, _>(6).unwrap_or(true),
                identity,
                computed,
                primary_key: r.get::<u8, _>(9),
                default: r.get::<&str, _>(10).map(str::to_string),
                clr,
                writable,
            }
        })
        .collect())
}

pub async fn indexes(session: &mut Session, table: &TableRef) -> Result<Vec<IndexInfo>> {
    let db = table.db();
    let rows = session
        .query(
            &format!(
                "SELECT i.name, i.is_primary_key, i.is_unique, CAST(CASE WHEN i.type = 1 THEN 1 ELSE 0 END AS bit), c.name
                 FROM {db}.sys.indexes i
                 JOIN {db}.sys.index_columns ic ON ic.object_id = i.object_id AND ic.index_id = i.index_id
                 JOIN {db}.sys.columns c ON c.object_id = ic.object_id AND c.column_id = ic.column_id
                 WHERE i.object_id = OBJECT_ID(@P1) AND i.name IS NOT NULL AND ic.is_included_column = 0
                 ORDER BY i.is_primary_key DESC, i.name, ic.key_ordinal"
            ),
            &[&table.sql()],
        )
        .await?;
    let mut out: Vec<IndexInfo> = Vec::new();
    for r in &rows {
        let name = text(r, 0);
        if out.last().is_none_or(|i| i.name != name) {
            out.push(IndexInfo {
                name,
                primary_key: r.get(1).unwrap_or(false),
                unique: r.get(2).unwrap_or(false),
                clustered: r.get(3).unwrap_or(false),
                columns: Vec::new(),
            });
        }
        out.last_mut().unwrap().columns.push(text(r, 4));
    }
    Ok(out)
}

pub async fn foreign_keys(session: &mut Session, table: &TableRef) -> Result<Vec<ForeignKey>> {
    let db = table.db();
    let rows = session
        .query(
            &format!(
                "SELECT fk.name, pc.name, rs.name, rt.name, rc.name
                 FROM {db}.sys.foreign_keys fk
                 JOIN {db}.sys.foreign_key_columns k ON k.constraint_object_id = fk.object_id
                 JOIN {db}.sys.columns pc ON pc.object_id = k.parent_object_id AND pc.column_id = k.parent_column_id
                 JOIN {db}.sys.tables rt ON rt.object_id = k.referenced_object_id
                 JOIN {db}.sys.schemas rs ON rs.schema_id = rt.schema_id
                 JOIN {db}.sys.columns rc ON rc.object_id = k.referenced_object_id AND rc.column_id = k.referenced_column_id
                 WHERE fk.parent_object_id = OBJECT_ID(@P1)
                 ORDER BY fk.name, k.constraint_column_id"
            ),
            &[&table.sql()],
        )
        .await?;
    let mut out: Vec<ForeignKey> = Vec::new();
    for r in &rows {
        let name = text(r, 0);
        if out.last().is_none_or(|f| f.name != name) {
            out.push(ForeignKey { name, columns: Vec::new(), ref_schema: text(r, 2), ref_table: text(r, 3), ref_columns: Vec::new() });
        }
        let fk = out.last_mut().unwrap();
        fk.columns.push(text(r, 1));
        fk.ref_columns.push(text(r, 4));
    }
    Ok(out)
}

/// Source of a view, procedure, function or trigger; None for tables or encrypted modules.
pub async fn definition(session: &mut Session, object: &TableRef) -> Result<Option<String>> {
    let db = object.db();
    let rows =
        session.query(&format!("SELECT definition FROM {db}.sys.sql_modules WHERE object_id = OBJECT_ID(@P1)"), &[&object.sql()]).await?;
    Ok(rows.first().and_then(|r| r.get::<&str, _>(0)).map(str::to_string))
}

/// schema → table/view → column names, for editor completion.
pub type CompletionSchema = BTreeMap<String, BTreeMap<String, Vec<String>>>;

pub async fn completion(session: &mut Session, database: &str) -> Result<CompletionSchema> {
    let db = quote(database);
    let rows = session
        .query(
            &format!(
                "SELECT TOP 100000 s.name, o.name, c.name
                 FROM {db}.sys.objects o
                 JOIN {db}.sys.schemas s ON s.schema_id = o.schema_id
                 JOIN {db}.sys.columns c ON c.object_id = o.object_id
                 WHERE o.type IN ('U', 'V') AND o.is_ms_shipped = 0
                 ORDER BY s.name, o.name, c.column_id"
            ),
            &[],
        )
        .await?;
    let mut out = CompletionSchema::new();
    for r in &rows {
        out.entry(text(r, 0)).or_default().entry(text(r, 1)).or_default().push(text(r, 2));
    }
    Ok(out)
}
