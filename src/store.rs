use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::fs;
use std::io;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const SNAPSHOT_FORMAT: &str = "lru-kv-db.snapshot";
const SNAPSHOT_VERSION: u8 = 1;

#[derive(Debug)]
pub enum StoreError {
    Io(io::Error),
    Json(serde_json::Error),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::Io(err) => write!(f, "I/O error: {err}"),
            StoreError::Json(err) => write!(f, "snapshot JSON error: {err}"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<io::Error> for StoreError {
    fn from(value: io::Error) -> Self {
        StoreError::Io(value)
    }
}

impl From<serde_json::Error> for StoreError {
    fn from(value: serde_json::Error) -> Self {
        StoreError::Json(value)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ttl {
    Missing,
    Persistent,
    Seconds(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoreStats {
    pub entries: usize,
    pub capacity: usize,
    pub expired_removed: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Entry {
    value: String,
    expires_at_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistedEntry {
    pub key: String,
    pub value: String,
    pub expires_at_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Snapshot {
    format: String,
    version: u8,
    created_at_ms: u64,
    capacity: usize,
    items: Vec<PersistedEntry>,
}

#[derive(Debug, Clone)]
pub struct KvStore {
    capacity: usize,
    entries: HashMap<String, Entry>,
    lru: VecDeque<String>,
    expired_removed: usize,
}

impl KvStore {
    pub fn with_capacity(capacity: usize) -> Self {
        assert!(capacity > 0, "capacity must be greater than zero");

        Self {
            capacity,
            entries: HashMap::new(),
            lru: VecDeque::new(),
            expired_removed: 0,
        }
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn set(&mut self, key: impl Into<String>, value: impl Into<String>, ttl: Option<Duration>) {
        self.set_with_expiry_ms(key, value, ttl.map(deadline_from_now));
    }

    pub fn set_with_expiry_ms(
        &mut self,
        key: impl Into<String>,
        value: impl Into<String>,
        expires_at_ms: Option<u64>,
    ) {
        let key = key.into();
        self.entries.insert(
            key.clone(),
            Entry {
                value: value.into(),
                expires_at_ms,
            },
        );
        self.touch(&key);
        self.evict_to_capacity();
    }

    pub fn get(&mut self, key: &str) -> Option<String> {
        if self.purge_if_expired(key) {
            return None;
        }

        let value = self.entries.get(key).map(|entry| entry.value.clone());
        if value.is_some() {
            self.touch(key);
        }
        value
    }

    pub fn del(&mut self, key: &str) -> bool {
        let removed = self.entries.remove(key).is_some();
        if removed {
            self.remove_from_lru(key);
        }
        removed
    }

    pub fn ttl(&mut self, key: &str) -> Ttl {
        if self.purge_if_expired(key) {
            return Ttl::Missing;
        }

        match self.entries.get(key).and_then(|entry| entry.expires_at_ms) {
            None if self.entries.contains_key(key) => Ttl::Persistent,
            None => Ttl::Missing,
            Some(deadline) => {
                let now = now_millis();
                let remaining_ms = deadline.saturating_sub(now);
                Ttl::Seconds(remaining_ms.div_ceil(1000))
            }
        }
    }

    pub fn len(&mut self) -> usize {
        self.purge_expired();
        self.entries.len()
    }

    pub fn is_empty(&mut self) -> bool {
        self.len() == 0
    }

    pub fn stats(&mut self) -> StoreStats {
        self.purge_expired();

        StoreStats {
            entries: self.entries.len(),
            capacity: self.capacity,
            expired_removed: self.expired_removed,
        }
    }

    pub fn dump_live_entries(&mut self) -> Vec<PersistedEntry> {
        self.purge_expired();

        self.lru
            .iter()
            .filter_map(|key| {
                self.entries.get(key).map(|entry| PersistedEntry {
                    key: key.clone(),
                    value: entry.value.clone(),
                    expires_at_ms: entry.expires_at_ms,
                })
            })
            .collect()
    }

    pub fn restore_entry(&mut self, entry: PersistedEntry) -> bool {
        if entry
            .expires_at_ms
            .map(|deadline| deadline <= now_millis())
            .unwrap_or(false)
        {
            self.expired_removed += 1;
            return false;
        }

        self.set_with_expiry_ms(entry.key, entry.value, entry.expires_at_ms);
        true
    }

    pub fn replace_with_entries(&mut self, entries: Vec<PersistedEntry>) -> usize {
        self.entries.clear();
        self.lru.clear();
        self.expired_removed = 0;

        for entry in entries {
            self.restore_entry(entry);
        }

        self.entries.len()
    }

    pub fn save_snapshot(&mut self, path: impl AsRef<Path>) -> Result<usize, StoreError> {
        let items = self.dump_live_entries();
        let snapshot = Snapshot {
            format: SNAPSHOT_FORMAT.to_string(),
            version: SNAPSHOT_VERSION,
            created_at_ms: now_millis(),
            capacity: self.capacity,
            items,
        };

        let bytes = serde_json::to_vec_pretty(&snapshot)?;
        fs::write(path, bytes)?;
        Ok(snapshot.items.len())
    }

    pub fn load_snapshot(
        &mut self,
        path: impl AsRef<Path>,
        capacity_override: Option<usize>,
    ) -> Result<usize, StoreError> {
        let raw = fs::read_to_string(path)?;
        let snapshot = serde_json::from_str::<Snapshot>(&raw)?;

        self.capacity = capacity_override
            .or(Some(snapshot.capacity))
            .filter(|capacity| *capacity > 0)
            .unwrap_or(1);
        Ok(self.replace_with_entries(snapshot.items))
    }

    fn touch(&mut self, key: &str) {
        self.remove_from_lru(key);
        self.lru.push_back(key.to_string());
    }

    fn remove_from_lru(&mut self, key: &str) {
        self.lru.retain(|candidate| candidate != key);
    }

    fn evict_to_capacity(&mut self) {
        while self.entries.len() > self.capacity {
            let Some(candidate) = self.lru.pop_front() else {
                break;
            };

            self.entries.remove(&candidate);
        }
    }

    fn purge_expired(&mut self) {
        let now = now_millis();
        let expired = self
            .entries
            .iter()
            .filter_map(|(key, entry)| is_expired(entry, now).then_some(key.clone()))
            .collect::<Vec<_>>();

        for key in expired {
            self.entries.remove(&key);
            self.remove_from_lru(&key);
            self.expired_removed += 1;
        }
    }

    fn purge_if_expired(&mut self, key: &str) -> bool {
        let expired = self
            .entries
            .get(key)
            .map(|entry| is_expired(entry, now_millis()))
            .unwrap_or(false);

        if expired {
            self.entries.remove(key);
            self.remove_from_lru(key);
            self.expired_removed += 1;
        }

        expired
    }
}

fn is_expired(entry: &Entry, now: u64) -> bool {
    entry
        .expires_at_ms
        .map(|deadline| deadline <= now)
        .unwrap_or(false)
}

fn deadline_from_now(ttl: Duration) -> u64 {
    let ttl_ms = ttl.as_millis().min(u64::MAX as u128) as u64;
    now_millis().saturating_add(ttl_ms)
}

pub fn deadline_from_ttl(ttl: Duration) -> u64 {
    deadline_from_now(ttl)
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(u64::MAX as u128) as u64
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn evicts_least_recently_used_key() {
        let mut store = KvStore::with_capacity(2);

        store.set("a", "one", None);
        store.set("b", "two", None);
        assert_eq!(store.get("a"), Some("one".to_string()));
        store.set("c", "three", None);

        assert_eq!(store.get("b"), None);
        assert_eq!(store.get("a"), Some("one".to_string()));
        assert_eq!(store.get("c"), Some("three".to_string()));
    }

    #[test]
    fn removes_expired_entries_on_access() {
        let mut store = KvStore::with_capacity(4);

        store.set("short", "lived", Some(Duration::from_millis(15)));
        assert_eq!(store.get("short"), Some("lived".to_string()));

        thread::sleep(Duration::from_millis(25));

        assert_eq!(store.get("short"), None);
        assert_eq!(store.stats().expired_removed, 1);
    }

    #[test]
    fn snapshot_roundtrips_live_entries() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("store.json");

        let mut store = KvStore::with_capacity(8);
        store.set("language", "rust", None);
        store.set("ttl", "kept", Some(Duration::from_secs(60)));
        let saved = store.save_snapshot(&path).expect("save snapshot");

        let mut restored = KvStore::with_capacity(1);
        let loaded = restored.load_snapshot(&path, None).expect("load snapshot");

        assert_eq!(saved, 2);
        assert_eq!(loaded, 2);
        assert_eq!(restored.capacity(), 8);
        assert_eq!(restored.get("language"), Some("rust".to_string()));
        assert_eq!(restored.get("ttl"), Some("kept".to_string()));
    }
}
