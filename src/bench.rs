use crate::store::KvStore;
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BenchReport {
    pub items: usize,
    pub capacity: usize,
    pub set_ops_per_sec: f64,
    pub get_ops_per_sec: f64,
    pub retained_entries: usize,
}

pub fn run(items: usize, capacity: usize) -> BenchReport {
    let mut store = KvStore::with_capacity(capacity);

    let set_start = Instant::now();
    for index in 0..items {
        store.set(format!("key:{index}"), format!("value:{index}"), None);
    }
    let set_elapsed = set_start.elapsed().as_secs_f64();

    let get_start = Instant::now();
    for index in 0..items {
        let _ = store.get(&format!("key:{index}"));
    }
    let get_elapsed = get_start.elapsed().as_secs_f64();

    let retained_entries = store.len();

    BenchReport {
        items,
        capacity,
        set_ops_per_sec: ops_per_sec(items, set_elapsed),
        get_ops_per_sec: ops_per_sec(items, get_elapsed),
        retained_entries,
    }
}

fn ops_per_sec(items: usize, seconds: f64) -> f64 {
    if seconds == 0.0 {
        return f64::INFINITY;
    }

    items as f64 / seconds
}
