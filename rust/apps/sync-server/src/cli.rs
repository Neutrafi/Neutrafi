//! The commands of the program. They open the same database as the running
//! server.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use rusqlite::{params, Connection, OptionalExtension};
use tokio::net::TcpListener;
use tracing_subscriber::filter::LevelFilter;

use crate::accounts::{invite, plain_name};
use crate::db;
use crate::server::serve;
use crate::settings::Options;

/// The Neutrafi Sync server
#[derive(Parser)]
#[command(name = "neutrafi-sync", version, arg_required_else_help = true)]
struct Cli {
    #[command(flatten)]
    options: Options,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the server
    Serve,
    /// Print a link that creates an account, or gives an account a new password
    Invite { name: String },
    /// List the accounts
    List,
    /// Remove an account with everything the server has of it
    Remove {
        name: String,
        /// Do not ask
        #[arg(long)]
        yes: bool,
    },
    /// Sign out all computers of an account
    SignOut { name: String },
    /// Write a copy of the database to a new file, also while the server runs
    Backup { file: PathBuf },
    /// Ask the running server whether it works, for the health check of Docker
    #[command(hide = true)]
    Health,
}

/// Reads the command line and runs one command.
pub fn run() -> ExitCode {
    let cli = Cli::parse();
    match cli.command.run(&cli.options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error:#}");
            ExitCode::FAILURE
        }
    }
}

impl Command {
    fn run(self, options: &Options) -> Result<()> {
        match self {
            Self::Serve => start(options),
            Self::Invite { name } => print_invite(options, &name),
            Self::List => list(&options.data_dir()?),
            Self::Remove { name, yes } => remove(&options.data_dir()?, &name, yes),
            Self::SignOut { name } => sign_out(&options.data_dir()?, &name),
            Self::Backup { file } => backup(&options.data_dir()?, &file),
            Self::Health => health(options.listen()?),
        }
    }
}

#[tokio::main]
async fn start(options: &Options) -> Result<()> {
    let settings = options.settings()?;
    tracing_subscriber::fmt()
        .with_writer(io::stderr)
        .with_max_level(LevelFilter::INFO)
        .with_ansi(false)
        .init();
    let address = settings.listen;
    let listener = TcpListener::bind(address)
        .await
        .with_context(|| format!("Cannot listen on {address}"))?;
    tracing::info!("Neutrafi Sync {}", env!("CARGO_PKG_VERSION"));
    tracing::info!("Listening on {address} for {}", settings.issuer);
    serve(settings, listener, stop_signal()?).await?;
    tracing::info!("Stopped");
    Ok(())
}

/// Done when the system or a person asks the program to stop.
fn stop_signal() -> Result<impl std::future::Future<Output = ()>> {
    #[cfg(unix)]
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    Ok(async move {
        #[cfg(unix)]
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = terminate.recv() => {}
        }
        #[cfg(not(unix))]
        let _ = tokio::signal::ctrl_c().await;
    })
}

fn print_invite(options: &Options, name: &str) -> Result<()> {
    let invite = invite(&options.settings()?, name)?;
    if invite.account_exists {
        println!(
            "{} has an account. This link sets a new password and keeps the data.",
            invite.name
        );
    }
    println!("Send this link. It works once, for 7 days:");
    println!("{}", invite.link);
    Ok(())
}

fn list(data_dir: &Path) -> Result<()> {
    let connection = db::open_existing(data_dir)?;
    let mut query = connection.prepare(
        "SELECT name, password IS NOT NULL,
             (SELECT COUNT(*) FROM devices WHERE account_id = accounts.id),
             (SELECT COUNT(*) FROM documents WHERE account_id = accounts.id),
             (SELECT COALESCE(SUM(LENGTH(envelope)), 0) FROM documents WHERE account_id = accounts.id)
         FROM accounts ORDER BY name",
    )?;
    let mut rows = query.query([])?;
    let mut out = io::stdout().lock();
    writeln!(
        out,
        "{:<24} {:<10} {:>9} {:>9} {:>9}",
        "NAME", "SIGN-IN", "COMPUTERS", "DOCUMENTS", "SIZE"
    )?;
    while let Some(row) = rows.next()? {
        let sign_in = if row.get(1)? { "password" } else { "provider" };
        writeln!(
            out,
            "{:<24} {sign_in:<10} {:>9} {:>9} {:>9}",
            row.get::<_, String>(0)?,
            row.get::<_, u64>(2)?,
            row.get::<_, u64>(3)?,
            size(row.get(4)?),
        )?;
    }
    Ok(())
}

fn size(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_000_000.0)
}

/// The id of the account called `name`.
fn find(connection: &Connection, name: &str) -> Result<i64> {
    connection
        .query_row("SELECT id FROM accounts WHERE name = ?1", [name], |row| {
            row.get(0)
        })
        .optional()?
        .with_context(|| format!("There is no account with the name {name}."))
}

fn remove(data_dir: &Path, name: &str, yes: bool) -> Result<()> {
    let name = plain_name(name);
    let mut connection = db::open_existing(data_dir)?;
    let account = match find(&connection, &name) {
        Ok(account) => account,
        // Nobody has used the invite yet: that is all there is to remove.
        Err(_) if connection.execute("DELETE FROM invites WHERE name = ?1", [&name])? == 1 => {
            println!("Removed the invite of {name}.");
            return Ok(());
        }
        Err(error) => return Err(error),
    };
    if !yes {
        print!("Remove {name} and everything this server has of it? Their computers keep their files. [y/N] ");
        io::stdout().flush()?;
        let mut answer = String::new();
        io::stdin().read_line(&mut answer)?;
        if !matches!(answer.trim(), "y" | "Y" | "yes") {
            bail!("Nothing changed.");
        }
    }
    db::transact(&mut connection, |tx| -> Result<()> {
        tx.execute("DELETE FROM accounts WHERE id = ?1", [account])?;
        tx.execute("DELETE FROM invites WHERE name = ?1", [&name])?;
        Ok(())
    })?;
    println!("Removed {name}.");
    Ok(())
}

fn sign_out(data_dir: &Path, name: &str) -> Result<()> {
    let name = plain_name(name);
    let connection = db::open_existing(data_dir)?;
    let account = find(&connection, &name)?;
    let count = connection.execute("DELETE FROM devices WHERE account_id = ?1", [account])?;
    println!("Signed out {count} computers of {name}.");
    Ok(())
}

fn backup(data_dir: &Path, file: &Path) -> Result<()> {
    let connection = db::open_existing(data_dir)?;
    // SQLite writes into an empty file. Making it here first means that an
    // existing file is never touched, and that only its owner can read it.
    db::private(OpenOptions::new().write(true).create_new(true))
        .open(file)
        .with_context(|| format!("Cannot create {}", file.display()))?;
    let path = file.to_str().context("The file name is not valid text")?;
    let saved = connection
        .execute("VACUUM INTO ?1", params![path])
        .map_err(anyhow::Error::from)
        .and_then(|_| Ok(OpenOptions::new().write(true).open(file)?.sync_all()?))
        .and_then(|()| Ok(fs::metadata(file)?.len()));
    match saved {
        Ok(bytes) => {
            println!("Saved {}.", size(bytes));
            Ok(())
        }
        Err(error) => {
            let _ = fs::remove_file(file);
            Err(error.context(format!("Cannot write the backup to {}", file.display())))
        }
    }
}

#[tokio::main(flavor = "current_thread")]
async fn health(listen: SocketAddr) -> Result<()> {
    let ip = match listen.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(ip) if ip.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
        ip => ip,
    };
    let address = SocketAddr::new(ip, listen.port());
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .build()?;
    let answer = client.get(format!("http://{address}/healthz")).send();
    answer.await?.error_for_status()?;
    Ok(())
}
