use std::collections::BTreeMap;

use serde::Serialize;

use super::ddl;
use super::model::{Column, DefaultConstraint, Module, ModuleKind, Name, Permission, Snapshot, Table, fold};

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Schema,
    Table,
    View,
    Function,
    Procedure,
    Trigger,
}

impl Kind {
    /// Spelled out kind by kind, so a new one has to say which way it is scripted.
    pub fn is_module(self) -> bool {
        match self {
            Kind::Schema | Kind::Table => false,
            Kind::View | Kind::Function | Kind::Procedure | Kind::Trigger => true,
        }
    }
}

impl From<ModuleKind> for Kind {
    fn from(k: ModuleKind) -> Self {
        match k {
            ModuleKind::View => Kind::View,
            ModuleKind::Procedure => Kind::Procedure,
            ModuleKind::Function => Kind::Function,
            ModuleKind::Trigger => Kind::Trigger,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    /// Only in the source: created.
    Add,
    /// In both, not the same: altered.
    Modify,
    /// Only in the target: dropped.
    Remove,
}

#[derive(Debug, Clone, Serialize)]
pub struct Difference {
    pub id: String,
    pub kind: Kind,
    pub schema: String,
    pub name: String,
    pub change: Change,
    /// DDL on each side; empty where the object doesn't exist.
    pub source: String,
    pub target: String,
}

impl Difference {
    fn new(kind: Kind, id: String, schema: &str, name: &str, source: Option<String>, target: Option<String>) -> Self {
        let change = match (&source, &target) {
            (Some(_), None) => Change::Add,
            (None, Some(_)) => Change::Remove,
            _ => Change::Modify,
        };
        Difference {
            id,
            kind,
            schema: schema.to_string(),
            name: name.to_string(),
            change,
            source: source.unwrap_or_default(),
            target: target.unwrap_or_default(),
        }
    }

    pub fn key(&self) -> String {
        Name::new(&self.schema, &self.name).key()
    }
}

pub fn same_default(a: Option<&DefaultConstraint>, b: Option<&DefaultConstraint>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            a.definition == b.definition && a.system_named == b.system_named && (a.system_named || fold(&a.name) == fold(&b.name))
        }
        _ => false,
    }
}

/// The columns hold the same thing; names and defaults are compared separately.
pub fn same_column(a: &Column, b: &Column) -> bool {
    if a.computed.is_some() || b.computed.is_some() {
        return a.computed == b.computed && (!a.computed.as_ref().is_some_and(|c| c.persisted) || a.nullable == b.nullable);
    }
    let collation = (a.default_collation && b.default_collation) || a.collation.as_deref().map(fold) == b.collation.as_deref().map(fold);
    fold(&a.data_type) == fold(&b.data_type) && a.nullable == b.nullable && a.identity == b.identity && a.rowguid == b.rowguid && collation
}

/// Column order doesn't count: it can't be changed without rebuilding the table.
fn same_table(a: &Table, b: &Table) -> bool {
    a.columns.len() == b.columns.len()
        && a.columns.iter().all(|x| {
            b.columns.iter().any(|y| x.name == y.name && same_column(x, y) && same_default(x.default.as_ref(), y.default.as_ref()))
        })
        && ddl::parts(a, &b.name) == ddl::parts(b, &b.name)
        && same_permissions(&a.permissions, &b.permissions, &b.name)
}

fn same_permissions(a: &[Permission], b: &[Permission], name: &Name) -> bool {
    ddl::permissions(a, name) == ddl::permissions(b, name)
}

/// The modules say the same thing; their permissions are compared separately.
pub fn same_definition(a: &Module, b: &Module) -> bool {
    a.type_code == b.type_code && a.definition.as_deref().map(ddl::normalize) == b.definition.as_deref().map(ddl::normalize)
}

fn same_module(a: &Module, b: &Module) -> bool {
    same_definition(a, b) && same_permissions(&a.permissions, &b.permissions, &b.name)
}

/// Pairs up two lists by key; either side may be missing.
fn pairs<'a, T>(source: &'a [T], target: &'a [T], key_of: impl Fn(&T) -> String) -> Vec<(Option<&'a T>, Option<&'a T>)> {
    let mut map: BTreeMap<String, (Option<&T>, Option<&T>)> = BTreeMap::new();
    for s in source {
        map.entry(key_of(s)).or_default().0 = Some(s);
    }
    for t in target {
        map.entry(key_of(t)).or_default().1 = Some(t);
    }
    map.into_values().collect()
}

/// The differences, and how many objects are the same on both sides.
pub fn diff(source: &Snapshot, target: &Snapshot) -> (Vec<Difference>, usize) {
    let mut out = Vec::new();
    let mut identical = 0;

    for (s, t) in pairs(&source.schemas, &target.schemas, |n| fold(n)) {
        if s.is_some() && t.is_some() {
            identical += 1;
            continue;
        }
        let name = s.or(t).unwrap();
        let sql = |n: &String| ddl::create_schema(n) + ";\n";
        out.push(Difference::new(Kind::Schema, format!("schema:{}", fold(name)), name, "", s.map(sql), t.map(sql)));
    }

    for (s, t) in pairs(&source.tables, &target.tables, |t| t.name.key()) {
        if let (Some(s), Some(t)) = (s, t)
            && same_table(s, t)
        {
            identical += 1;
            continue;
        }
        let name = &s.or(t).unwrap().name;
        let id = format!("table:{}", name.key());
        out.push(Difference::new(Kind::Table, id, &name.schema, &name.name, s.map(ddl::table), t.map(ddl::table)));
    }

    for (s, t) in pairs(&source.modules, &target.modules, |m| m.name.key()) {
        if let (Some(s), Some(t)) = (s, t)
            && same_module(s, t)
        {
            identical += 1;
            continue;
        }
        let m = s.or(t).unwrap();
        let id = format!("module:{}", m.name.key());
        out.push(Difference::new(m.kind.into(), id, &m.name.schema, &m.name.name, s.map(ddl::module), t.map(ddl::module)));
    }

    out.sort_by_key(|a| (a.kind, fold(&a.schema), fold(&a.name)));
    (out, identical)
}
