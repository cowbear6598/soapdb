//! The same text is shown in the diff, compared to tell whether two constraints
//! are the same, and run to create them.

use std::collections::BTreeSet;

use super::model::{
    Check, Column, DefaultConstraint, ForeignKey, Index, Key, KeyColumn, Module, Name, Permission, Table, column_set, fold,
};
use crate::script;
use crate::session::quote;

fn names(columns: &[String]) -> String {
    columns.iter().map(|c| quote(c)).collect::<Vec<_>>().join(", ")
}

fn key_columns(columns: &[KeyColumn]) -> String {
    let one = |c: &KeyColumn| format!("{}{}", quote(&c.name), if c.descending { " DESC" } else { "" });
    columns.iter().map(one).collect::<Vec<_>>().join(", ")
}

/// `CONSTRAINT [name] `, or nothing for a name the server made up.
fn constraint(name: &str, system_named: bool) -> String {
    if system_named { String::new() } else { format!("CONSTRAINT {} ", quote(name)) }
}

pub fn default(d: &DefaultConstraint) -> String {
    format!("{}DEFAULT {}", constraint(&d.name, d.system_named), d.definition)
}

/// The column's type with its collation, as `ALTER COLUMN` and `CREATE TABLE` both take it.
/// `reset`: name the database's collation, to move a column off another one.
pub fn column_type(c: &Column, reset: bool) -> String {
    match (&c.collation, c.default_collation) {
        (Some(collation), false) => format!("{} COLLATE {collation}", c.data_type),
        (Some(_), true) if reset => format!("{} COLLATE DATABASE_DEFAULT", c.data_type),
        _ => c.data_type.clone(),
    }
}

pub fn null(c: &Column) -> &'static str {
    if c.nullable { "NULL" } else { "NOT NULL" }
}

pub fn column(c: &Column) -> String {
    let name = quote(&c.name);
    if let Some(computed) = &c.computed {
        let persisted = match (computed.persisted, c.nullable) {
            (false, _) => "",
            (true, true) => " PERSISTED",
            (true, false) => " PERSISTED NOT NULL",
        };
        return format!("{name} AS {}{persisted}", computed.definition);
    }
    let mut out = format!("{name} {}", column_type(c, false));
    if let Some((seed, increment)) = &c.identity {
        out += &format!(" IDENTITY({seed},{increment})");
    }
    if c.rowguid {
        out += " ROWGUIDCOL";
    }
    out += &format!(" {}", null(c));
    if let Some(d) = &c.default {
        out += &format!(" {}", default(d));
    }
    out
}

pub fn key(k: &Key) -> String {
    format!(
        "{}{} {} ({})",
        constraint(&k.name, k.system_named),
        if k.primary { "PRIMARY KEY" } else { "UNIQUE" },
        if k.clustered { "CLUSTERED" } else { "NONCLUSTERED" },
        key_columns(&k.columns)
    )
}

pub fn check(c: &Check) -> String {
    format!("{}CHECK {}", constraint(&c.name, c.system_named), c.definition)
}

pub fn foreign_key(f: &ForeignKey) -> String {
    let mut out = format!(
        "{}FOREIGN KEY ({}) REFERENCES {} ({})",
        constraint(&f.name, f.system_named),
        names(&f.columns),
        f.references.sql(),
        names(&f.ref_columns)
    );
    for (event, action) in [("DELETE", &f.on_delete), ("UPDATE", &f.on_update)] {
        if !action.is_empty() && action != "NO ACTION" {
            out += &format!(" ON {event} {action}");
        }
    }
    out
}

pub fn index(table: &Name, i: &Index) -> String {
    let mut out = format!(
        "CREATE {}{} INDEX {} ON {} ({})",
        if i.unique { "UNIQUE " } else { "" },
        if i.clustered { "CLUSTERED" } else { "NONCLUSTERED" },
        quote(&i.name),
        table.sql(),
        key_columns(&i.columns)
    );
    if !i.included.is_empty() {
        out += &format!(" INCLUDE ({})", names(&i.included));
    }
    if let Some(filter) = &i.filter {
        out += &format!(" WHERE {filter}");
    }
    out
}

pub fn add(table: &Name, clause: &str) -> String {
    format!("ALTER TABLE {} ADD {clause}", table.sql())
}

pub fn add_default(table: &Name, column: &str, d: &DefaultConstraint) -> String {
    add(table, &format!("{} FOR {}", default(d), quote(column)))
}

pub fn drop_constraint(table: &Name, name: &str) -> String {
    format!("ALTER TABLE {} DROP CONSTRAINT {}", table.sql(), quote(name))
}

pub fn drop_index(table: &Name, name: &str) -> String {
    format!("DROP INDEX {} ON {}", quote(name), table.sql())
}

pub fn drop_column(table: &Name, name: &str) -> String {
    format!("ALTER TABLE {} DROP COLUMN {}", table.sql(), quote(name))
}

pub fn drop_table(table: &Name) -> String {
    format!("DROP TABLE {}", table.sql())
}

pub fn create_schema(name: &str) -> String {
    format!("CREATE SCHEMA {}", quote(name))
}

pub fn drop_schema(name: &str) -> String {
    format!("DROP SCHEMA {}", quote(name))
}

/// A key, index or check: what has to step aside while the columns it uses change.
pub struct Part {
    /// As it reads in the table's DDL. Two parts are the same when this is.
    pub sql: String,
    /// The statement that puts it on a table that exists.
    pub create: String,
    pub drop: String,
    /// CREATE TABLE writes it, so a new table has it already.
    pub inline: bool,
    pub clustered: bool,
    /// The columns it names (folded), and an expression that may use more.
    pub columns: Vec<String>,
    pub expression: Option<String>,
    /// The columns it makes unique, as a `column_set`: foreign keys may point at them.
    pub unique: Option<Vec<String>>,
}

pub fn table_parts(t: &Table, name: &Name) -> Vec<Part> {
    let folded = |columns: &[KeyColumn]| columns.iter().map(|c| fold(&c.name)).collect::<Vec<_>>();
    let unique = |columns: &[KeyColumn]| column_set(columns.iter().map(|c| &c.name));
    let keys = t.keys.iter().map(|k| {
        let sql = key(k);
        Part {
            create: add(name, &sql),
            sql,
            drop: drop_constraint(name, &k.name),
            inline: true,
            clustered: k.clustered,
            columns: folded(&k.columns),
            expression: None,
            unique: Some(unique(&k.columns)),
        }
    });
    let indexes = t.indexes.iter().map(|i| {
        let sql = index(name, i);
        Part {
            create: sql.clone(),
            sql,
            drop: drop_index(name, &i.name),
            inline: false,
            clustered: i.clustered,
            columns: folded(&i.columns).into_iter().chain(i.included.iter().map(|c| fold(c))).collect(),
            expression: i.filter.clone(),
            unique: i.unique.then(|| unique(&i.columns)),
        }
    });
    let checks = t.checks.iter().map(|c| {
        let sql = check(c);
        Part {
            create: add(name, &sql),
            sql,
            drop: drop_constraint(name, &c.name),
            inline: true,
            clustered: false,
            columns: Vec::new(),
            expression: Some(c.definition.clone()),
            unique: None,
        }
    });
    keys.chain(indexes).chain(checks).collect()
}

/// Constraints in a fixed order, so the same table reads the same in both databases.
fn sorted(mut clauses: Vec<String>) -> Vec<String> {
    clauses.sort();
    clauses
}

pub fn create_table(t: &Table, with_foreign_keys: bool) -> String {
    let mut lines: Vec<String> = t.columns.iter().map(column).collect();
    lines.extend(sorted(t.keys.iter().filter(|k| k.primary).map(key).collect()));
    lines.extend(sorted(t.keys.iter().filter(|k| !k.primary).map(key).collect()));
    lines.extend(sorted(t.checks.iter().map(check).collect()));
    if with_foreign_keys {
        lines.extend(sorted(t.foreign_keys.iter().map(foreign_key).collect()));
    }
    format!("CREATE TABLE {} (\n    {}\n)", t.name.sql(), lines.join(",\n    "))
}

fn securable(p: &Permission, object: &Name) -> String {
    let column = p.column.as_ref().map(|c| format!(" ({})", quote(c))).unwrap_or_default();
    format!("{} ON OBJECT::{}{column}", p.permission, object.sql())
}

pub fn permission(p: &Permission, object: &Name) -> String {
    let (verb, option) = match p.state.as_str() {
        "DENY" => ("DENY", ""),
        "GRANT_WITH_GRANT_OPTION" => ("GRANT", " WITH GRANT OPTION"),
        _ => ("GRANT", ""),
    };
    format!("{verb} {} TO {}{option}", securable(p, object), quote(&p.grantee))
}

/// Takes back a grant or a deny. What the grantee passed on with a grant option goes too.
pub fn revoke(p: &Permission, object: &Name) -> String {
    let cascade = if p.state == "GRANT_WITH_GRANT_OPTION" { " CASCADE" } else { "" };
    format!("REVOKE {} FROM {}{cascade}", securable(p, object), quote(&p.grantee))
}

/// Permissions as they'd be written for an object called `name`, folded: the same on both sides when equal.
pub fn permissions(list: &[Permission], name: &Name) -> BTreeSet<String> {
    list.iter().map(|p| fold(&permission(p, name))).collect()
}

/// Statements that follow an object's own in the diff view, in a fixed order.
fn statements(list: impl Iterator<Item = String>) -> String {
    sorted(list.collect()).iter().map(|s| format!("\n{s};\n")).collect()
}

fn permission_lines(list: &[Permission], name: &Name) -> String {
    statements(list.iter().map(|p| permission(p, name)))
}

/// The whole table, for the diff view.
pub fn table(t: &Table) -> String {
    create_table(t, true) + ";\n" + &statements(t.indexes.iter().map(|i| index(&t.name, i))) + &permission_lines(&t.permissions, &t.name)
}

/// Keys, indexes, checks and foreign keys as they'd be written for a table called `name`.
pub fn parts(t: &Table, name: &Name) -> BTreeSet<String> {
    table_parts(t, name).into_iter().map(|p| p.sql).chain(t.foreign_keys.iter().map(foreign_key)).collect()
}

/// Line endings and trailing blanks don't make two modules different.
pub fn normalize(definition: &str) -> String {
    let lines: Vec<&str> = definition.lines().map(str::trim_end).collect();
    lines.join("\n").trim().to_string()
}

pub fn module(m: &Module) -> String {
    let definition = match &m.definition {
        Some(d) => normalize(d) + "\n",
        None => "-- Encrypted: the definition can't be read.\n".to_string(),
    };
    definition + &permission_lines(&m.permissions, &m.name)
}

pub fn drop_module(m: &Module) -> String {
    format!("DROP {} {}", m.kind.keyword(), m.name.sql())
}

/// The definition starting with `verb` (CREATE or ALTER) instead of whatever it was
/// stored with (`CREATE`, `CREATE OR ALTER`, `ALTER`). None if it doesn't start like one.
pub fn with_verb(definition: &str, verb: &str) -> Option<String> {
    let mut words = script::leading_words(definition);
    let (first, span) = words.next()?;
    if !first.eq_ignore_ascii_case("CREATE") && !first.eq_ignore_ascii_case("ALTER") {
        return None;
    }
    let mut end = span.end;
    if let (Some((or, _)), Some((alter, at))) = (words.next(), words.next())
        && or.eq_ignore_ascii_case("OR")
        && alter.eq_ignore_ascii_case("ALTER")
    {
        end = at.end;
    }
    Some(format!("{}{verb}{}", &definition[..span.start], &definition[end..]))
}
