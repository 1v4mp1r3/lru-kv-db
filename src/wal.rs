use crate::store::{KvStore, PersistedEntry};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub enum WalError {
    Io(io::Error),
    Json {
        line: Option<usize>,
        source: serde_json::Error,
    },
}

impl fmt::Display for WalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WalError::Io(err) => write!(f, "WAL I/O error: {err}"),
            WalError::Json {
                line: Some(line),
                source,
            } => {
                write!(f, "WAL JSON error on line {line}: {source}")
            }
            WalError::Json { line: None, source } => write!(f, "WAL JSON error: {source}"),
        }
    }
}

impl std::error::Error for WalError {}

impl From<io::Error> for WalError {
    fn from(value: io::Error) -> Self {
        WalError::Io(value)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum WalRecord {
    Set {
        key: String,
        value: String,
        expires_at_ms: Option<u64>,
    },
    Del {
        key: String,
    },
    Touch {
        key: String,
    },
    Reset {
        entries: Vec<PersistedEntry>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WalReplay {
    pub records: usize,
    pub retained_entries: usize,
}

#[derive(Debug, Clone)]
pub struct Wal {
    path: PathBuf,
}

impl Wal {
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, WalError> {
        let path = path.into();
        ensure_parent_dir(&path)?;
        OpenOptions::new().create(true).append(true).open(&path)?;
        Ok(Self { path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn append_set(&self, entry: PersistedEntry) -> Result<(), WalError> {
        self.append(&WalRecord::Set {
            key: entry.key,
            value: entry.value,
            expires_at_ms: entry.expires_at_ms,
        })
    }

    pub fn append_del(&self, key: &str) -> Result<(), WalError> {
        self.append(&WalRecord::Del {
            key: key.to_string(),
        })
    }

    pub fn append_touch(&self, key: &str) -> Result<(), WalError> {
        self.append(&WalRecord::Touch {
            key: key.to_string(),
        })
    }

    pub fn append_reset(&self, entries: Vec<PersistedEntry>) -> Result<(), WalError> {
        self.append(&WalRecord::Reset { entries })
    }

    pub fn append(&self, record: &WalRecord) -> Result<(), WalError> {
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;

        serde_json::to_writer(&mut file, record)
            .map_err(|source| WalError::Json { line: None, source })?;
        writeln!(file)?;
        file.flush()?;
        Ok(())
    }

    pub fn replay_into(&self, store: &mut KvStore) -> Result<WalReplay, WalError> {
        if !self.path.exists() {
            return Ok(WalReplay {
                records: 0,
                retained_entries: store.len(),
            });
        }

        let file = OpenOptions::new().read(true).open(&self.path)?;
        let reader = BufReader::new(file);
        let mut records = 0;

        for (index, line) in reader.lines().enumerate() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }

            let record =
                serde_json::from_str::<WalRecord>(&line).map_err(|source| WalError::Json {
                    line: Some(index + 1),
                    source,
                })?;
            apply_record(store, record);
            records += 1;
        }

        Ok(WalReplay {
            records,
            retained_entries: store.len(),
        })
    }
}

fn apply_record(store: &mut KvStore, record: WalRecord) {
    match record {
        WalRecord::Set {
            key,
            value,
            expires_at_ms,
        } => {
            store.restore_entry(PersistedEntry {
                key,
                value,
                expires_at_ms,
            });
        }
        WalRecord::Del { key } => {
            store.del(&key);
        }
        WalRecord::Touch { key } => {
            store.get(&key);
        }
        WalRecord::Reset { entries } => {
            store.replace_with_entries(entries);
        }
    }
}

fn ensure_parent_dir(path: &Path) -> Result<(), io::Error> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replays_set_and_del_records() {
        let dir = tempfile::tempdir().expect("temp dir");
        let wal = Wal::open(dir.path().join("store.wal")).expect("open wal");

        wal.append_set(PersistedEntry {
            key: "language".to_string(),
            value: "rust".to_string(),
            expires_at_ms: None,
        })
        .expect("append set");
        wal.append_set(PersistedEntry {
            key: "temporary".to_string(),
            value: "delete me".to_string(),
            expires_at_ms: None,
        })
        .expect("append set");
        wal.append_touch("language").expect("append touch");
        wal.append_del("temporary").expect("append del");

        let mut restored = KvStore::with_capacity(8);
        let replay = wal.replay_into(&mut restored).expect("replay");

        assert_eq!(replay.records, 4);
        assert_eq!(replay.retained_entries, 1);
        assert_eq!(restored.get("language"), Some("rust".to_string()));
        assert_eq!(restored.get("temporary"), None);
    }

    #[test]
    fn reset_record_replaces_previous_state() {
        let dir = tempfile::tempdir().expect("temp dir");
        let wal = Wal::open(dir.path().join("store.wal")).expect("open wal");

        wal.append_set(PersistedEntry {
            key: "old".to_string(),
            value: "state".to_string(),
            expires_at_ms: None,
        })
        .expect("append set");
        wal.append_reset(vec![PersistedEntry {
            key: "new".to_string(),
            value: "state".to_string(),
            expires_at_ms: None,
        }])
        .expect("append reset");

        let mut restored = KvStore::with_capacity(8);
        let replay = wal.replay_into(&mut restored).expect("replay");

        assert_eq!(replay.records, 2);
        assert_eq!(restored.get("old"), None);
        assert_eq!(restored.get("new"), Some("state".to_string()));
    }
}
