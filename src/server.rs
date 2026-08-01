use crate::protocol::{Command, Execution, execute_command, parse_command};
use crate::store::{KvStore, PersistedEntry, StoreError, deadline_from_ttl};
use crate::wal::{Wal, WalError};
use std::io::{self, BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;

struct ServerState {
    store: Mutex<KvStore>,
    wal: Option<Mutex<Wal>>,
}

pub fn run(
    addr: &str,
    capacity: usize,
    load: Option<PathBuf>,
    wal_path: Option<PathBuf>,
) -> io::Result<()> {
    let mut store = KvStore::with_capacity(capacity);

    if let Some(path) = load {
        store
            .load_snapshot(path, Some(capacity))
            .map_err(store_error_to_io)?;
    }

    let wal = if let Some(path) = wal_path {
        let wal = Wal::open(path).map_err(wal_error_to_io)?;
        let replay = wal.replay_into(&mut store).map_err(wal_error_to_io)?;
        println!(
            "replayed {} WAL record(s), retained {} entr{}",
            replay.records,
            replay.retained_entries,
            if replay.retained_entries == 1 {
                "y"
            } else {
                "ies"
            }
        );
        Some(Mutex::new(wal))
    } else {
        None
    };

    let listener = TcpListener::bind(addr)?;
    let shared = Arc::new(ServerState {
        store: Mutex::new(store),
        wal,
    });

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

fn handle_client(stream: TcpStream, state: Arc<ServerState>) -> io::Result<()> {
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
        let execution = execute_line_for_server(&state, &line)?;

        writeln!(writer, "{}", execution.response)?;
        writer.flush()?;

        if execution.close {
            break;
        }
    }

    Ok(())
}

fn execute_line_for_server(state: &ServerState, line: &str) -> io::Result<Execution> {
    let command = match parse_command(line) {
        Ok(command) => command,
        Err(err) => {
            return Ok(Execution {
                response: format!("!{err}"),
                close: false,
            });
        }
    };

    let mut store = state
        .store
        .lock()
        .map_err(|_| io::Error::other("store lock poisoned"))?;

    match &state.wal {
        Some(wal) => execute_durable_command(&mut store, wal, command),
        None => Ok(
            execute_command(&mut store, command).unwrap_or_else(|err| Execution {
                response: format!("!{err}"),
                close: false,
            }),
        ),
    }
}

fn execute_durable_command(
    store: &mut KvStore,
    wal: &Mutex<Wal>,
    command: Command,
) -> io::Result<Execution> {
    match command {
        Command::Set { key, value, ttl } => {
            let expires_at_ms = ttl.map(deadline_from_ttl);
            let entry = PersistedEntry {
                key: key.clone(),
                value: value.clone(),
                expires_at_ms,
            };

            if let Err(err) = append_wal(wal, |wal| wal.append_set(entry)) {
                return Ok(wal_error_response(err));
            }

            store.set_with_expiry_ms(key, value, expires_at_ms);
            Ok(success("+OK"))
        }
        Command::Del { key } => {
            if let Err(err) = append_wal(wal, |wal| wal.append_del(&key)) {
                return Ok(wal_error_response(err));
            }

            Ok(success(format!(":{}", usize::from(store.del(&key)))))
        }
        Command::Get { key } => {
            let execution = execute_command(store, Command::Get { key: key.clone() })
                .unwrap_or_else(|err| Execution {
                    response: format!("!{err}"),
                    close: false,
                });

            if execution.response != "$nil"
                && let Err(err) = append_wal(wal, |wal| wal.append_touch(&key))
            {
                return Ok(wal_error_response(err));
            }

            Ok(execution)
        }
        Command::SnapshotLoad { path } => {
            let mut loaded = KvStore::with_capacity(store.capacity());
            let count = match loaded.load_snapshot(&path, Some(store.capacity())) {
                Ok(count) => count,
                Err(err) => {
                    return Ok(success(format!("!{err}")));
                }
            };

            let entries = loaded.dump_live_entries();
            if let Err(err) = append_wal(wal, |wal| wal.append_reset(entries)) {
                return Ok(wal_error_response(err));
            }

            *store = loaded;
            Ok(success(format!(
                "+OK loaded {count} entr{}",
                if count == 1 { "y" } else { "ies" }
            )))
        }
        other => Ok(
            execute_command(store, other).unwrap_or_else(|err| Execution {
                response: format!("!{err}"),
                close: false,
            }),
        ),
    }
}

fn append_wal<F>(wal: &Mutex<Wal>, append: F) -> Result<(), WalError>
where
    F: FnOnce(&Wal) -> Result<(), WalError>,
{
    let guard = wal
        .lock()
        .map_err(|_| io::Error::other("WAL lock poisoned"))?;
    append(&guard)
}

fn wal_error_response(err: WalError) -> Execution {
    success(format!("!{err}"))
}

fn success(response: impl Into<String>) -> Execution {
    Execution {
        response: response.into(),
        close: false,
    }
}

fn store_error_to_io(err: StoreError) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, err)
}

fn wal_error_to_io(err: WalError) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, err)
}
