use std::collections::HashMap;

use crate::meta::full_type;
use crate::session::{Session, quote, text};
use crate::{Error, Result};

/// Names are matched without regard to case, as SQL Server's usual collations do:
/// treating `Users` and `users` as two tables would script a drop and a create.
pub fn fold(name: &str) -> String {
    name.to_lowercase()
}

/// Columns as a set: two lists of the same columns come out equal.
pub fn column_set<'a>(names: impl IntoIterator<Item = &'a String>) -> Vec<String> {
    let mut out: Vec<String> = names.into_iter().map(|n| fold(n)).collect();
    out.sort();
    out
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Name {
    pub schema: String,
    pub name: String,
}

impl Name {
    pub fn new(schema: impl Into<String>, name: impl Into<String>) -> Self {
        Name { schema: schema.into(), name: name.into() }
    }

    pub fn sql(&self) -> String {
        format!("{}.{}", quote(&self.schema), quote(&self.name))
    }

    pub fn key(&self) -> String {
        fold(&self.sql())
    }
}

#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub database: String,
    /// User schemas other than dbo.
    pub schemas: Vec<String>,
    pub tables: Vec<Table>,
    pub modules: Vec<Module>,
    /// Users and roles: a permission can only go to one the database has.
    pub principals: Vec<String>,
}

/// A permission on a table, view, procedure or function, or on one of its columns.
#[derive(Debug, Clone, Default)]
pub struct Permission {
    /// `GRANT`, `DENY` or `GRANT_WITH_GRANT_OPTION`.
    pub state: String,
    pub permission: String,
    pub grantee: String,
    pub column: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Table {
    pub name: Name,
    pub columns: Vec<Column>,
    /// Primary key and unique constraints.
    pub keys: Vec<Key>,
    pub indexes: Vec<Index>,
    pub foreign_keys: Vec<ForeignKey>,
    pub checks: Vec<Check>,
    /// Functions its computed columns, checks and defaults call.
    pub deps: Vec<Name>,
    pub permissions: Vec<Permission>,
}

#[derive(Debug, Clone, Default)]
pub struct Column {
    pub name: String,
    /// As written in DDL: `nvarchar(50)`, or `[schema].[name]` for a user-defined type.
    pub data_type: String,
    pub nullable: bool,
    pub collation: Option<String>,
    /// The collation is the database's own, so it isn't written out or compared.
    pub default_collation: bool,
    /// Seed and increment.
    pub identity: Option<(String, String)>,
    pub computed: Option<Computed>,
    pub rowguid: bool,
    pub default: Option<DefaultConstraint>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Computed {
    pub definition: String,
    pub persisted: bool,
}

/// `system_named`: the server made the name up (`DF__t__c__3B75D760`), so it differs
/// between databases and is neither compared nor written into scripts.
#[derive(Debug, Clone, Default)]
pub struct DefaultConstraint {
    pub name: String,
    pub system_named: bool,
    pub definition: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyColumn {
    pub name: String,
    pub descending: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Key {
    pub name: String,
    pub system_named: bool,
    pub primary: bool,
    pub clustered: bool,
    pub columns: Vec<KeyColumn>,
}

#[derive(Debug, Clone, Default)]
pub struct Index {
    pub name: String,
    pub unique: bool,
    pub clustered: bool,
    pub columns: Vec<KeyColumn>,
    pub included: Vec<String>,
    pub filter: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ForeignKey {
    pub name: String,
    pub system_named: bool,
    pub columns: Vec<String>,
    pub references: Name,
    pub ref_columns: Vec<String>,
    /// `NO ACTION`, `CASCADE`, `SET NULL` or `SET DEFAULT`.
    pub on_delete: String,
    pub on_update: String,
}

#[derive(Debug, Clone, Default)]
pub struct Check {
    pub name: String,
    pub system_named: bool,
    pub definition: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ModuleKind {
    #[default]
    View,
    Procedure,
    Function,
    Trigger,
}

impl ModuleKind {
    pub fn keyword(self) -> &'static str {
        match self {
            ModuleKind::View => "VIEW",
            ModuleKind::Procedure => "PROCEDURE",
            ModuleKind::Function => "FUNCTION",
            ModuleKind::Trigger => "TRIGGER",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Module {
    pub name: Name,
    pub kind: ModuleKind,
    /// `sys.objects.type`: a scalar function (FN) can't be altered into a table one (IF, TF).
    pub type_code: String,
    /// None when the module is encrypted.
    pub definition: Option<String>,
    pub ansi_nulls: bool,
    pub quoted_identifier: bool,
    /// The table or view a trigger is on.
    pub parent: Option<Name>,
    /// Objects it refers to, to create things in a workable order.
    pub deps: Vec<Name>,
    pub permissions: Vec<Permission>,
}

fn flag(row: &tiberius::Row, i: usize) -> bool {
    row.get::<bool, _>(i).unwrap_or(false)
}

fn id(row: &tiberius::Row) -> i32 {
    row.get::<i32, _>(0).unwrap_or(0)
}

fn optional(row: &tiberius::Row, i: usize) -> Option<String> {
    row.get::<&str, _>(i).map(str::to_string)
}

fn action(row: &tiberius::Row, i: usize) -> String {
    text(row, i).replace('_', " ")
}

pub async fn read(session: &mut Session, database: &str) -> Result<Snapshot> {
    let db = quote(database);
    let user_tables = format!("JOIN {db}.sys.tables tb ON tb.object_id = x.object_id AND tb.is_ms_shipped = 0");

    let rows = session.query("SELECT CAST(DATABASEPROPERTYEX(@P1, 'Collation') AS nvarchar(128))", &[&database]).await?;
    let db_collation = rows.first().and_then(|r| optional(r, 0)).unwrap_or_default();

    let rows = session
        .query(
            &format!(
                "SELECT s.name FROM {db}.sys.schemas s
                 WHERE s.schema_id < 16384 AND s.name NOT IN ('dbo', 'guest', 'INFORMATION_SCHEMA', 'sys')
                 ORDER BY s.name"
            ),
            &[],
        )
        .await?;
    let schemas = rows.iter().map(|r| text(r, 0)).collect();

    // Without it the server hides objects the login has no rights on, and returns NULL for what defaults,
    // checks, computed columns and modules say: all of that would compare as not being there.
    // Asked after the first query on the database, so one that doesn't exist is reported as that.
    let rows = session.query("SELECT CAST(HAS_PERMS_BY_NAME(@P1, 'DATABASE', 'VIEW DEFINITION') AS bit)", &[&database]).await?;
    if !rows.first().is_some_and(|r| flag(r, 0)) {
        return Err(Error::Invalid(format!(
            "This login lacks VIEW DEFINITION in {database}, so a comparison would show differences that don't exist. \
             Use a login that has it, or have it granted: GRANT VIEW DEFINITION TO [user];"
        )));
    }

    let rows = session
        .query(
            &format!(
                "SELECT t.object_id, s.name, t.name FROM {db}.sys.tables t
                 JOIN {db}.sys.schemas s ON s.schema_id = t.schema_id
                 WHERE t.is_ms_shipped = 0
                 ORDER BY s.name, t.name"
            ),
            &[],
        )
        .await?;
    let mut tables: Vec<Table> = Vec::new();
    let mut table_of: HashMap<i32, usize> = HashMap::new();
    for r in &rows {
        table_of.insert(id(r), tables.len());
        tables.push(Table { name: Name::new(text(r, 1), text(r, 2)), ..Table::default() });
    }

    let rows = session
        .query(
            &format!(
                "SELECT x.object_id, x.name, ts.name, t.name, t.is_user_defined, x.max_length, x.precision, x.scale,
                        x.is_nullable, x.collation_name, x.is_identity,
                        CAST(ic.seed_value AS nvarchar(40)), CAST(ic.increment_value AS nvarchar(40)),
                        cc.definition, cc.is_persisted, x.is_rowguidcol, dc.name, dc.definition, dc.is_system_named
                 FROM {db}.sys.columns x
                 {user_tables}
                 JOIN {db}.sys.types t ON t.user_type_id = x.user_type_id
                 JOIN {db}.sys.schemas ts ON ts.schema_id = t.schema_id
                 LEFT JOIN {db}.sys.identity_columns ic ON ic.object_id = x.object_id AND ic.column_id = x.column_id
                 LEFT JOIN {db}.sys.computed_columns cc ON cc.object_id = x.object_id AND cc.column_id = x.column_id
                 LEFT JOIN {db}.sys.default_constraints dc ON dc.object_id = x.default_object_id
                 ORDER BY x.object_id, x.column_id"
            ),
            &[],
        )
        .await?;
    for r in &rows {
        let Some(&t) = table_of.get(&id(r)) else { continue };
        let type_name = text(r, 3);
        let data_type = match flag(r, 4) {
            true => Name::new(text(r, 2), type_name).sql(),
            false => full_type(&type_name, r.get::<i16, _>(5).unwrap_or(0), r.get::<u8, _>(6).unwrap_or(0), r.get::<u8, _>(7).unwrap_or(0)),
        };
        let collation = optional(r, 9);
        tables[t].columns.push(Column {
            name: text(r, 1),
            data_type,
            nullable: r.get::<bool, _>(8).unwrap_or(true),
            default_collation: collation.as_deref().is_none_or(|c| c.eq_ignore_ascii_case(&db_collation)),
            collation,
            identity: flag(r, 10).then(|| (text(r, 11), text(r, 12))),
            computed: optional(r, 13).map(|definition| Computed { definition, persisted: flag(r, 14) }),
            rowguid: flag(r, 15),
            default: optional(r, 17).map(|definition| DefaultConstraint { name: text(r, 16), system_named: flag(r, 18), definition }),
        });
    }

    // Rowstore indexes only (types 1 and 2); the rows of one index are its columns in order.
    let rows = session
        .query(
            &format!(
                "SELECT x.object_id, x.index_id, x.name, x.type, x.is_unique, x.is_primary_key, x.is_unique_constraint,
                        x.filter_definition, CAST(ISNULL(kc.is_system_named, 0) AS bit),
                        c.name, ic.is_descending_key, ic.is_included_column
                 FROM {db}.sys.indexes x
                 {user_tables}
                 LEFT JOIN {db}.sys.key_constraints kc ON kc.parent_object_id = x.object_id AND kc.unique_index_id = x.index_id
                 JOIN {db}.sys.index_columns ic ON ic.object_id = x.object_id AND ic.index_id = x.index_id
                 JOIN {db}.sys.columns c ON c.object_id = ic.object_id AND c.column_id = ic.column_id
                 WHERE x.type IN (1, 2) AND x.is_hypothetical = 0
                 ORDER BY x.object_id, x.index_id, ic.is_included_column, ic.key_ordinal, ic.index_column_id"
            ),
            &[],
        )
        .await?;
    let mut last = (0, 0);
    let mut constraint = false;
    for r in &rows {
        let Some(&t) = table_of.get(&id(r)) else { continue };
        let table = &mut tables[t];
        let this = (id(r), r.get::<i32, _>(1).unwrap_or(0));
        if this != last {
            last = this;
            let clustered = r.get::<u8, _>(3) == Some(1);
            constraint = flag(r, 5) || flag(r, 6);
            match constraint {
                true => {
                    table.keys.push(Key { name: text(r, 2), system_named: flag(r, 8), primary: flag(r, 5), clustered, columns: Vec::new() })
                }
                false => table.indexes.push(Index {
                    name: text(r, 2),
                    unique: flag(r, 4),
                    clustered,
                    filter: optional(r, 7),
                    ..Index::default()
                }),
            }
        }
        let column = KeyColumn { name: text(r, 9), descending: flag(r, 10) };
        match (constraint, flag(r, 11)) {
            (true, _) => table.keys.last_mut().unwrap().columns.push(column),
            (false, false) => table.indexes.last_mut().unwrap().columns.push(column),
            (false, true) => table.indexes.last_mut().unwrap().included.push(column.name),
        }
    }

    let rows = session
        .query(
            &format!(
                "SELECT x.parent_object_id, x.name, x.is_system_named, rs.name, rt.name, pc.name, rc.name,
                        x.delete_referential_action_desc, x.update_referential_action_desc
                 FROM {db}.sys.foreign_keys x
                 JOIN {db}.sys.foreign_key_columns k ON k.constraint_object_id = x.object_id
                 JOIN {db}.sys.columns pc ON pc.object_id = k.parent_object_id AND pc.column_id = k.parent_column_id
                 JOIN {db}.sys.tables rt ON rt.object_id = k.referenced_object_id
                 JOIN {db}.sys.schemas rs ON rs.schema_id = rt.schema_id
                 JOIN {db}.sys.columns rc ON rc.object_id = k.referenced_object_id AND rc.column_id = k.referenced_column_id
                 ORDER BY x.parent_object_id, x.name, k.constraint_column_id"
            ),
            &[],
        )
        .await?;
    let mut last = (0, String::new());
    for r in &rows {
        let Some(&t) = table_of.get(&id(r)) else { continue };
        let fks = &mut tables[t].foreign_keys;
        let this = (id(r), text(r, 1));
        if this != last {
            fks.push(ForeignKey {
                name: this.1.clone(),
                system_named: flag(r, 2),
                references: Name::new(text(r, 3), text(r, 4)),
                on_delete: action(r, 7),
                on_update: action(r, 8),
                ..ForeignKey::default()
            });
            last = this;
        }
        let fk = fks.last_mut().unwrap();
        fk.columns.push(text(r, 5));
        fk.ref_columns.push(text(r, 6));
    }

    let rows = session
        .query(
            &format!(
                "SELECT x.parent_object_id, x.name, x.is_system_named, x.definition
                 FROM {db}.sys.check_constraints x
                 JOIN {db}.sys.tables tb ON tb.object_id = x.parent_object_id AND tb.is_ms_shipped = 0
                 ORDER BY x.parent_object_id, x.name"
            ),
            &[],
        )
        .await?;
    for r in &rows {
        let Some(&t) = table_of.get(&id(r)) else { continue };
        tables[t].checks.push(Check { name: text(r, 1), system_named: flag(r, 2), definition: text(r, 3) });
    }

    let rows = session
        .query(
            &format!(
                "SELECT o.object_id, s.name, o.name, RTRIM(o.type), m.definition, m.uses_ansi_nulls, m.uses_quoted_identifier,
                        ps.name, po.name
                 FROM {db}.sys.objects o
                 JOIN {db}.sys.schemas s ON s.schema_id = o.schema_id
                 LEFT JOIN {db}.sys.sql_modules m ON m.object_id = o.object_id
                 LEFT JOIN {db}.sys.objects po ON po.object_id = o.parent_object_id AND o.type = 'TR'
                 LEFT JOIN {db}.sys.schemas ps ON ps.schema_id = po.schema_id
                 WHERE o.type IN ('V', 'P', 'FN', 'IF', 'TF', 'TR') AND o.is_ms_shipped = 0
                 ORDER BY s.name, o.name"
            ),
            &[],
        )
        .await?;
    let mut modules: Vec<Module> = Vec::new();
    let mut module_of: HashMap<i32, usize> = HashMap::new();
    for r in &rows {
        let type_code = text(r, 3);
        module_of.insert(id(r), modules.len());
        modules.push(Module {
            name: Name::new(text(r, 1), text(r, 2)),
            kind: match type_code.as_str() {
                "V" => ModuleKind::View,
                "P" => ModuleKind::Procedure,
                "TR" => ModuleKind::Trigger,
                _ => ModuleKind::Function,
            },
            type_code,
            definition: optional(r, 4),
            ansi_nulls: r.get::<bool, _>(5).unwrap_or(true),
            quoted_identifier: r.get::<bool, _>(6).unwrap_or(true),
            parent: optional(r, 8).map(|name| Name::new(text(r, 7), name)),
            deps: Vec::new(),
            permissions: Vec::new(),
        });
    }

    let rows = session
        .query(
            &format!(
                "SELECT DISTINCT d.referencing_id, rs.name, ro.name
                 FROM {db}.sys.sql_expression_dependencies d
                 JOIN {db}.sys.objects ro ON ro.object_id = d.referenced_id
                 JOIN {db}.sys.schemas rs ON rs.schema_id = ro.schema_id
                 WHERE d.referencing_class = 1 AND d.referenced_class = 1 AND d.referenced_id <> d.referencing_id"
            ),
            &[],
        )
        .await?;
    for r in &rows {
        let dep = Name::new(text(r, 1), text(r, 2));
        if let Some(&m) = module_of.get(&id(r)) {
            modules[m].deps.push(dep);
        } else if let Some(&t) = table_of.get(&id(r)) {
            tables[t].deps.push(dep);
        }
    }

    // State R is a column's exception to a grant on the whole object; it isn't a permission of its own.
    let rows = session
        .query(
            &format!(
                "SELECT p.major_id, p.state_desc, p.permission_name, pr.name, c.name
                 FROM {db}.sys.database_permissions p
                 JOIN {db}.sys.database_principals pr ON pr.principal_id = p.grantee_principal_id
                 LEFT JOIN {db}.sys.columns c ON c.object_id = p.major_id AND c.column_id = p.minor_id AND p.minor_id > 0
                 WHERE p.class = 1 AND p.state IN ('G', 'D', 'W')
                 ORDER BY p.major_id, pr.name, p.permission_name"
            ),
            &[],
        )
        .await?;
    for r in &rows {
        let permission = Permission { state: text(r, 1), permission: text(r, 2), grantee: text(r, 3), column: optional(r, 4) };
        if let Some(&t) = table_of.get(&id(r)) {
            tables[t].permissions.push(permission);
        } else if let Some(&m) = module_of.get(&id(r)) {
            modules[m].permissions.push(permission);
        }
    }

    let rows = session.query(&format!("SELECT name FROM {db}.sys.database_principals"), &[]).await?;
    let principals = rows.iter().map(|r| text(r, 0)).collect();

    Ok(Snapshot { database: database.to_string(), schemas, tables, modules, principals })
}
