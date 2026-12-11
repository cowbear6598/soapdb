//! Each tab has its own session, and each connection has one
//! more for the database explorer, kept in a separate map so a tab id can never
//! reach it. Sessions connect on first use and reconnect once they break.

use std::collections::HashMap;
use std::ops::{Deref, DerefMut};
use std::sync::{Arc, Mutex};

use futures_util::future::join_all;
use serde::Serialize;
use soapdb_core::compare::Comparison;
use soapdb_core::meta::{self, ColumnInfo, TableRef};
use soapdb_core::session::CANNOT_OPEN_DATABASE;
use soapdb_core::{CancellationToken, Error, Profile, ProfileStore, Result, Session, SessionInfo};
use tokio::sync::{Mutex as AsyncMutex, MutexGuard};

use crate::secrets::Keychain;

/// The latest news of a connection's sessions; the UI is told `None` once it has none left.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Link {
    Connected,
    /// A session found its connection dead.
    Lost,
}

type Notify = Box<dyn Fn(&str, Option<Link>) + Send + Sync>;

pub struct Slot {
    profile_id: String,
    /// Database to (re)connect to: where the session last was.
    database: Mutex<Option<String>>,
    conn: AsyncMutex<Option<Session>>,
    /// Replaced at the start of every run; `cancel` trips the current one.
    cancel: Mutex<CancellationToken>,
    /// A table tab's column details, so paging and edits don't re-read the catalog.
    columns: Mutex<Option<(TableRef, Vec<ColumnInfo>)>>,
    /// A compare tab's last comparison: what its scripts are made from.
    comparison: Mutex<Option<Arc<Comparison>>>,
}

impl Slot {
    fn new(profile_id: &str, database: Option<String>) -> Arc<Self> {
        Arc::new(Slot {
            profile_id: profile_id.to_string(),
            database: Mutex::new(database),
            conn: AsyncMutex::new(None),
            cancel: Mutex::new(CancellationToken::new()),
            columns: Mutex::new(None),
            comparison: Mutex::new(None),
        })
    }

    pub fn set_comparison(&self, comparison: Arc<Comparison>) {
        *self.comparison.lock().unwrap() = Some(comparison);
    }

    pub fn comparison(&self) -> Result<Arc<Comparison>> {
        self.comparison.lock().unwrap().clone().ok_or_else(|| Error::Invalid("compare the databases again first".into()))
    }

    pub fn cancel(&self) {
        self.cancel.lock().unwrap().cancel();
    }

    async fn shutdown(&self) {
        self.cancel();
        if let Some(s) = self.conn.lock().await.take() {
            s.close().await;
        }
    }
}

#[derive(Default)]
struct Slots {
    tabs: HashMap<String, Arc<Slot>>,
    /// The explorer's session per connection id.
    explorers: HashMap<String, Arc<Slot>>,
}

impl Slots {
    fn all(&self) -> impl Iterator<Item = &Arc<Slot>> {
        self.tabs.values().chain(self.explorers.values())
    }

    fn of_profile(&self, profile_id: &str) -> Vec<Arc<Slot>> {
        self.all().filter(|s| s.profile_id == profile_id).cloned().collect()
    }
}

pub struct AppState {
    pub store: ProfileStore,
    pub keychain: Arc<Keychain>,
    /// Passwords known in this run: typed ones, and saved ones so the keychain is read once.
    passwords: Mutex<HashMap<String, String>>,
    slots: Mutex<Slots>,
    notify: Notify,
}

impl AppState {
    pub fn new(store: ProfileStore, notify: impl Fn(&str, Option<Link>) + Send + Sync + 'static) -> Self {
        Self { store, keychain: Arc::default(), passwords: Mutex::default(), slots: Mutex::default(), notify: Box::new(notify) }
    }

    pub fn remember_password(&self, profile_id: &str, password: String) {
        self.passwords.lock().unwrap().insert(profile_id.to_string(), password);
    }

    pub fn forget_password(&self, profile_id: &str) {
        self.passwords.lock().unwrap().remove(profile_id);
    }

    pub async fn password(&self, profile: &Profile) -> Result<String> {
        if let Some(p) = self.passwords.lock().unwrap().get(&profile.id) {
            return Ok(p.clone());
        }
        if profile.save_password {
            let id = profile.id.clone();
            if let Some(p) = self.keychain.blocking(move |k| k.get(&id)).await? {
                self.remember_password(&profile.id, p.clone());
                return Ok(p);
            }
        }
        Err(Error::PasswordRequired(profile.id.clone()))
    }

    pub fn open(&self, session_id: &str, profile_id: &str, database: Option<String>) {
        self.slots.lock().unwrap().tabs.entry(session_id.to_string()).or_insert_with(|| Slot::new(profile_id, database));
    }

    /// Starts the tab's session over, on what may be another connection.
    pub async fn reopen(&self, session_id: &str, profile_id: &str, database: Option<String>) -> Arc<Slot> {
        self.close(session_id).await;
        let slot = Slot::new(profile_id, database);
        self.slots.lock().unwrap().tabs.insert(session_id.to_string(), slot.clone());
        slot
    }

    pub fn slot(&self, session_id: &str) -> Result<Arc<Slot>> {
        self.slots.lock().unwrap().tabs.get(session_id).cloned().ok_or_else(|| Error::Invalid(format!("no session {session_id}")))
    }

    pub fn explorer(&self, profile_id: &str) -> Arc<Slot> {
        self.slots.lock().unwrap().explorers.entry(profile_id.to_string()).or_insert_with(|| Slot::new(profile_id, None)).clone()
    }

    pub async fn close(&self, session_id: &str) {
        let slot = self.slots.lock().unwrap().tabs.remove(session_id);
        if let Some(slot) = slot {
            slot.shutdown().await;
            self.settle(&slot.profile_id);
        }
    }

    /// Reports the connection closed once none of its slots holds a session.
    fn settle(&self, profile_id: &str) {
        let slots = self.slots.lock().unwrap().of_profile(profile_id);
        // A slot that is locked is in use, so it has one.
        if !slots.iter().any(|s| s.conn.try_lock().map_or(true, |conn| conn.is_some())) {
            (self.notify)(profile_id, None);
        }
    }

    /// Drops every live connection of a profile; tabs reconnect when next used.
    pub async fn disconnect(&self, profile_id: &str) {
        let slots = self.slots.lock().unwrap().of_profile(profile_id);
        for slot in slots {
            slot.shutdown().await;
        }
        self.settle(profile_id);
    }

    /// Checks the connections nothing is using, so one that died (the network went
    /// away, the server restarted) is reported without waiting for its next query.
    pub async fn ping(&self) {
        let slots: Vec<_> = self.slots.lock().unwrap().all().cloned().collect();
        join_all(slots.iter().map(async |slot| {
            if let Some(mut session) = self.idle(slot).filter(|s| !s.is_broken()) {
                session.ping().await;
            }
        }))
        .await;
    }

    /// The slot's session, when it has one that nothing is using.
    fn idle<'a>(&'a self, slot: &'a Slot) -> Option<Locked<'a>> {
        let guard = slot.conn.try_lock().ok().filter(|conn| conn.is_some())?;
        Some(Locked { guard, slot, notify: &self.notify })
    }

    pub async fn forget_profile(&self, profile_id: &str) {
        self.disconnect(profile_id).await;
        let mut slots = self.slots.lock().unwrap();
        slots.tabs.retain(|_, s| s.profile_id != profile_id);
        slots.explorers.remove(profile_id);
        drop(slots);
        self.forget_password(profile_id);
    }

    /// Locks the slot's session, connecting (again) first if it has none or it broke.
    pub async fn lock<'a>(&'a self, slot: &'a Slot) -> Result<Locked<'a>> {
        let mut guard = slot.conn.lock().await;
        if let Some(old) = guard.take_if(|s| s.is_broken()) {
            old.close().await;
        }
        if guard.is_none() {
            let profile = self.store.get(&slot.profile_id)?;
            let password = self.password(&profile).await?;
            let database = slot.database.lock().unwrap().clone();
            let session = match Session::connect(&profile, &password, database.as_deref()).await {
                // The database may have been dropped or renamed; fall back to the default one.
                Err(e) if e.server_code() == Some(CANNOT_OPEN_DATABASE) && database.is_some() => {
                    Session::connect(&profile, &password, None).await?
                }
                r => r?,
            };
            *guard = Some(session);
            (self.notify)(&slot.profile_id, Some(Link::Connected));
        }
        Ok(Locked { guard, slot, notify: &self.notify })
    }
}

pub struct Locked<'a> {
    guard: MutexGuard<'a, Option<Session>>,
    slot: &'a Slot,
    notify: &'a Notify,
}

impl Drop for Locked<'_> {
    /// Whatever was just done may have been what found the connection dead.
    fn drop(&mut self) {
        if self.guard.as_ref().is_some_and(Session::is_broken) {
            (self.notify)(&self.slot.profile_id, Some(Link::Lost));
        }
    }
}

impl Locked<'_> {
    pub fn new_cancel(&self) -> CancellationToken {
        let token = CancellationToken::new();
        *self.slot.cancel.lock().unwrap() = token.clone();
        token
    }

    /// The table's columns, read from the server the first time or when `refresh` is set.
    pub async fn columns(&mut self, table: &TableRef, refresh: bool) -> Result<Vec<ColumnInfo>> {
        if !refresh
            && let Some((t, cols)) = &*self.slot.columns.lock().unwrap()
            && t == table
        {
            return Ok(cols.clone());
        }
        let cols = meta::columns(self, table).await?;
        *self.slot.columns.lock().unwrap() = Some((table.clone(), cols.clone()));
        Ok(cols)
    }

    /// Remembers the session's database so a reconnect lands there too.
    pub fn remember(&self, info: &SessionInfo) {
        *self.slot.database.lock().unwrap() = Some(info.database.clone());
    }
}

impl Deref for Locked<'_> {
    type Target = Session;
    fn deref(&self) -> &Session {
        self.guard.as_ref().expect("connected")
    }
}

impl DerefMut for Locked<'_> {
    fn deref_mut(&mut self) -> &mut Session {
        self.guard.as_mut().expect("connected")
    }
}
