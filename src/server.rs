use crate::protocol::execute_line;
use crate::store::{KvStore, StoreError};
use std::io::{self, BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;

pub fn run(addr: &str, capacity: usize, load: Option<PathBuf>) -> io::Result<()> {
    let mut store = KvStore::with_capacity(capacity);

    if let Some(path) = load {
        store
            .load_snapshot(path, Some(capacity))
            .map_err(store_error_to_io)?;
    }

    let listener = TcpListener::bind(addr)?;
    let shared = Arc::new(Mutex::new(store));

    println!("lru-kv-db listening on {addr} with capacity {capacity}");

    for stream in listener.incoming() {
        let stream = stream?;
        let store = Arc::clone(&shared);

        thread::spawn(move || {
            if let Err(err) = handle_client(stream, store) {
                eprintln!("client error: {err}");
            }
        });
    }

    Ok(())
}

fn handle_client(stream: TcpStream, store: Arc<Mutex<KvStore>>) -> io::Result<()> {
    let peer = stream.peer_addr().ok();
    let mut writer = stream.try_clone()?;
    let reader = BufReader::new(stream);

    writeln!(
        writer,
        "+READY lru-kv-db{}",
        peer.map(|addr| format!(" peer={addr}")).unwrap_or_default()
    )?;

    for line in reader.lines() {
        let line = line?;
        let execution = {
            let mut guard = store
                .lock()
                .map_err(|_| io::Error::other("store lock poisoned"))?;
            execute_line(&mut guard, &line)
        };

        writeln!(writer, "{}", execution.response)?;
        writer.flush()?;

        if execution.close {
            break;
        }
    }

    Ok(())
}

fn store_error_to_io(err: StoreError) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, err)
}
