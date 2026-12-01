use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use keyring::{Entry, Error as KeyringError};
use soapdb_core::{Error, Result};

const SERVICE: &str = "soapdb";

/// Connection passwords in the OS keychain, keyed by connection id.
/// Each keychain read can make macOS ask for the login password, so a value is
/// read at most once per app run and kept here.
#[derive(Default)]
pub struct Keychain {
    cache: Mutex<HashMap<String, Option<String>>>,
}

fn fail(e: KeyringError) -> Error {
    Error::Secret(e.to_string())
}

impl Keychain {
    /// Keychain calls can block on an unlock prompt, so they run off the async runtime.
    pub async fn blocking<T: Send + 'static>(self: &Arc<Self>, f: impl FnOnce(&Keychain) -> Result<T> + Send + 'static) -> Result<T> {
        let keychain = self.clone();
        tauri::async_runtime::spawn_blocking(move || f(&keychain)).await.map_err(|e| Error::Secret(e.to_string()))?
    }

    pub fn get(&self, id: &str) -> Result<Option<String>> {
        // Held across the read so two callers can't both trigger a prompt.
        let mut cache = self.cache.lock().unwrap();
        if let Some(v) = cache.get(id) {
            return Ok(v.clone());
        }
        let v = match Entry::new(SERVICE, id).map_err(fail)?.get_password() {
            Ok(p) => Some(p),
            Err(KeyringError::NoEntry) => None,
            Err(e) => return Err(fail(e)),
        };
        cache.insert(id.to_string(), v.clone());
        Ok(v)
    }

    pub fn set(&self, id: &str, password: &str) -> Result<()> {
        let mut cache = self.cache.lock().unwrap();
        if matches!(cache.get(id), Some(Some(p)) if p == password) {
            return Ok(());
        }
        Entry::new(SERVICE, id).map_err(fail)?.set_password(password).map_err(fail)?;
        cache.insert(id.to_string(), Some(password.to_string()));
        Ok(())
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        let mut cache = self.cache.lock().unwrap();
        if matches!(cache.get(id), Some(None)) {
            return Ok(());
        }
        match Entry::new(SERVICE, id).map_err(fail)?.delete_credential() {
            Ok(()) | Err(KeyringError::NoEntry) => {}
            Err(e) => return Err(fail(e)),
        }
        cache.insert(id.to_string(), None);
        Ok(())
    }
}
