use lru_kv_db::store::{KvStore, PersistedEntry, deadline_from_ttl};
use lru_kv_db::wal::Wal;
use std::time::Duration;

#[test]
fn wal_replays_lru_order_and_capacity() {
    let dir = tempfile::tempdir().expect("temp dir");
    let wal = Wal::open(dir.path().join("ops.jsonl")).expect("open wal");

    for key in ["a", "b", "c"] {
        wal.append_set(PersistedEntry {
            key: key.to_string(),
            value: key.to_uppercase(),
            expires_at_ms: None,
        })
        .expect("append set");
    }

    let mut restored = KvStore::with_capacity(2);
    let replay = wal.replay_into(&mut restored).expect("replay wal");

    assert_eq!(replay.records, 3);
    assert_eq!(replay.retained_entries, 2);
    assert_eq!(restored.get("a"), None);
    assert_eq!(restored.get("b"), Some("B".to_string()));
    assert_eq!(restored.get("c"), Some("C".to_string()));
}

#[test]
fn wal_replays_touch_records_for_lru_accuracy() {
    let dir = tempfile::tempdir().expect("temp dir");
    let wal = Wal::open(dir.path().join("ops.jsonl")).expect("open wal");

    for key in ["a", "b"] {
        wal.append_set(PersistedEntry {
            key: key.to_string(),
            value: key.to_uppercase(),
            expires_at_ms: None,
        })
        .expect("append set");
    }
    wal.append_touch("a").expect("append touch");
    wal.append_set(PersistedEntry {
        key: "c".to_string(),
        value: "C".to_string(),
        expires_at_ms: None,
    })
    .expect("append set");

    let mut restored = KvStore::with_capacity(2);
    let replay = wal.replay_into(&mut restored).expect("replay wal");

    assert_eq!(replay.records, 4);
    assert_eq!(replay.retained_entries, 2);
    assert_eq!(restored.get("a"), Some("A".to_string()));
    assert_eq!(restored.get("b"), None);
    assert_eq!(restored.get("c"), Some("C".to_string()));
}

#[test]
fn wal_skips_expired_records_on_replay() {
    let dir = tempfile::tempdir().expect("temp dir");
    let wal = Wal::open(dir.path().join("ops.jsonl")).expect("open wal");

    wal.append_set(PersistedEntry {
        key: "gone".to_string(),
        value: "soon".to_string(),
        expires_at_ms: Some(1),
    })
    .expect("append expired set");
    wal.append_set(PersistedEntry {
        key: "alive".to_string(),
        value: "kept".to_string(),
        expires_at_ms: Some(deadline_from_ttl(Duration::from_secs(60))),
    })
    .expect("append live set");

    let mut restored = KvStore::with_capacity(4);
    let replay = wal.replay_into(&mut restored).expect("replay wal");

    assert_eq!(replay.records, 2);
    assert_eq!(replay.retained_entries, 1);
    assert_eq!(restored.get("gone"), None);
    assert_eq!(restored.get("alive"), Some("kept".to_string()));
}
