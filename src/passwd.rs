//! Local password manager, encrypted with Windows DPAPI. Entries never expire on their own —
//! `remove` and `clear` are the only ways one goes away, and both need an explicit user action.
use crate::crypto::{b64_decode, b64_encode, dpapi_protect, dpapi_unprotect};
use crate::store::{data_dir, now};
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};

#[derive(Serialize, Deserialize, Clone)]
pub struct PasswordEntry {
    pub id: String,
    /// The page's origin, e.g. "https://example.com".
    pub origin: String,
    pub username: String,
    /// Base64 of the DPAPI-sealed password. Never written out in plain text.
    enc: String,
    pub created: u64,
    pub updated: u64,
}

pub struct Vault {
    path: PathBuf,
    pub entries: Vec<PasswordEntry>,
}

impl Vault {
    pub fn load() -> Vault {
        Self::load_from(&data_dir().join("passwords.json"))
    }

    fn load_from(path: &std::path::Path) -> Vault {
        let entries = fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(s.trim_start_matches('\u{feff}')).ok())
            .unwrap_or_default();
        Vault { path: path.to_path_buf(), entries }
    }

    fn save(&self) {
        if let Ok(j) = serde_json::to_string(&self.entries) {
            let _ = fs::write(&self.path, j);
        }
    }

    fn decrypt(entry: &PasswordEntry) -> Result<String, String> {
        let bytes = b64_decode(&entry.enc).ok_or("corrupt entry")?;
        let plain = dpapi_unprotect(&bytes).ok_or("Could not decrypt this password. It may have been saved under a different Windows account.")?;
        String::from_utf8(plain).map_err(|_| "corrupt entry".into())
    }

    /// Adds a new entry, or updates the password on an existing (origin, username) pair.
    /// Returns true if this created a new entry.
    pub fn upsert(&mut self, origin: &str, username: &str, password: &str) -> bool {
        let Some(enc) = dpapi_protect(password.as_bytes()).map(|b| b64_encode(&b)) else { return false };
        let t = now();
        if let Some(e) = self.entries.iter_mut().find(|e| e.origin == origin && e.username == username) {
            e.enc = enc;
            e.updated = t;
            self.save();
            return false;
        }
        self.entries.push(PasswordEntry { id: format!("{t}-{}", self.entries.len()), origin: origin.into(), username: username.into(), enc, created: t, updated: t });
        self.save();
        true
    }

    /// Removes one entry. The only path, anywhere in Wave, that deletes a saved password.
    pub fn remove(&mut self, id: &str) {
        self.entries.retain(|e| e.id != id);
        self.save();
    }

    /// Removes every entry. Still only called from an explicit "Delete all" click.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.save();
    }

    /// Decrypts one entry for the "show password" action on the Passwords page.
    pub fn reveal(&self, id: &str) -> Result<String, String> {
        let e = self.entries.iter().find(|e| e.id == id).ok_or("Not found.")?;
        Self::decrypt(e)
    }

    /// Decrypted (username, password) pairs for a page origin, newest first — used to autofill.
    pub fn for_origin(&self, origin: &str) -> Vec<(String, String)> {
        let mut v: Vec<&PasswordEntry> = self.entries.iter().filter(|e| e.origin == origin).collect();
        v.sort_by_key(|e| std::cmp::Reverse(e.updated));
        v.into_iter().filter_map(|e| Self::decrypt(e).ok().map(|p| (e.username.clone(), p))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // DPAPI and base64 are exercised directly in crypto.rs's own tests.

    fn vault_at(dir: &std::path::Path) -> Vault {
        Vault { path: dir.join("passwords.json"), entries: Vec::new() }
    }
    fn tmp(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("wave-pwtest-{n}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn upsert_update_reveal_remove_never_expires() {
        let d = tmp("vault");
        let mut v = vault_at(&d);

        assert!(v.upsert("https://a.test", "alice", "hunter2"), "first save is new");
        assert_eq!(v.entries.len(), 1);
        assert!(!v.upsert("https://a.test", "alice", "hunter3"), "same (origin, user) updates, not duplicates");
        assert_eq!(v.entries.len(), 1);
        assert!(v.upsert("https://a.test", "bob", "pw"), "different user on same origin is a new entry");
        assert!(v.upsert("https://b.test", "alice", "pw2"), "different origin is a new entry");
        assert_eq!(v.entries.len(), 3);

        assert_eq!(v.reveal(&v.entries[0].id).unwrap(), "hunter3", "update replaced the password");

        let persisted = Vault::load_from(&d.join("passwords.json"));
        assert_eq!(persisted.entries.len(), 3, "entries survive a reload (persisted to disk)");

        let a_test = v.for_origin("https://a.test");
        assert_eq!(a_test.len(), 2);
        assert!(a_test.iter().any(|(u, p)| u == "alice" && p == "hunter3"));
        assert!(a_test.iter().any(|(u, p)| u == "bob" && p == "pw"));

        let id = v.entries[0].id.clone();
        v.remove(&id);
        assert_eq!(v.entries.len(), 2, "remove deletes exactly the one entry, and only on request");
        assert!(v.reveal(&id).is_err(), "reveal fails once removed");

        v.clear();
        assert!(v.entries.is_empty());
        let persisted = Vault::load_from(&d.join("passwords.json"));
        assert!(persisted.entries.is_empty(), "clear() persists too");

        let _ = fs::remove_dir_all(&d);
    }
}
