//! Tables are worked out as a move from the target as it is to the target as it
//! should be: its own tables with the chosen ones replaced by the source's. Anything
//! standing in the way of a column change (indexes, keys, checks, defaults, and
//! foreign keys from any table) is dropped first and put back afterwards, so tables
//! that weren't chosen keep what they had.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use serde::Serialize;

use super::ddl;
use super::diff::{Change, Difference, Kind, same_column, same_default, same_definition};
use super::model::{Column, Module, ModuleKind, Name, Permission, Snapshot, Table, column_set, fold};
use crate::session::{literal, quote};

/// What the script's first batch sets: indexed views, filtered indexes and computed
/// columns can only be created or changed under these.
const SETTINGS: &str =
    "SET ANSI_NULLS, ANSI_PADDING, ANSI_WARNINGS, ARITHABORT, CONCAT_NULL_YIELDS_NULL, QUOTED_IDENTIFIER ON;\nSET NUMERIC_ROUNDABORT OFF;";

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// Data is lost.
    Danger,
    /// May fail on the data that is there, or something was left out of the script.
    Warning,
}

#[derive(Debug, Clone, Serialize)]
pub struct Warning {
    pub level: Level,
    pub object: String,
    pub text: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Script {
    /// Sent one at a time, in order. Empty when there is nothing to do.
    pub batches: Vec<String>,
    pub warnings: Vec<Warning>,
}

struct Warnings(Vec<Warning>);

impl Warnings {
    fn danger(&mut self, object: &Name, text: String) {
        self.0.push(Warning { level: Level::Danger, object: object.sql(), text });
    }

    fn warn(&mut self, object: &Name, text: String) {
        self.0.push(Warning { level: Level::Warning, object: object.sql(), text });
    }
}

/// Whether an expression the server stored (it brackets every column) uses one of the columns.
fn mentions(expression: &str, columns: &HashSet<String>) -> bool {
    let lower = fold(expression);
    columns.iter().any(|c| lower.contains(&quote(c)))
}

#[derive(Default)]
struct Tables {
    drop_foreign_keys: Vec<String>,
    drop_parts: Vec<String>,
    drop_tables: Vec<String>,
    create_tables: Vec<String>,
    alter: Vec<String>,
    /// Clustered ones first, so the others are built once.
    create_parts: Vec<(bool, String)>,
    create_foreign_keys: Vec<String>,
    dropped: HashSet<String>,
    created: Vec<Name>,
}

/// What changing one existing table's columns takes, and what that disturbs.
#[derive(Default)]
struct Columns {
    renames: Vec<String>,
    drop_recreated: Vec<String>,
    add_plain: Vec<String>,
    alter: Vec<String>,
    /// Computed ones first: they may use the others.
    drop: Vec<(bool, String)>,
    add_computed: Vec<String>,
    drop_defaults: Vec<String>,
    add_defaults: Vec<String>,
    /// Target columns that are altered, dropped or re-created.
    touched: HashSet<String>,
}

fn columns(t: &Table, d: &Table, w: &mut Warnings) -> Columns {
    let table = t.name.sql();
    let mut p = Columns::default();
    let wanted: HashMap<String, &Column> = d.columns.iter().map(|c| (fold(&c.name), c)).collect();
    let existing: HashSet<String> = t.columns.iter().map(|c| fold(&c.name)).collect();
    let mut recreate: Vec<(&Column, &Column)> = Vec::new();

    for tc in &t.columns {
        let k = fold(&tc.name);
        let Some(&dc) = wanted.get(&k) else {
            p.touched.insert(k);
            p.drop.push((tc.computed.is_none(), ddl::drop_column(&t.name, &tc.name)));
            if tc.computed.is_none() {
                w.danger(&t.name, format!("Column {} is dropped with its data.", quote(&tc.name)));
            }
            continue;
        };
        if tc.name != dc.name {
            let from = format!("{table}.{}", quote(&tc.name));
            p.renames.push(format!("EXEC sp_rename {}, {}, 'COLUMN'", literal(&from), literal(&dc.name)));
        }
        if same_column(tc, dc) {
            continue;
        }
        if tc.computed.is_some() || dc.computed.is_some() {
            recreate.push((tc, dc));
            continue;
        }
        if tc.identity != dc.identity {
            w.warn(&t.name, format!("Column {} differs in IDENTITY, which needs the table rebuilt. Not scripted.", quote(&tc.name)));
            continue;
        }
        p.touched.insert(k);
        let column = quote(&dc.name);
        if fold(&tc.data_type) != fold(&dc.data_type) {
            let text =
                format!("Column {column} changes from {} to {}; this fails if existing values don't fit.", tc.data_type, dc.data_type);
            w.warn(&t.name, text);
        }
        if tc.nullable && !dc.nullable {
            w.warn(&t.name, format!("Column {column} becomes NOT NULL; this fails if it holds NULLs."));
        }
        p.alter.push(format!(
            "ALTER TABLE {table} ALTER COLUMN {column} {} {}",
            ddl::column_type(dc, !tc.default_collation),
            ddl::null(dc)
        ));
        if tc.rowguid != dc.rowguid {
            p.alter.push(format!("ALTER TABLE {table} ALTER COLUMN {column} {} ROWGUIDCOL", if dc.rowguid { "ADD" } else { "DROP" }));
        }
    }

    // A computed column must make way while a column it uses changes.
    for tc in &t.columns {
        let k = fold(&tc.name);
        if let (Some(c), Some(&dc)) = (&tc.computed, wanted.get(&k))
            && !recreate.iter().any(|(r, _)| fold(&r.name) == k)
            && mentions(&c.definition, &p.touched)
        {
            recreate.push((tc, dc));
        }
    }
    let mut recreated: HashSet<String> = HashSet::new();
    for (tc, dc) in recreate {
        let k = fold(&tc.name);
        p.touched.insert(k.clone());
        recreated.insert(k);
        if tc.computed.is_none() {
            w.danger(&t.name, format!("Column {} becomes a computed column: it is dropped and its data is lost.", quote(&dc.name)));
        }
        p.drop_recreated.push(ddl::drop_column(&t.name, &dc.name));
        add(&mut p, &t.name, dc, w);
    }
    for dc in d.columns.iter().filter(|c| !existing.contains(&fold(&c.name))) {
        add(&mut p, &t.name, dc, w);
    }

    // A default steps aside for any change to its column, like the other parts do.
    for tc in &t.columns {
        let k = fold(&tc.name);
        let dc = wanted.get(&k).copied();
        if !p.touched.contains(&k) && dc.is_some_and(|dc| same_default(tc.default.as_ref(), dc.default.as_ref())) {
            continue;
        }
        if let Some(default) = &tc.default {
            p.drop_defaults.push(ddl::drop_constraint(&t.name, &default.name));
        }
        // A re-created column brings its default along.
        if let Some(dc) = dc.filter(|_| !recreated.contains(&k))
            && let Some(default) = &dc.default
        {
            p.add_defaults.push(ddl::add_default(&t.name, &dc.name, default));
        }
    }
    p
}

fn add(p: &mut Columns, table: &Name, c: &Column, w: &mut Warnings) {
    let sql = ddl::add(table, &ddl::column(c));
    if c.computed.is_some() {
        return p.add_computed.push(sql);
    }
    let fills_itself =
        c.nullable || c.default.is_some() || c.identity.is_some() || matches!(fold(&c.data_type).as_str(), "timestamp" | "rowversion");
    if !fills_itself {
        w.warn(table, format!("Column {} is added as NOT NULL without a default; this fails if the table has rows.", quote(&c.name)));
    }
    p.add_plain.push(sql);
}

/// What becomes of a table the target already has.
#[derive(Default)]
struct Plan {
    /// Columns that are altered, dropped or re-created.
    touched: HashSet<String>,
    /// The `column_set`s that stop being unique: foreign keys pointing at them must go too.
    lost_keys: Vec<Vec<String>>,
    /// Everything the table should end up with, as `ddl::parts` writes it.
    wanted: BTreeSet<String>,
    /// What it has already and nothing disturbs.
    stays: BTreeSet<String>,
}

fn tables(source: &Snapshot, target: &Snapshot, chosen: &[&Difference], permissions: &mut Permissions, w: &mut Warnings) -> Tables {
    let from_source: HashMap<String, &Table> = source.tables.iter().map(|t| (t.name.key(), t)).collect();
    let current: BTreeMap<String, &Table> = target.tables.iter().map(|t| (t.name.key(), t)).collect();

    let mut desired: BTreeMap<String, Cow<Table>> = current.iter().map(|(k, &t)| (k.clone(), Cow::Borrowed(t))).collect();
    for d in chosen.iter().filter(|d| d.kind == Kind::Table) {
        let k = d.key();
        match (d.change, from_source.get(&k), current.get(&k)) {
            (Change::Remove, _, _) => {
                desired.remove(&k);
            }
            (Change::Add, Some(&s), _) => {
                desired.insert(k, Cow::Borrowed(s));
            }
            // Keeps the target's spelling of the name.
            (Change::Modify, Some(&s), Some(&t)) => {
                desired.insert(k, Cow::Owned(Table { name: t.name.clone(), ..s.clone() }));
            }
            _ => {}
        }
    }

    let mut out = Tables::default();
    let mut plans: HashMap<String, Plan> = HashMap::new();

    for (k, &t) in &current {
        let Some(d) = desired.get(k) else {
            out.dropped.insert(k.clone());
            out.drop_tables.push(ddl::drop_table(&t.name));
            w.danger(&t.name, "The table is dropped with all its data.".into());
            continue;
        };
        let c = columns(t, d, w);
        let mut plan = Plan { wanted: ddl::parts(d, &t.name), ..Plan::default() };
        for part in ddl::table_parts(t, &t.name) {
            let disturbed =
                part.columns.iter().any(|n| c.touched.contains(n)) || part.expression.as_deref().is_some_and(|e| mentions(e, &c.touched));
            if plan.wanted.contains(&part.sql) && !disturbed {
                plan.stays.insert(part.sql);
            } else {
                out.drop_parts.push(part.drop);
                plan.lost_keys.extend(part.unique);
            }
        }
        out.drop_parts.extend(c.drop_defaults);
        out.create_parts.extend(c.add_defaults.into_iter().map(|sql| (false, sql)));

        let mut drops = c.drop;
        drops.sort_by_key(|(plain, _)| *plain);
        out.alter.extend(c.renames);
        out.alter.extend(c.drop_recreated);
        out.alter.extend(c.add_plain);
        out.alter.extend(c.alter);
        out.alter.extend(drops.into_iter().map(|(_, sql)| sql));
        out.alter.extend(c.add_computed);
        plan.touched = c.touched;
        plans.insert(k.clone(), plan);
    }

    // Foreign keys go last: whether one must be dropped depends on the table it points at.
    for (k, &t) in &current {
        for fk in &t.foreign_keys {
            let to = fk.references.key();
            let drop = ddl::drop_constraint(&t.name, &fk.name);
            if out.dropped.contains(k) {
                // So tables that point at each other can be dropped in any order.
                if &to != k {
                    out.drop_foreign_keys.push(drop);
                }
                continue;
            }
            let sql = ddl::foreign_key(fk);
            let theirs = column_set(&fk.ref_columns);
            let disturbed = fk.columns.iter().any(|c| plans[k].touched.contains(&fold(c)))
                || out.dropped.contains(&to)
                || plans.get(&to).is_some_and(|p| theirs.iter().any(|c| p.touched.contains(c)) || p.lost_keys.contains(&theirs));
            let plan = plans.get_mut(k).unwrap();
            if !disturbed && plan.wanted.contains(&sql) {
                plan.stays.insert(sql);
            } else {
                out.drop_foreign_keys.push(drop);
            }
        }
    }

    let nothing = BTreeSet::new();
    for (k, d) in &desired {
        let existing = current.get(k);
        // An existing table goes by the target's spelling of its name.
        let name = existing.map_or(&d.name, |t| &t.name);
        let stays = plans.get(k).map_or(&nothing, |p| &p.stays);
        permissions.change(name, &d.permissions, existing.map_or(&[], |t| &t.permissions), w);
        if existing.is_none() {
            out.create_tables.push(ddl::create_table(d, false));
            out.created.push(d.name.clone());
        }
        for part in ddl::table_parts(d, name) {
            if !stays.contains(&part.sql) && !(existing.is_none() && part.inline) {
                out.create_parts.push((!part.clustered, part.create));
            }
        }
        for fk in &d.foreign_keys {
            let sql = ddl::foreign_key(fk);
            if stays.contains(&sql) {
                continue;
            }
            if !desired.contains_key(&fk.references.key()) {
                let what = if fk.system_named { "A foreign key".to_string() } else { format!("Foreign key {}", quote(&fk.name)) };
                w.warn(name, format!("{what} points at {}, which the target won't have. Not scripted.", fk.references.sql()));
                continue;
            }
            out.create_foreign_keys.push(ddl::add(name, &sql));
        }
    }
    // Stable: within clustered and the rest, the order above stands.
    out.create_parts.sort_by_key(|(later, _)| *later);
    out
}

/// Dependencies before what depends on them. A cycle is cut wherever it is entered.
fn in_order<'a>(items: &[&'a Module]) -> Vec<&'a Module> {
    fn visit<'a>(i: usize, items: &[&'a Module], index: &HashMap<String, usize>, seen: &mut [bool], out: &mut Vec<&'a Module>) {
        if std::mem::replace(&mut seen[i], true) {
            return;
        }
        for dep in &items[i].deps {
            if let Some(&j) = index.get(&dep.key()) {
                visit(j, items, index, seen, out);
            }
        }
        out.push(items[i]);
    }
    let index: HashMap<String, usize> = items.iter().enumerate().map(|(i, m)| (m.name.key(), i)).collect();
    let mut seen = vec![false; items.len()];
    let mut out = Vec::new();
    for i in 0..items.len() {
        visit(i, items, &index, &mut seen, &mut out);
    }
    out
}

/// A module's batch, preceded by the two settings stored with it when they change.
struct Batches {
    list: Vec<String>,
    ansi_nulls: bool,
    quoted_identifier: bool,
}

impl Batches {
    fn module(&mut self, m: &Module, sql: &str) {
        let on = |b: bool| if b { "ON" } else { "OFF" };
        if (m.ansi_nulls, m.quoted_identifier) != (self.ansi_nulls, self.quoted_identifier) {
            (self.ansi_nulls, self.quoted_identifier) = (m.ansi_nulls, m.quoted_identifier);
            self.list.push(format!("SET ANSI_NULLS {};\nSET QUOTED_IDENTIFIER {};", on(m.ansi_nulls), on(m.quoted_identifier)));
        }
        self.list.push(sql.to_string());
    }
}

/// Moves an object's permissions from what it `has` to what is `wanted`.
struct Permissions {
    /// The target's users and roles, folded.
    principals: HashSet<String>,
    revoke: Vec<String>,
    grant: Vec<String>,
}

impl Permissions {
    fn change(&mut self, name: &Name, wanted: &[Permission], has: &[Permission], w: &mut Warnings) {
        let had = ddl::permissions(has, name);
        let keeps = ddl::permissions(wanted, name);
        self.revoke.extend(has.iter().filter(|p| !keeps.contains(&fold(&ddl::permission(p, name)))).map(|p| ddl::revoke(p, name)));
        let mut missing: BTreeSet<&str> = BTreeSet::new();
        for p in wanted.iter().filter(|p| !had.contains(&fold(&ddl::permission(p, name)))) {
            match self.principals.contains(&fold(&p.grantee)) {
                true => self.grant.push(ddl::permission(p, name)),
                false => _ = missing.insert(&p.grantee),
            }
        }
        for grantee in missing {
            w.warn(
                name,
                format!("{} isn't a user or role in the target, so its permissions can't be given. Not scripted.", quote(grantee)),
            );
        }
    }
}

pub fn script(source: &Snapshot, target: &Snapshot, differences: &[Difference], selected: &HashSet<String>) -> Script {
    let chosen: Vec<&Difference> = differences.iter().filter(|d| selected.contains(&d.id)).collect();
    let mut w = Warnings(Vec::new());
    let mut permissions =
        Permissions { principals: target.principals.iter().map(|p| fold(p)).collect(), revoke: Vec::new(), grant: Vec::new() };
    let t = tables(source, target, &chosen, &mut permissions, &mut w);

    let from_source: HashMap<String, &Module> = source.modules.iter().map(|m| (m.name.key(), m)).collect();
    let current: HashMap<String, &Module> = target.modules.iter().map(|m| (m.name.key(), m)).collect();
    let mut drops: Vec<&Module> = Vec::new();
    let mut writes: HashMap<String, String> = HashMap::new();
    let mut creates: Vec<&Module> = Vec::new();
    let mut alters: Vec<&Module> = Vec::new();
    for d in chosen.iter().filter(|d| d.kind.is_module()) {
        let k = d.key();
        let (s, old) = (from_source.get(&k).copied(), current.get(&k).copied());
        if d.change == Change::Remove {
            drops.extend(old);
            continue;
        }
        let Some(s) = s else { continue };
        // A scalar function can't be altered into a table one, nor a view into a procedure.
        let alter = old.is_some_and(|o| o.type_code == s.type_code);
        // A module that differs only in its permissions is left alone.
        if !old.is_some_and(|o| same_definition(s, o)) {
            let verb = if alter { "ALTER" } else { "CREATE" };
            let Some(sql) = s.definition.as_deref().and_then(|def| ddl::with_verb(ddl::normalize(def).as_str(), verb)) else {
                w.warn(&s.name, "The source definition is encrypted or doesn't start with CREATE. Not scripted.".into());
                continue;
            };
            writes.insert(k, sql);
            match alter {
                true => alters.push(s),
                false => {
                    drops.extend(old);
                    creates.push(s);
                }
            }
        }
        // ALTER keeps the permissions; a module that is dropped and created starts with none.
        match old.filter(|_| alter) {
            Some(o) => permissions.change(&o.name, &s.permissions, &o.permissions, &mut w),
            None => permissions.change(&s.name, &s.permissions, &[], &mut w),
        }
    }

    // A trigger goes with its table.
    drops.retain(|m| !m.parent.as_ref().is_some_and(|p| t.dropped.contains(&p.key())));
    // Functions the target's tables use can only go once the tables have let go of them.
    let used_by_tables: HashSet<String> = target.tables.iter().flat_map(|t| t.deps.iter().map(Name::key)).collect();
    let mut drop_order = in_order(&drops);
    drop_order.reverse();
    drop_order.sort_by_key(|m| m.kind != ModuleKind::Trigger);
    let (drop_late, drop_early): (Vec<&Module>, Vec<&Module>) =
        drop_order.into_iter().partition(|m| used_by_tables.contains(&m.name.key()));

    // Functions the new tables use must be there before them.
    let mut needed: Vec<String> = source.tables.iter().flat_map(|t| t.deps.iter().map(Name::key)).collect();
    let creatable: HashMap<String, &Module> =
        creates.iter().filter(|m| m.kind != ModuleKind::Trigger).map(|&m| (m.name.key(), m)).collect();
    let mut early: HashSet<String> = HashSet::new();
    while let Some(k) = needed.pop() {
        if let Some(m) = creatable.get(&k)
            && early.insert(k)
        {
            needed.extend(m.deps.iter().map(Name::key));
        }
    }
    let mut write_order = in_order(&creates.iter().chain(&alters).copied().collect::<Vec<_>>());
    write_order.sort_by_key(|m| m.kind == ModuleKind::Trigger);
    let (create_early, write_late): (Vec<&Module>, Vec<&Module>) = write_order.into_iter().partition(|m| early.contains(&m.name.key()));

    // Schemas: the chosen ones, and any a created object needs that the target lacks.
    let has_schema: HashSet<String> = target.schemas.iter().map(|s| fold(s)).chain(["dbo".to_string()]).collect();
    let mut new_schemas: Vec<&str> =
        chosen.iter().filter(|d| d.kind == Kind::Schema && d.change == Change::Add).map(|d| d.schema.as_str()).collect();
    for name in t.created.iter().chain(creates.iter().map(|m| &m.name)) {
        if !has_schema.contains(&fold(&name.schema)) && !new_schemas.iter().any(|s| fold(s) == fold(&name.schema)) {
            new_schemas.push(&name.schema);
        }
    }

    let mut b = Batches { list: vec![SETTINGS.to_string()], ansi_nulls: true, quoted_identifier: true };
    b.list.extend(new_schemas.iter().map(|s| ddl::create_schema(s)));
    b.list.extend(drop_early.iter().map(|m| ddl::drop_module(m)));
    b.list.extend(t.drop_foreign_keys);
    b.list.extend(t.drop_parts);
    b.list.extend(t.drop_tables);
    for m in create_early {
        b.module(m, &writes[&m.name.key()]);
    }
    b.list.extend(t.create_tables);
    b.list.extend(t.alter);
    b.list.extend(t.create_parts.into_iter().map(|(_, sql)| sql));
    b.list.extend(t.create_foreign_keys);
    b.list.extend(drop_late.iter().map(|m| ddl::drop_module(m)));
    for m in write_late {
        b.module(m, &writes[&m.name.key()]);
    }
    b.list.extend(permissions.revoke);
    b.list.extend(permissions.grant);
    for d in chosen.iter().filter(|d| d.kind == Kind::Schema && d.change == Change::Remove) {
        b.list.push(ddl::drop_schema(&d.schema));
    }

    // Only the settings: nothing to do.
    if b.list.len() == 1 {
        b.list.clear();
    }
    Script { batches: b.list, warnings: w.0 }
}
