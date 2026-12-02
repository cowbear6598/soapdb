//! Errors cross as plain strings the UI shows as-is.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use soapdb_core::compare::{self, Comparison, Failure, Script};
use soapdb_core::connstr::{self, Parsed};
use soapdb_core::console::{self, RunOutput};
use soapdb_core::edit::{self, Change, PageRequest};
use soapdb_core::meta::{self, ColumnInfo, CompletionSchema, Database, ForeignKey, IndexInfo, Objects, TableRef};
use soapdb_core::session::{LOGIN_FAILED, literal};
use soapdb_core::{Error, Profile, ResultSet, Session, SessionInfo};
use tauri::State;

use crate::state::AppState;

pub struct CmdError(String);

impl Serialize for CmdError {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.0)
    }
}

impl From<Error> for CmdError {
    fn from(e: Error) -> Self {
        Self(e.to_string())
    }
}

type Res<T> = Result<T, CmdError>;

// ---- connections -----------------------------------------------------------

#[tauri::command]
pub fn list_profiles(state: State<'_, AppState>) -> Res<Vec<Profile>> {
    Ok(state.store.list()?)
}

/// `password`: None keeps the stored one. Changing settings drops open connections.
#[tauri::command]
pub async fn save_profile(state: State<'_, AppState>, profile: Profile, password: Option<String>) -> Res<Profile> {
    let saved = state.store.save(profile)?;
    let id = saved.id.clone();
    if !saved.save_password {
        state.keychain.blocking(move |k| k.delete(&id)).await?;
    } else if let Some(p) = password.clone() {
        state.keychain.blocking(move |k| k.set(&id, &p)).await?;
    }
    if let Some(p) = password {
        state.remember_password(&saved.id, p);
    }
    state.disconnect(&saved.id).await;
    Ok(saved)
}

/// `profile` is the one in the dialog; the string replaces its connection settings.
#[tauri::command]
pub fn parse_connection_string(text: String, profile: Profile) -> Res<Parsed> {
    Ok(connstr::parse(&text, &profile)?)
}

#[tauri::command]
pub fn format_connection_string(profile: Profile, password: Option<String>) -> String {
    connstr::format(&profile, password.as_deref())
}

#[tauri::command]
pub async fn delete_profile(state: State<'_, AppState>, id: String) -> Res<()> {
    state.forget_profile(&id).await;
    let kid = id.clone();
    state.keychain.blocking(move |k| k.delete(&kid)).await?;
    Ok(state.store.delete(&id)?)
}

/// Tries the settings in the dialog. `password` None uses the saved one.
#[tauri::command]
pub async fn test_connection(state: State<'_, AppState>, profile: Profile, password: Option<String>) -> Res<String> {
    profile.validate()?;
    let password = match password {
        Some(p) => p,
        None if !profile.id.is_empty() => state.password(&profile).await?,
        None => String::new(),
    };
    let mut s = Session::connect(&profile, &password, None).await?;
    let sql = "SELECT CAST(SERVERPROPERTY('ProductVersion') AS nvarchar(64)) + N' ' + CAST(SERVERPROPERTY('Edition') AS nvarchar(128))";
    let (out, err) = s.run(sql, 1, &Default::default()).await;
    s.close().await;
    if let Some(e) = err {
        return Err(e.into());
    }
    let version = out.results.first().and_then(|r| r.rows.first()).and_then(|r| r[0].clone()).unwrap_or_default();
    Ok(format!("SQL Server {version}"))
}

/// Opens the explorer connection and lists databases. `password` is kept for this run.
#[tauri::command]
pub async fn connect(state: State<'_, AppState>, profile_id: String, password: Option<String>) -> Res<Vec<Database>> {
    if let Some(p) = password {
        state.remember_password(&profile_id, p);
    }
    let slot = state.explorer(&profile_id);
    let r = async { meta::databases(&mut *state.lock(&slot).await?).await }.await;
    // A wrong typed password shouldn't stick.
    if r.as_ref().is_err_and(|e| e.server_code() == Some(LOGIN_FAILED)) {
        state.forget_password(&profile_id);
    }
    Ok(r?)
}

#[tauri::command]
pub async fn disconnect(state: State<'_, AppState>, profile_id: String) -> Res<()> {
    state.disconnect(&profile_id).await;
    Ok(())
}

// ---- explorer --------------------------------------------------------------

macro_rules! with_explorer {
    ($state:expr, $profile:expr, |$s:ident| $body:expr) => {{
        let slot = $state.explorer(&$profile);
        let mut locked = $state.lock(&slot).await?;
        let $s = &mut *locked;
        Ok($body.await?)
    }};
}

#[tauri::command]
pub async fn databases(state: State<'_, AppState>, profile_id: String) -> Res<Vec<Database>> {
    with_explorer!(state, profile_id, |s| meta::databases(s))
}

#[tauri::command]
pub async fn objects(state: State<'_, AppState>, profile_id: String, database: String) -> Res<Objects> {
    with_explorer!(state, profile_id, |s| meta::objects(s, &database))
}

#[tauri::command]
pub async fn columns(state: State<'_, AppState>, profile_id: String, table: TableRef) -> Res<Vec<ColumnInfo>> {
    with_explorer!(state, profile_id, |s| meta::columns(s, &table))
}

#[tauri::command]
pub async fn indexes(state: State<'_, AppState>, profile_id: String, table: TableRef) -> Res<Vec<IndexInfo>> {
    with_explorer!(state, profile_id, |s| meta::indexes(s, &table))
}

#[tauri::command]
pub async fn foreign_keys(state: State<'_, AppState>, profile_id: String, table: TableRef) -> Res<Vec<ForeignKey>> {
    with_explorer!(state, profile_id, |s| meta::foreign_keys(s, &table))
}

#[tauri::command]
pub async fn definition(state: State<'_, AppState>, profile_id: String, object: TableRef) -> Res<Option<String>> {
    with_explorer!(state, profile_id, |s| meta::definition(s, &object))
}

#[tauri::command]
pub async fn completion(state: State<'_, AppState>, profile_id: String, database: String) -> Res<CompletionSchema> {
    with_explorer!(state, profile_id, |s| meta::completion(s, &database))
}

// ---- consoles --------------------------------------------------------------

#[tauri::command]
pub fn open_session(state: State<'_, AppState>, session_id: String, profile_id: String, database: Option<String>) {
    state.open(&session_id, &profile_id, database);
}

#[tauri::command]
pub async fn close_session(state: State<'_, AppState>, session_id: String) -> Res<()> {
    state.close(&session_id).await;
    Ok(())
}

#[tauri::command]
pub fn cancel(state: State<'_, AppState>, session_id: String) -> Res<()> {
    state.slot(&session_id)?.cancel();
    Ok(())
}

#[tauri::command]
pub async fn set_database(state: State<'_, AppState>, session_id: String, database: String) -> Res<SessionInfo> {
    let slot = state.slot(&session_id)?;
    let mut locked = state.lock(&slot).await?;
    locked.use_database(&database).await?;
    let info = locked.info().await?;
    locked.remember(&info);
    Ok(info)
}

/// `from`/`to`: the editor selection (UTF-16). An empty selection runs the
/// statement at the caret, or everything when `all` is set.
#[tauri::command]
pub async fn run(
    state: State<'_, AppState>,
    session_id: String,
    text: String,
    from: usize,
    to: usize,
    all: bool,
    max_rows: usize,
) -> Res<RunOutput> {
    let slot = state.slot(&session_id)?;
    let mut locked = state.lock(&slot).await?;
    let cancel = locked.new_cancel();
    let out = console::run(&mut locked, &text, (from, to), all, max_rows, &cancel).await?;
    if let Some(info) = &out.info {
        locked.remember(info);
    }
    Ok(out)
}

// ---- table editor ----------------------------------------------------------

#[derive(Serialize)]
pub struct Page {
    /// Table column details; `columns` (from the result) has the same order.
    info: Vec<ColumnInfo>,
    /// The query that read the page, to open in a console.
    sql: String,
    #[serde(flatten)]
    set: ResultSet,
}

/// `refresh` re-reads the table's columns (first load, Reload, a new filter);
/// paging and sorting reuse them.
#[tauri::command]
pub async fn table_page(state: State<'_, AppState>, session_id: String, request: PageRequest, refresh: bool) -> Res<Page> {
    let slot = state.slot(&session_id)?;
    let mut locked = state.lock(&slot).await?;
    let cancel = locked.new_cancel();
    let columns = locked.columns(&request.table, refresh).await?;
    if columns.is_empty() {
        return Err(CmdError(format!("{} not found", request.table.sql())));
    }
    let (sql, set) = edit::page(&mut locked, &request, &columns, &cancel).await?;
    Ok(Page { info: columns, sql, set })
}

#[tauri::command]
pub async fn table_count(state: State<'_, AppState>, session_id: String, table: TableRef, filter: String) -> Res<u64> {
    let slot = state.slot(&session_id)?;
    Ok(edit::count(&mut *state.lock(&slot).await?, &table, &filter).await?)
}

/// The statements Submit would run, with parameters written in as N'…' literals.
#[tauri::command]
pub async fn preview_changes(state: State<'_, AppState>, session_id: String, table: TableRef, changes: Vec<Change>) -> Res<Vec<String>> {
    let slot = state.slot(&session_id)?;
    let columns = state.lock(&slot).await?.columns(&table, false).await?;
    let mut out = Vec::new();
    for change in &changes {
        let st = edit::statement(&table, &columns, change)?;
        out.push(inline(&st.sql, &st.params));
    }
    Ok(out)
}

fn inline(sql: &str, params: &[String]) -> String {
    let mut out = sql.to_string();
    // Highest first, so @P1 doesn't match inside @P10.
    for (i, p) in params.iter().enumerate().rev() {
        out = out.replace(&format!("@P{}", i + 1), &literal(p));
    }
    out
}

#[tauri::command]
pub async fn apply_changes(state: State<'_, AppState>, session_id: String, table: TableRef, changes: Vec<Change>) -> Res<u64> {
    let slot = state.slot(&session_id)?;
    let mut locked = state.lock(&slot).await?;
    let columns = locked.columns(&table, false).await?;
    Ok(edit::apply(&mut locked, &table, &columns, &changes).await?)
}

// ---- schema compare --------------------------------------------------------

#[derive(Deserialize)]
pub struct Endpoint {
    profile_id: String,
    database: String,
}

/// Reads both databases and keeps the result with the tab's session, which from
/// here on is on the target: `compare_script` and `compare_apply` go by it.
#[tauri::command]
pub async fn compare(state: State<'_, AppState>, id: String, source: Endpoint, target: Endpoint) -> Res<Arc<Comparison>> {
    let slot = state.reopen(&id, &target.profile_id, Some(target.database.clone())).await;
    let explorer = state.explorer(&source.profile_id);
    let (source, target) = tokio::try_join!(async { compare::read(&mut *state.lock(&explorer).await?, &source.database).await }, async {
        compare::read(&mut *state.lock(&slot).await?, &target.database).await
    },)?;
    let comparison = Arc::new(Comparison::new(source, target));
    slot.set_comparison(comparison.clone());
    Ok(comparison)
}

#[tauri::command]
pub fn compare_script(state: State<'_, AppState>, id: String, selected: Vec<String>) -> Res<Script> {
    Ok(state.slot(&id)?.comparison()?.script(&selected))
}

/// Runs a script on the compared target as one transaction. `batches` is what the
/// user was shown, so exactly that runs. None means it was committed.
#[tauri::command]
pub async fn compare_apply(state: State<'_, AppState>, id: String, batches: Vec<String>) -> Res<Option<Failure>> {
    let slot = state.slot(&id)?;
    let database = slot.comparison()?.target.database.clone();
    let mut locked = state.lock(&slot).await?;
    let cancel = locked.new_cancel();
    Ok(compare::apply(&mut locked, &database, &batches, &cancel).await?)
}
