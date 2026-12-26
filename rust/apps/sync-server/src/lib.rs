//! The Neutrafi Sync server, docs/protocol/SYNC.md sections 4 to 6. It stores
//! documents that it cannot read.
//!
//! A test can start it inside its own process:
//!
//! ```no_run
//! # async fn start(dir: &std::path::Path) -> anyhow::Result<()> {
//! let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
//! let address = format!("http://{}", listener.local_addr()?);
//! let settings = neutrafi_sync::Settings::new(&address, dir)?;
//! let invite = neutrafi_sync::invite(&settings, "mira")?;
//! tokio::spawn(neutrafi_sync::serve(settings, listener, std::future::pending()));
//! # Ok(())
//! # }
//! ```

mod accounts;
mod api;
mod cli;
mod db;
mod docs;
mod error;
mod joins;
mod limits;
mod pages;
mod provider;
mod secret;
mod server;
mod settings;
mod sign_in;
mod token;

pub use accounts::{invite, Invite};
pub use cli::run;
pub use server::serve;
pub use settings::Settings;

pub(crate) use server::{json, App};
