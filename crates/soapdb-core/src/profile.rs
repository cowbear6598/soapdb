//! Passwords never go in the connections file: they live in the OS keychain.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Encryption {
    /// Encrypt if the server supports it.
    #[default]
    On,
    /// Fail unless the whole connection is encrypted.
    Required,
    /// Only the login is encrypted.
    Off,
    /// Nothing is encrypted (servers without TLS support).
    NotSupported,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
    /// `host`, or `host\INSTANCE` for a named instance (found through SQL Browser).
    pub host: String,
    /// None: 1433, or the named instance's port.
    #[serde(default)]
    pub port: Option<u16>,
    pub user: String,
    /// Database to start in; None uses the login's default.
    #[serde(default)]
    pub database: Option<String>,
    #[serde(default)]
    pub encryption: Encryption,
    #[serde(default)]
    pub trust_server_certificate: bool,
    /// Whether the password is kept in the keychain or asked for once per app run.
    #[serde(default = "yes")]
    pub save_password: bool,
    /// Optional accent colour, e.g. red for production.
    #[serde(default)]
    pub color: Option<String>,
}

fn yes() -> bool {
    true
}

/// Splits `host\INSTANCE`.
pub fn host_and_instance(host: &str) -> (&str, Option<&str>) {
    match host.split_once('\\') {
        Some((h, i)) if !i.trim().is_empty() => (h.trim(), Some(i.trim())),
        Some((h, _)) => (h.trim(), None),
        None => (host.trim(), None),
    }
}

impl Profile {
    pub fn host_and_instance(&self) -> (&str, Option<&str>) {
        host_and_instance(&self.host)
    }

    pub fn validate(&self) -> Result<()> {
        if self.name.trim().is_empty() {
            return Err(Error::Invalid("name is required".into()));
        }
        if self.host_and_instance().0.is_empty() {
            return Err(Error::Invalid("host is required".into()));
        }
        if self.user.trim().is_empty() {
            return Err(Error::Invalid("user is required".into()));
        }
        Ok(())
    }
}

/// `connections.json` in the app data folder.
pub struct ProfileStore {
    path: PathBuf,
}

impl ProfileStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn list(&self) -> Result<Vec<Profile>> {
        match std::fs::read_to_string(&self.path) {
            Ok(json) => serde_json::from_str(&json).map_err(|e| self.err(e)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(self.err(e)),
        }
    }

    pub fn get(&self, id: &str) -> Result<Profile> {
        self.list()?.into_iter().find(|p| p.id == id).ok_or_else(|| Error::Invalid(format!("connection {id} not found")))
    }

    /// Inserts or replaces by id; an empty id gets a new one. Returns the saved profile.
    pub fn save(&self, mut profile: Profile) -> Result<Profile> {
        profile.validate()?;
        if profile.id.is_empty() {
            profile.id = uuid::Uuid::new_v4().to_string();
        }
        let mut all = self.list()?;
        match all.iter_mut().find(|p| p.id == profile.id) {
            Some(slot) => *slot = profile.clone(),
            None => all.push(profile.clone()),
        }
        self.write(&all)?;
        Ok(profile)
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        let mut all = self.list()?;
        all.retain(|p| p.id != id);
        self.write(&all)
    }

    fn write(&self, all: &[Profile]) -> Result<()> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| self.err(e))?;
        }
        let json = serde_json::to_string_pretty(all).map_err(|e| self.err(e))?;
        // Write then rename, so a crash never leaves a half-written file.
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, json).map_err(|e| self.err(e))?;
        std::fs::rename(&tmp, &self.path).map_err(|e| self.err(e))
    }

    fn err(&self, e: impl std::fmt::Display) -> Error {
        Error::File { path: self.path.clone(), message: e.to_string() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(name: &str) -> Profile {
        Profile {
            id: String::new(),
            name: name.into(),
            host: "localhost\\SQLEXPRESS".into(),
            port: None,
            user: "sa".into(),
            database: None,
            encryption: Encryption::On,
            trust_server_certificate: true,
            save_password: true,
            color: None,
        }
    }

    #[test]
    fn save_assigns_id_and_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let store = ProfileStore::new(dir.path().join("connections.json"));
        assert!(store.list().unwrap().is_empty());
        let a = store.save(profile("a")).unwrap();
        let b = store.save(profile("b")).unwrap();
        assert!(!a.id.is_empty() && a.id != b.id);
        let mut a2 = a.clone();
        a2.name = "renamed".into();
        store.save(a2).unwrap();
        let all = store.list().unwrap();
        assert_eq!(all.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["renamed", "b"]);
        store.delete(&a.id).unwrap();
        assert_eq!(store.list().unwrap().len(), 1);
    }
}
