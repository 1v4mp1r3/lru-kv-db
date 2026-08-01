use clap::{Parser, Subcommand};
use lru_kv_db::bench;
use lru_kv_db::protocol::{encode_cli_tokens, humanize_response};
use lru_kv_db::server;
use std::error::Error;
use std::io::{self, BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::PathBuf;

const DEFAULT_ADDR: &str = "127.0.0.1:7379";

#[derive(Debug, Parser)]
#[command(author, version, about)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Run the TCP key-value server.
    Server {
        /// Address to bind, for example 127.0.0.1:7379.
        #[arg(long, default_value = DEFAULT_ADDR)]
        addr: String,

        /// Maximum number of live keys retained by LRU eviction.
        #[arg(long, default_value_t = 10_000, value_parser = parse_capacity)]
        capacity: usize,

        /// Load a snapshot before accepting client connections.
        #[arg(long)]
        load: Option<PathBuf>,

        /// Replay and append write-ahead log records at this path.
        #[arg(long)]
        wal: Option<PathBuf>,
    },

    /// Send one command, or open an interactive prompt when no command is provided.
    Client {
        /// Server address.
        #[arg(long, default_value = DEFAULT_ADDR)]
        addr: String,

        /// Command tokens. Example: SET greeting "hello rust" EX 60
        #[arg(trailing_var_arg = true)]
        command: Vec<String>,
    },

    /// Run an in-process SET/GET benchmark.
    Bench {
        /// Number of SET and GET operations to run.
        #[arg(long, default_value_t = 100_000, value_parser = parse_capacity)]
        items: usize,

        /// Store capacity used during the benchmark.
        #[arg(long, default_value_t = 100_000, value_parser = parse_capacity)]
        capacity: usize,
    },
}

fn main() -> Result<(), Box<dyn Error>> {
    let cli = Cli::parse();

    match cli.command {
        Commands::Server {
            addr,
            capacity,
            load,
            wal,
        } => server::run(&addr, capacity, load, wal)?,
        Commands::Client { addr, command } => run_client(&addr, command)?,
        Commands::Bench { items, capacity } => run_bench(items, capacity),
    }

    Ok(())
}

fn run_client(addr: &str, command: Vec<String>) -> io::Result<()> {
    if command.is_empty() {
        return run_interactive_client(addr);
    }

    let line = encode_cli_tokens(&command);
    let response = send_one(addr, &line)?;
    println!("{}", humanize_response(response.trim_end()));
    Ok(())
}

fn run_interactive_client(addr: &str) -> io::Result<()> {
    let mut stream = TcpStream::connect(addr)?;
    let mut reader = BufReader::new(stream.try_clone()?);

    let mut greeting = String::new();
    reader.read_line(&mut greeting)?;
    println!("{}", humanize_response(greeting.trim_end()));
    println!("Type HELP for commands, QUIT to close the session.");

    let stdin = io::stdin();
    loop {
        print!("kv> ");
        io::stdout().flush()?;

        let mut line = String::new();
        if stdin.read_line(&mut line)? == 0 {
            break;
        }

        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        writeln!(stream, "{trimmed}")?;
        stream.flush()?;

        let mut response = String::new();
        reader.read_line(&mut response)?;
        let response = response.trim_end();
        println!("{}", humanize_response(response));

        if response == "+BYE" {
            break;
        }
    }

    Ok(())
}

fn send_one(addr: &str, line: &str) -> io::Result<String> {
    let mut stream = TcpStream::connect(addr)?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut greeting = String::new();
    reader.read_line(&mut greeting)?;

    writeln!(stream, "{line}")?;
    stream.flush()?;

    let mut response = String::new();
    reader.read_line(&mut response)?;
    Ok(response)
}

fn run_bench(items: usize, capacity: usize) {
    let report = bench::run(items, capacity);

    println!("items: {}", report.items);
    println!("capacity: {}", report.capacity);
    println!("retained entries: {}", report.retained_entries);
    println!("SET ops/sec: {:.0}", report.set_ops_per_sec);
    println!("GET ops/sec: {:.0}", report.get_ops_per_sec);
}

fn parse_capacity(value: &str) -> Result<usize, String> {
    let parsed = value
        .parse::<usize>()
        .map_err(|_| "value must be a positive integer".to_string())?;

    if parsed == 0 {
        return Err("value must be greater than zero".to_string());
    }

    Ok(parsed)
}
