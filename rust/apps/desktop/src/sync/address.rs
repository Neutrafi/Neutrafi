//! The address of a sync server, SYNC.md section 4, steps 1 and 2.

use super::contract::ServerInfo;
use super::http::{tidy, Failure, Http};
use crate::CommandError;
use nf_sync::wire::{Discovery, DISCOVERY_PATH, PROTOCOL, PROTOCOL_VERSION};
use reqwest::{Method, Url};
use std::time::Duration;

const LOOK_TIME: Duration = Duration::from_secs(12);
const MAX_DISCOVERY_BYTES: usize = 64 * 1024;

/// Scheme, host and port of what the person typed.
pub(super) fn parse(typed: &str) -> Result<String, CommandError> {
    let refuse = |message| Err(CommandError::new("sync.address", message));
    let typed = typed.trim();
    let not_an_address =
        "This is not a server address. One looks like this: https://sync.example.com";
    if typed.is_empty() || typed.len() > 500 {
        return refuse(not_an_address);
    }
    let text = if typed.contains("://") {
        typed.to_owned()
    } else {
        format!("https://{typed}")
    };
    let Ok(url) = Url::parse(&text) else {
        return refuse(not_an_address);
    };
    let Some(host) = url.host_str().filter(|host| !host.is_empty()) else {
        return refuse(not_an_address);
    };
    let local = matches!(host, "localhost" | "127.0.0.1" | "[::1]");
    match url.scheme() {
        "https" => {}
        "http" if local => {}
        "http" => {
            return refuse(
                "The address must start with https://. Without it, anybody in the network could read the sign-in.",
            )
        }
        _ => return refuse(not_an_address),
    }
    let only_a_server = matches!(url.path(), "" | "/")
        && url.query().is_none()
        && url.fragment().is_none()
        && url.username().is_empty()
        && url.password().is_none();
    if !only_a_server {
        return refuse("Enter only the address of the server, without anything after its name.");
    }
    Ok(url.origin().ascii_serialization())
}

/// Ask the server what it is. Every sign-in begins with this.
pub(super) async fn check(typed: &str) -> Result<ServerInfo, CommandError> {
    let address = parse(typed)?;
    let http = Http::new(&address)?;
    let request = http.request(Method::GET, DISCOVERY_PATH).timeout(LOOK_TIME);
    let something_else = || {
        CommandError::new(
            "sync.not_a_sync_server",
            "There is a website here, but no Neutrafi sync server.",
        )
    };
    let answer = match http.send(request, MAX_DISCOVERY_BYTES).await {
        Ok(answer) => answer,
        Err(Failure::Nonsense) => return Err(something_else()),
        Err(failure) => return Err(failure.into()),
    };
    match answer.status {
        200 => {}
        // What a proxy says while the server behind it does not run.
        502..=504 => return Err(Failure::NoAnswer.into()),
        _ => return Err(something_else()),
    }
    let found: Discovery = answer.json().map_err(|_| something_else())?;
    if found.protocol != PROTOCOL {
        return Err(something_else());
    }
    let version = tidy(&found.server_version);
    if !found.versions.contains(&PROTOCOL_VERSION) {
        let mine = env!("CARGO_PKG_VERSION");
        let newest = found.versions.iter().max().copied().unwrap_or(0);
        let which = if newest > PROTOCOL_VERSION {
            "Update Neutrafi on this computer."
        } else {
            "Update the server."
        };
        return Err(CommandError::new(
            "sync.other_version",
            format!("This server is version {version}, and this Neutrafi is version {mine}. They do not understand each other. {which}"),
        ));
    }
    if found.issuer != address {
        // The person who runs the server has to see both to repair it.
        return Err(CommandError::new(
            "sync.other_address",
            format!(
                "This server says that its address is {}. Use that one, or change the address in its settings to {address}.",
                tidy(&found.issuer)
            ),
        ));
    }
    let name = tidy(&found.server_name);
    Ok(ServerInfo {
        name: if name.is_empty() {
            address.clone()
        } else {
            name
        },
        address,
        version,
        sign_in: found.sign_in.iter().take(10).map(|way| tidy(way)).collect(),
    })
}
