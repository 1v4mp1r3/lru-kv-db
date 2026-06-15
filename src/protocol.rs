use crate::store::{KvStore, StoreError, Ttl};
use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Ping,
    Help,
    Quit,
    Set {
        key: String,
        value: String,
        ttl: Option<Duration>,
    },
    Get {
        key: String,
    },
    Del {
        key: String,
    },
    Ttl {
        key: String,
    },
    SnapshotSave {
        path: PathBuf,
    },
    SnapshotLoad {
        path: PathBuf,
    },
    Stats,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtocolError {
    Empty,
    Invalid(String),
    UnknownCommand(String),
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProtocolError::Empty => write!(f, "empty command"),
            ProtocolError::Invalid(message) => write!(f, "{message}"),
            ProtocolError::UnknownCommand(command) => write!(f, "unknown command '{command}'"),
        }
    }
}

impl std::error::Error for ProtocolError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Execution {
    pub response: String,
    pub close: bool,
}

pub fn execute_line(store: &mut KvStore, line: &str) -> Execution {
    match parse_command(line).and_then(|command| execute_command(store, command)) {
        Ok(execution) => execution,
        Err(err) => Execution {
            response: format!("!{err}"),
            close: false,
        },
    }
}

pub fn execute_command(store: &mut KvStore, command: Command) -> Result<Execution, ProtocolError> {
    let response = match command {
        Command::Ping => "+PONG".to_string(),
        Command::Help => format!("+{}", help_text()),
        Command::Quit => {
            return Ok(Execution {
                response: "+BYE".to_string(),
                close: true,
            });
        }
        Command::Set { key, value, ttl } => {
            store.set(key, value, ttl);
            "+OK".to_string()
        }
        Command::Get { key } => store
            .get(&key)
            .map(|value| format!("${}", escape_wire_value(&value)))
            .unwrap_or_else(|| "$nil".to_string()),
        Command::Del { key } => format!(":{}", usize::from(store.del(&key))),
        Command::Ttl { key } => match store.ttl(&key) {
            Ttl::Missing => ":-2".to_string(),
            Ttl::Persistent => ":-1".to_string(),
            Ttl::Seconds(seconds) => format!(":{seconds}"),
        },
        Command::SnapshotSave { path } => snapshot_result(store.save_snapshot(&path), "saved"),
        Command::SnapshotLoad { path } => {
            snapshot_result(store.load_snapshot(&path, None), "loaded")
        }
        Command::Stats => {
            let stats = store.stats();
            format!(
                "#entries={} capacity={} expired_removed={}",
                stats.entries, stats.capacity, stats.expired_removed
            )
        }
    };

    Ok(Execution {
        response,
        close: false,
    })
}

pub fn parse_command(line: &str) -> Result<Command, ProtocolError> {
    let tokens = tokenize(line)?;
    let Some((head, tail)) = tokens.split_first() else {
        return Err(ProtocolError::Empty);
    };

    match head.to_ascii_uppercase().as_str() {
        "PING" => expect_arity("PING", tail, 0).map(|_| Command::Ping),
        "HELP" => expect_arity("HELP", tail, 0).map(|_| Command::Help),
        "QUIT" | "EXIT" => expect_arity(head, tail, 0).map(|_| Command::Quit),
        "GET" => expect_arity("GET", tail, 1).map(|_| Command::Get {
            key: tail[0].clone(),
        }),
        "DEL" => expect_arity("DEL", tail, 1).map(|_| Command::Del {
            key: tail[0].clone(),
        }),
        "TTL" => expect_arity("TTL", tail, 1).map(|_| Command::Ttl {
            key: tail[0].clone(),
        }),
        "SET" => parse_set(tail),
        "SNAPSHOT" => parse_snapshot(tail),
        "STATS" => expect_arity("STATS", tail, 0).map(|_| Command::Stats),
        other => Err(ProtocolError::UnknownCommand(other.to_string())),
    }
}

pub fn tokenize(line: &str) -> Result<Vec<String>, ProtocolError> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut in_token = false;

    for ch in line.trim().chars() {
        if escaped {
            current.push(match ch {
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                's' => ' ',
                other => other,
            });
            escaped = false;
            in_token = true;
            continue;
        }

        if ch == '\\' {
            escaped = true;
            in_token = true;
            continue;
        }

        if let Some(active_quote) = quote {
            if ch == active_quote {
                quote = None;
            } else {
                current.push(ch);
            }
            continue;
        }

        if ch == '"' || ch == '\'' {
            quote = Some(ch);
            in_token = true;
            continue;
        }

        if ch.is_whitespace() {
            if in_token {
                tokens.push(std::mem::take(&mut current));
                in_token = false;
            }
            continue;
        }

        current.push(ch);
        in_token = true;
    }

    if escaped {
        return Err(ProtocolError::Invalid(
            "command cannot end with a dangling escape".to_string(),
        ));
    }

    if quote.is_some() {
        return Err(ProtocolError::Invalid(
            "unterminated quoted string".to_string(),
        ));
    }

    if in_token {
        tokens.push(current);
    }

    Ok(tokens)
}

pub fn encode_cli_tokens(tokens: &[String]) -> String {
    tokens
        .iter()
        .map(|token| {
            if token.is_empty()
                || token.chars().any(char::is_whitespace)
                || token.contains('"')
                || token.contains('\\')
            {
                format!(
                    "\"{}\"",
                    token
                        .replace('\\', "\\\\")
                        .replace('"', "\\\"")
                        .replace('\n', "\\n")
                        .replace('\r', "\\r")
                        .replace('\t', "\\t")
                )
            } else {
                token.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn humanize_response(response: &str) -> String {
    if response == "$nil" {
        return "(nil)".to_string();
    }

    response
        .strip_prefix('+')
        .or_else(|| response.strip_prefix('$'))
        .or_else(|| response.strip_prefix(':'))
        .or_else(|| response.strip_prefix('#'))
        .or_else(|| response.strip_prefix('!'))
        .map(unescape_wire_value)
        .unwrap_or_else(|| response.to_string())
}

fn parse_set(tokens: &[String]) -> Result<Command, ProtocolError> {
    if tokens.len() != 2 && tokens.len() != 4 {
        return Err(ProtocolError::Invalid(
            "SET expects: SET <key> <value> [EX seconds|PX milliseconds]".to_string(),
        ));
    }

    let ttl = if tokens.len() == 4 {
        let amount = tokens[3].parse::<u64>().map_err(|_| {
            ProtocolError::Invalid("TTL duration must be a positive integer".to_string())
        })?;
        if amount == 0 {
            return Err(ProtocolError::Invalid(
                "TTL duration must be greater than zero".to_string(),
            ));
        }

        match tokens[2].to_ascii_uppercase().as_str() {
            "EX" => Some(Duration::from_secs(amount)),
            "PX" => Some(Duration::from_millis(amount)),
            other => {
                return Err(ProtocolError::Invalid(format!(
                    "unsupported SET expiry modifier '{other}', expected EX or PX"
                )));
            }
        }
    } else {
        None
    };

    Ok(Command::Set {
        key: tokens[0].clone(),
        value: tokens[1].clone(),
        ttl,
    })
}

fn parse_snapshot(tokens: &[String]) -> Result<Command, ProtocolError> {
    if tokens.len() != 2 {
        return Err(ProtocolError::Invalid(
            "SNAPSHOT expects: SNAPSHOT SAVE <path> or SNAPSHOT LOAD <path>".to_string(),
        ));
    }

    match tokens[0].to_ascii_uppercase().as_str() {
        "SAVE" => Ok(Command::SnapshotSave {
            path: PathBuf::from(&tokens[1]),
        }),
        "LOAD" => Ok(Command::SnapshotLoad {
            path: PathBuf::from(&tokens[1]),
        }),
        other => Err(ProtocolError::Invalid(format!(
            "unsupported SNAPSHOT action '{other}', expected SAVE or LOAD"
        ))),
    }
}

fn expect_arity(command: &str, tokens: &[String], expected: usize) -> Result<(), ProtocolError> {
    if tokens.len() == expected {
        return Ok(());
    }

    Err(ProtocolError::Invalid(format!(
        "{command} expects {expected} argument(s), got {}",
        tokens.len()
    )))
}

fn snapshot_result(result: Result<usize, StoreError>, action: &str) -> String {
    match result {
        Ok(count) => format!(
            "+OK {action} {count} entr{}",
            if count == 1 { "y" } else { "ies" }
        ),
        Err(err) => format!("!{err}"),
    }
}

fn help_text() -> &'static str {
    "commands: PING; SET <key> <value> [EX seconds|PX milliseconds]; GET <key>; DEL <key>; TTL <key>; SNAPSHOT SAVE <path>; SNAPSHOT LOAD <path>; STATS; QUIT"
}

fn escape_wire_value(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t")
}

fn unescape_wire_value(value: &str) -> String {
    let mut output = String::new();
    let mut escaped = false;

    for ch in value.chars() {
        if escaped {
            output.push(match ch {
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                other => other,
            });
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else {
            output.push(ch);
        }
    }

    if escaped {
        output.push('\\');
    }

    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_quoted_values() {
        let command = parse_command(r#"SET greeting "hello rust" EX 60"#).expect("parse");

        assert_eq!(
            command,
            Command::Set {
                key: "greeting".to_string(),
                value: "hello rust".to_string(),
                ttl: Some(Duration::from_secs(60)),
            }
        );
    }

    #[test]
    fn executes_basic_commands() {
        let mut store = KvStore::with_capacity(2);

        assert_eq!(
            execute_line(&mut store, "SET language rust").response,
            "+OK"
        );
        assert_eq!(execute_line(&mut store, "GET language").response, "$rust");
        assert_eq!(execute_line(&mut store, "DEL language").response, ":1");
        assert_eq!(execute_line(&mut store, "GET language").response, "$nil");
    }

    #[test]
    fn cli_token_encoding_preserves_spaces() {
        let tokens = vec![
            "SET".to_string(),
            "greeting".to_string(),
            "hello rust".to_string(),
        ];

        assert_eq!(
            parse_command(&encode_cli_tokens(&tokens)).expect("parse"),
            Command::Set {
                key: "greeting".to_string(),
                value: "hello rust".to_string(),
                ttl: None,
            }
        );
    }
}
