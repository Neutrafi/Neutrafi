//! Settings of the server, from the environment or the command line.

use std::ffi::OsString;
use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::{anyhow, bail, Context, Result};
use reqwest::Url;

/// What clap reads. Everything is text here, so that a wrong value gives one
/// clear sentence of ours.
#[derive(clap::Args)]
pub struct Options {
    /// Address that people enter in Neutrafi, such as https://sync.example.com
    #[arg(long, env = "PUBLIC_URL", global = true)]
    public_url: Option<String>,
    /// Folder for the database
    #[arg(long, env = "DATA_DIR", global = true)]
    data_dir: Option<OsString>,
    /// Address and port to listen on [default: 127.0.0.1:8080]
    #[arg(long, env = "LISTEN", global = true)]
    listen: Option<String>,
    /// Name on the pages and in Neutrafi [default: the host of PUBLIC_URL]
    #[arg(long, env = "SERVER_NAME", global = true)]
    server_name: Option<String>,
    /// Who can create an account: `invite`, or `open` with an OpenID provider [default: invite]
    #[arg(long, env = "SIGN_UP", global = true)]
    sign_up: Option<String>,
    /// OpenID provider, such as https://accounts.google.com
    #[arg(long, env = "OIDC_ISSUER", global = true)]
    oidc_issuer: Option<String>,
    #[arg(long, env = "OIDC_CLIENT_ID", global = true)]
    oidc_client_id: Option<String>,
    #[arg(
        long,
        env = "OIDC_CLIENT_SECRET",
        global = true,
        hide_env_values = true
    )]
    oidc_client_secret: Option<String>,
    /// File that holds the client secret
    #[arg(long, env = "OIDC_CLIENT_SECRET_FILE", global = true)]
    oidc_client_secret_file: Option<OsString>,
    /// Name of the provider on its button, such as Google
    #[arg(long, env = "OIDC_NAME", global = true)]
    oidc_name: Option<String>,
    /// Bytes of documents for each account [default: 10485760]
    #[arg(long, env = "MAX_BYTES", global = true)]
    max_bytes: Option<String>,
    /// Documents for each account [default: 10000]
    #[arg(long, env = "MAX_DOCUMENTS", global = true)]
    max_documents: Option<String>,
    /// Computers for each account [default: 20]
    #[arg(long, env = "MAX_COMPUTERS", global = true)]
    max_computers: Option<String>,
}

pub struct Settings {
    /// Scheme, host and port of the server, without a slash at the end.
    pub(crate) issuer: String,
    pub(crate) host: String,
    pub(crate) data_dir: PathBuf,
    pub(crate) listen: SocketAddr,
    pub(crate) server_name: String,
    pub(crate) open_sign_up: bool,
    pub(crate) provider: Option<ProviderSettings>,
    pub max_bytes: u64,
    pub max_documents: u64,
    pub max_computers: u64,
    /// For each computer.
    pub requests_per_minute: u32,
}

/// No `Debug`: it holds the client secret.
#[derive(Clone)]
pub(crate) struct ProviderSettings {
    pub(crate) issuer: String,
    pub(crate) client_id: String,
    pub(crate) client_secret: String,
    pub(crate) name: String,
}

impl Settings {
    /// A server with the default settings.
    pub fn new(public_url: &str, data_dir: impl Into<PathBuf>) -> Result<Self> {
        let url = public_address(public_url)?;
        let host = url.host_str().unwrap_or_default();
        let host = match url.port() {
            Some(port) => format!("{host}:{port}"),
            None => host.to_owned(),
        };
        Ok(Self {
            issuer: url.origin().ascii_serialization(),
            server_name: host.clone(),
            host,
            data_dir: data_dir.into(),
            listen: SocketAddr::from(([127, 0, 0, 1], 8080)),
            open_sign_up: false,
            provider: None,
            max_bytes: 10 * 1024 * 1024,
            max_documents: 10_000,
            max_computers: 20,
            requests_per_minute: 300,
        })
    }

    /// Lets people sign in with an OpenID provider as well.
    pub fn with_provider(
        mut self,
        issuer: &str,
        client_id: &str,
        client_secret: &str,
        name: Option<&str>,
        open_sign_up: bool,
    ) -> Result<Self> {
        let url = Url::parse(issuer)
            .ok()
            .filter(|url| is_safe(url) && url.query().is_none() && url.fragment().is_none())
            .ok_or_else(|| {
                anyhow!(
                    "OIDC_ISSUER must be an address that starts with https://, not \"{issuer}\"."
                )
            })?;
        let name = name.unwrap_or(url.host_str().unwrap_or_default());
        if name == "password" || name.chars().count() > 40 {
            bail!("OIDC_NAME must be the name of the provider, such as Google.");
        }
        self.provider = Some(ProviderSettings {
            issuer: issuer.to_owned(),
            client_id: client_id.to_owned(),
            client_secret: client_secret.to_owned(),
            name: name.to_owned(),
        });
        self.open_sign_up = open_sign_up;
        Ok(self)
    }
}

impl Options {
    pub(crate) fn data_dir(&self) -> Result<PathBuf> {
        given_path(&self.data_dir).context("Set DATA_DIR to the folder for the database.")
    }

    pub(crate) fn listen(&self) -> Result<SocketAddr> {
        let Some(listen) = given(&self.listen) else {
            return Ok(SocketAddr::from(([127, 0, 0, 1], 8080)));
        };
        listen.parse().map_err(|_| {
            anyhow!(
                "LISTEN must be an address and a port, such as 127.0.0.1:8080, not \"{listen}\"."
            )
        })
    }

    pub(crate) fn settings(&self) -> Result<Settings> {
        let public_url = given(&self.public_url).context(
            "Set PUBLIC_URL to the address of this server, such as https://sync.example.com.",
        )?;
        let mut settings = Settings::new(public_url, self.data_dir()?)?;
        settings.listen = self.listen()?;
        if let Some(name) = given(&self.server_name) {
            if name.chars().count() > 60 {
                bail!("SERVER_NAME can have at most 60 characters.");
            }
            settings.server_name = name.to_owned();
        }
        settings.max_bytes = limit("MAX_BYTES", &self.max_bytes, settings.max_bytes)?;
        settings.max_documents =
            limit("MAX_DOCUMENTS", &self.max_documents, settings.max_documents)?;
        settings.max_computers =
            limit("MAX_COMPUTERS", &self.max_computers, settings.max_computers)?;
        let open = match given(&self.sign_up) {
            None | Some("invite") => false,
            Some("open") => true,
            Some(other) => bail!("SIGN_UP must be invite or open, not \"{other}\"."),
        };
        let secret = self.client_secret()?;
        match (
            given(&self.oidc_issuer),
            given(&self.oidc_client_id),
            secret,
        ) {
            (None, None, None) if open => bail!(
                "SIGN_UP=open works only with an OpenID provider. Set OIDC_ISSUER, OIDC_CLIENT_ID and OIDC_CLIENT_SECRET, or use SIGN_UP=invite."
            ),
            (None, None, None) => Ok(settings),
            (Some(issuer), Some(client_id), Some(secret)) => {
                settings.with_provider(issuer, client_id, &secret, given(&self.oidc_name), open)
            }
            _ => bail!(
                "Set OIDC_ISSUER, OIDC_CLIENT_ID and OIDC_CLIENT_SECRET (or OIDC_CLIENT_SECRET_FILE) together, or none of them."
            ),
        }
    }

    fn client_secret(&self) -> Result<Option<String>> {
        match (
            given(&self.oidc_client_secret),
            given_path(&self.oidc_client_secret_file),
        ) {
            (Some(_), Some(_)) => {
                bail!("Set OIDC_CLIENT_SECRET or OIDC_CLIENT_SECRET_FILE, not both.")
            }
            (Some(secret), None) => Ok(Some(secret.to_owned())),
            (None, Some(file)) => {
                let text = std::fs::read_to_string(&file).with_context(|| {
                    format!("Cannot read OIDC_CLIENT_SECRET_FILE {}", file.display())
                })?;
                let secret = text.trim();
                if secret.is_empty() {
                    bail!("OIDC_CLIENT_SECRET_FILE {} is empty.", file.display());
                }
                Ok(Some(secret.to_owned()))
            }
            (None, None) => Ok(None),
        }
    }
}

/// Compose files pass a setting without a value as empty text.
fn given(value: &Option<String>) -> Option<&str> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

/// clap refuses empty text for a `PathBuf`, so the options read `OsString`.
fn given_path(value: &Option<OsString>) -> Option<PathBuf> {
    value
        .as_ref()
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn limit(name: &str, value: &Option<String>, default: u64) -> Result<u64> {
    let Some(text) = given(value) else {
        return Ok(default);
    };
    text.parse()
        .ok()
        .filter(|limit| (1..=u64::from(u32::MAX) * 1024).contains(limit))
        .ok_or_else(|| anyhow!("{name} must be a whole number above 0, not \"{text}\"."))
}

/// True for `https://`, and for `http://` when the traffic stays on this
/// computer.
pub(crate) fn is_safe(url: &Url) -> bool {
    match url.scheme() {
        "https" => url.host_str().is_some(),
        "http" => matches!(
            url.host_str(),
            Some("127.0.0.1") | Some("[::1]") | Some("localhost")
        ),
        _ => false,
    }
}

fn public_address(text: &str) -> Result<Url> {
    let url = Url::parse(text).map_err(|_| {
        anyhow!("PUBLIC_URL must be an address such as https://sync.example.com, not \"{text}\".")
    })?;
    if !is_safe(&url) {
        bail!("PUBLIC_URL must start with https://. Only a server for this computer alone can use http://localhost.");
    }
    if url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        bail!("PUBLIC_URL must have nothing after the host and port, such as https://sync.example.com.");
    }
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_public_address_is_https_or_this_computer() {
        for (text, issuer) in [
            ("https://sync.example.com", "https://sync.example.com"),
            ("https://Sync.Example.com:443/", "https://sync.example.com"),
            (
                "https://sync.example.com:8443",
                "https://sync.example.com:8443",
            ),
            ("http://127.0.0.1:8080", "http://127.0.0.1:8080"),
            ("http://[::1]:8080", "http://[::1]:8080"),
            ("http://localhost:8080", "http://localhost:8080"),
        ] {
            let settings = Settings::new(text, "data").ok();
            assert_eq!(
                settings.map(|s| s.issuer).as_deref(),
                Some(issuer),
                "{text}"
            );
        }
        for text in [
            "",
            "sync.example.com",
            "http://sync.example.com",
            "http://localhost.example.com",
            "http://127.0.0.1.example.com",
            "ftp://sync.example.com",
            "https://sync.example.com/neutrafi",
            "https://sync.example.com/?a=b",
            "https://mira@sync.example.com",
        ] {
            assert!(Settings::new(text, "data").is_err(), "{text}");
        }
    }
}
