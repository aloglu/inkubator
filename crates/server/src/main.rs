//! The `inkubator` program: runs the server, and a few one-off commands.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use inkubator_core::{import_v2, now, Store};
use inkubator_server::config::{default_data_dir, Config};
use inkubator_server::{codes, router, run_backup_schedule, AppState, VERSION};

const HELP: &str = "\
Inkubator — your fountain pens, inks and swatches, in your browser.

Usage:
  inkubator [options]                     Start Inkubator
  inkubator setup-code [options]          Make a one-time code for adding a passkey
  inkubator import-v2 <folder> [options]  Bring in a collection from Inkubator 2.x
  inkubator healthcheck [options]         Exit 0 if Inkubator answers (for Docker)
  inkubator --version | --help

Options:
  --data-dir <folder>  Where your collection is kept
                       (default: INKUBATOR_DATA_DIR, else your system's data folder)
  --port <number>      Port to listen on (default: PORT, else 8080)
  --host <address>     Address to listen on (default: INKUBATOR_HOST, else this computer only, 127.0.0.1)

You sign in with a passkey, at an https:// address or on localhost. The first
one, or a new one if you lose yours, is added with a setup code.
";

fn main() -> ExitCode {
    let args = match Args::parse(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(message) => {
            eprintln!("{message}\n\nRun `inkubator --help` for the options.");
            return ExitCode::from(2);
        }
    };
    match args.command.as_str() {
        "help" => {
            print!("{HELP}");
            ExitCode::SUCCESS
        }
        "version" => {
            println!("Inkubator {VERSION}");
            ExitCode::SUCCESS
        }
        "setup-code" => setup_code(&args),
        "import-v2" => import(&args),
        "healthcheck" => healthcheck(&args),
        _ => serve(&args),
    }
}

/// The command and its options; options are passed on under the names of the
/// environment variables they stand in for.
struct Args {
    command: String,
    folder: Option<String>,
    options: HashMap<&'static str, String>,
}

impl Args {
    fn parse(raw: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut command = String::from("serve");
        let mut folder = None;
        let mut options = HashMap::new();
        let mut raw = raw.peekable();
        // The command may come before or after the options.
        let mut chosen = false;
        while let Some(arg) = raw.next() {
            let key = match arg.as_str() {
                "-h" | "--help" | "help" => {
                    command = "help".into();
                    continue;
                }
                "-V" | "--version" | "version" => {
                    command = "version".into();
                    continue;
                }
                "--data-dir" => "INKUBATOR_DATA_DIR",
                "--port" => "PORT",
                "--host" => "INKUBATOR_HOST",
                "serve" | "setup-code" | "import-v2" | "healthcheck" if !chosen => {
                    command = arg;
                    chosen = true;
                    continue;
                }
                other if !other.starts_with('-') && command == "import-v2" && folder.is_none() => {
                    folder = Some(other.to_string());
                    continue;
                }
                other => return Err(format!("Unknown option or command: {other}")),
            };
            let value = raw.next().ok_or_else(|| format!("{arg} needs a value."))?;
            options.insert(key, value);
        }
        Ok(Self {
            command,
            folder,
            options,
        })
    }

    /// An option, else the environment variable of the same name.
    fn get(&self, key: &str) -> Option<String> {
        self.options
            .get(key)
            .cloned()
            .or_else(|| std::env::var(key).ok())
    }

    fn data_dir(&self) -> PathBuf {
        self.get("INKUBATOR_DATA_DIR")
            .or_else(|| self.get("DATA_DIR"))
            .filter(|dir| !dir.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(default_data_dir)
    }
}

fn serve(args: &Args) -> ExitCode {
    let config = match Config::from_lookup(|key| args.get(key)) {
        Ok(config) => config,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::FAILURE;
        }
    };
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("Could not start: {error}");
            return ExitCode::FAILURE;
        }
    };
    runtime.block_on(run(config))
}

async fn run(config: Config) -> ExitCode {
    let address = SocketAddr::new(config.host, config.port);
    let data_dir = config.data_dir.clone();
    let state = match AppState::new(config) {
        Ok(state) => state,
        Err(error) => {
            eprintln!(
                "Could not open the data folder {}: {error}",
                data_dir.display()
            );
            return ExitCode::FAILURE;
        }
    };
    let first_code = if state.passkeys.is_empty() {
        match codes::create(&data_dir, None) {
            Ok(code) => Some(code),
            Err(message) => {
                eprintln!("{message}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        None
    };
    tokio::spawn(run_backup_schedule(state.store.clone()));

    let listener = match tokio::net::TcpListener::bind(address).await {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("Could not listen on {address}: {error}");
            eprintln!("Is another program (or another Inkubator) using port {}? Choose another with --port.", address.port());
            return ExitCode::FAILURE;
        }
    };
    // Passkeys work on `localhost`, not on 127.0.0.1.
    let shown = if address.ip().is_unspecified() || address.ip().is_loopback() {
        format!("http://localhost:{}", address.port())
    } else {
        format!("http://{address}")
    };
    println!("Inkubator {VERSION} is running. Open {shown} in your browser.");
    println!("Your collection is kept in {}", data_dir.display());
    if let Some(code) = first_code {
        println!("There is no passkey yet. Add yours with this setup code: {code}");
    }

    if let Err(error) = axum::serve(listener, router(state))
        .with_graceful_shutdown(stop_signal())
        .await
    {
        eprintln!("Server error: {error}");
        return ExitCode::FAILURE;
    }
    println!("Inkubator stopped.");
    ExitCode::SUCCESS
}

/// Ctrl+C, or SIGTERM from Docker or a service manager.
async fn stop_signal() {
    let interrupt = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = interrupt => {}
        () = terminate => {}
    }
}

fn setup_code(args: &Args) -> ExitCode {
    let data_dir = args.data_dir();
    if !data_dir.is_dir() {
        eprintln!(
            "There is no data folder at {}. Start Inkubator once first, or name its folder with --data-dir.",
            data_dir.display()
        );
        return ExitCode::FAILURE;
    }
    match codes::create(&data_dir, Some(now() + codes::LIFETIME_MS)) {
        Ok(code) => {
            println!("Setup code: {code}");
            println!("Enter it on the sign-in page within 15 minutes to add a passkey.");
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn import(args: &Args) -> ExitCode {
    let Some(from) = args.folder.as_ref().map(PathBuf::from) else {
        eprintln!(
            "Usage: inkubator import-v2 <your Inkubator 2.x data folder> [--data-dir <folder>]"
        );
        return ExitCode::from(2);
    };
    let to = args.data_dir();
    if from == to {
        eprintln!(
            "Choose a different data folder for 3.0; the 2.x folder is only read, never changed."
        );
        return ExitCode::from(2);
    }
    let result = Store::open(&to)
        .map_err(import_v2::ImportError::from)
        .and_then(|store| import_v2::import(&from, &store, now()));
    match result {
        Ok(report) => {
            println!("Imported into {}", to.display());
            println!(
                "  {} pens, {} inks, {} swatches, {} photos",
                report.pens, report.inks, report.swatches, report.images
            );
            println!(
                "  {} fills ({} pens inked now), {} activity entries",
                report.fills, report.open_fills, report.activity
            );
            if !report.warnings.is_empty() {
                println!("\n{} adjustment(s):", report.warnings.len());
                for warning in &report.warnings {
                    println!("  - {warning}");
                }
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("Import failed: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Asks the running server for /api/health over plain HTTP; no extra tools needed in the image.
fn healthcheck(args: &Args) -> ExitCode {
    let port: u16 = args
        .get("PORT")
        .or_else(|| args.get("INKUBATOR_PORT"))
        .and_then(|p| p.trim().parse().ok())
        .unwrap_or(8080);
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let answer = (|| -> std::io::Result<String> {
        let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(3))?;
        stream.set_read_timeout(Some(Duration::from_secs(3)))?;
        stream.write_all(b"GET /api/health HTTP/1.0\r\nHost: localhost\r\n\r\n")?;
        let mut reply = String::new();
        stream.read_to_string(&mut reply)?;
        Ok(reply)
    })();
    match answer {
        Ok(reply) if reply.starts_with("HTTP/1.1 200") || reply.starts_with("HTTP/1.0 200") => {
            ExitCode::SUCCESS
        }
        Ok(reply) => {
            eprintln!("Unhealthy: {}", reply.lines().next().unwrap_or("no answer"));
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("Unhealthy: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Args;

    fn parse(args: &[&str]) -> Result<Args, String> {
        Args::parse(args.iter().map(|a| a.to_string()))
    }

    #[test]
    fn commands_and_options_go_in_any_order() {
        let a = parse(&["setup-code", "--data-dir", "/x"]).unwrap();
        let b = parse(&["--data-dir", "/x", "setup-code"]).unwrap();
        for args in [a, b] {
            assert_eq!(args.command, "setup-code");
            assert_eq!(
                args.options.get("INKUBATOR_DATA_DIR").map(String::as_str),
                Some("/x")
            );
        }
        let import = parse(&["--data-dir", "/new", "import-v2", "/old"]).unwrap();
        assert_eq!(
            (import.command.as_str(), import.folder.as_deref()),
            ("import-v2", Some("/old"))
        );
        assert_eq!(parse(&[]).unwrap().command, "serve");
        assert_eq!(
            parse(&["--port", "9000"])
                .unwrap()
                .options
                .get("PORT")
                .map(String::as_str),
            Some("9000")
        );
    }

    #[test]
    fn mistakes_are_reported() {
        assert!(parse(&["--port"]).is_err(), "an option without its value");
        assert!(parse(&["--colour", "blue"]).is_err());
        assert!(parse(&["serve", "setup-code"]).is_err(), "two commands");
    }
}
