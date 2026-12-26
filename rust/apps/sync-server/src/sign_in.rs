//! Signing in with the browser, SYNC.md section 4: the app's request, the
//! provider's answer and the invite.

use std::sync::Arc;

use axum::extract::rejection::{FormRejection, QueryRejection};
use axum::extract::{Form, Path, Query, State};
use axum::http::{header, HeaderMap};
use axum::response::{IntoResponse, Redirect, Response};
use nf_sync::wire::CLIENT_ID;
use reqwest::Url;
use rusqlite::{params, OptionalExtension};
use serde::Deserialize;

use crate::accounts::{
    accept_invite, account_name, account_of, find_invite, plain_name, Accepted, Credential,
    Identity, MIN_PASSWORD_CHARS,
};
use crate::db::now_ms;
use crate::error::PageError;
use crate::limits::{Decision, SIGN_IN_MS};
use crate::pages::{self, Page, Problem};
use crate::secret::{is_base64url, new_secret, read_user_code, sha256, show_user_code, Hash};
use crate::App;

type PageResult = Result<Response, PageError>;

/// The query of `/authorize`. A parameter that is there twice is an error, as
/// RFC 6749 section 3.1 wants.
#[derive(Clone, Deserialize)]
pub(crate) struct AppRequest {
    response_type: String,
    client_id: String,
    redirect_uri: String,
    state: String,
    code_challenge: String,
    code_challenge_method: String,
}

impl AppRequest {
    fn is_valid(&self) -> bool {
        self.response_type == "code"
            && self.client_id == CLIENT_ID
            && is_loopback_redirect(&self.redirect_uri)
            && (1..=512).contains(&self.state.len())
            && self.state.bytes().all(|b| b.is_ascii_graphic())
            && self.code_challenge.len() == 43
            && is_base64url(&self.code_challenge)
            && self.code_challenge_method == "S256"
    }

    fn query(&self) -> String {
        let pairs = [
            ("response_type", &self.response_type),
            ("client_id", &self.client_id),
            ("redirect_uri", &self.redirect_uri),
            ("state", &self.state),
            ("code_challenge", &self.code_challenge),
            ("code_challenge_method", &self.code_challenge_method),
        ];
        with_query("http://127.0.0.1/", &pairs)
            .split_once('?')
            .map_or_else(String::new, |(_, query)| query.to_owned())
    }

    /// Sends the browser back to the app.
    fn answer(&self, app: &App, name: &str, value: &str) -> Response {
        let pairs = [
            (name, value),
            ("state", &self.state),
            ("iss", &app.settings.issuer),
        ];
        Redirect::to(&with_query(&self.redirect_uri, &pairs)).into_response()
    }
}

/// Exactly `http://127.0.0.1:{port}/`. Compared as text: what a browser makes
/// of anything else is not worth finding out.
fn is_loopback_redirect(address: &str) -> bool {
    address
        .strip_prefix("http://127.0.0.1:")
        .and_then(|rest| rest.strip_suffix('/'))
        .and_then(|port| port.parse::<u16>().ok().filter(|p| p.to_string() == port))
        .is_some_and(|port| port != 0)
}

fn with_query(address: &str, pairs: &[(&str, impl AsRef<str>)]) -> String {
    Url::parse_with_params(address, pairs).map_or_else(|_| address.to_owned(), String::from)
}

/// What a posted form of a page can hold.
#[derive(Deserialize)]
pub(crate) struct SignInForm {
    #[serde(default)]
    name: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    code: String,
    /// `provider` when that button was pressed.
    with: Option<String>,
    /// When the page is too old. It only spares a person a dead end, so it
    /// does not matter that they could change it.
    until: Option<i64>,
}

/// True when the form was posted by a page of this server. Browsers send
/// `Origin` with every posted form and pages cannot change it.
fn from_our_page(app: &App, headers: &HeaderMap) -> bool {
    headers
        .get(header::ORIGIN)
        .is_some_and(|origin| origin.as_bytes() == app.settings.issuer.as_bytes())
}

pub(crate) async fn authorize(
    State(app): State<Arc<App>>,
    request: Result<Query<AppRequest>, QueryRejection>,
) -> Page {
    let Some(Query(request)) = request.ok().filter(|request| request.is_valid()) else {
        return pages::wrong_request();
    };
    sign_in_page(&app, &request, "", None)
}

fn sign_in_page(app: &App, request: &AppRequest, name: &str, problem: Option<Problem>) -> Page {
    let until = now_ms() + SIGN_IN_MS;
    pages::sign_in(&app.settings, &request.query(), until, name, problem)
        .form_leads_to(&request.redirect_uri)
}

pub(crate) async fn authorize_form(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    request: Result<Query<AppRequest>, QueryRejection>,
    form: Result<Form<SignInForm>, FormRejection>,
) -> PageResult {
    if !from_our_page(&app, &headers) {
        return Ok(pages::other_site().into_response());
    }
    let (Some(Query(request)), Ok(Form(form))) =
        (request.ok().filter(|request| request.is_valid()), form)
    else {
        return Ok(pages::wrong_request().into_response());
    };
    if form.until.is_some_and(|until| until < now_ms()) {
        return Ok(pages::too_late().into_response());
    }
    if form.with.is_some() {
        return to_provider(&app, Purpose::App(request)).await;
    }
    match check_password(&app, &form.name, form.password).await? {
        Ok(account) => send_code(&app, &request, account).await,
        Err(problem) => Ok(sign_in_page(&app, &request, &form.name, Some(problem)).into_response()),
    }
}

/// The account, or what to tell the person. An unknown name and a wrong
/// password give the same answer after the same work.
async fn check_password(
    app: &App,
    name: &str,
    password: String,
) -> anyhow::Result<Result<i64, Problem>> {
    let name = plain_name(name);
    if name.chars().count() > 64 {
        return Ok(Err(Problem::WrongPassword));
    }
    // Counted before the check, so that attempts at the same moment count too.
    if let Err(seconds) = app.wrong_passwords.take(name.clone(), now_ms()) {
        return Ok(Err(Problem::TooMany { seconds }));
    }
    let wanted = name.clone();
    let found = app
        .db
        .run(move |tx| -> anyhow::Result<_> {
            let sql = "SELECT id, password FROM accounts WHERE name = ?1 AND password IS NOT NULL";
            let row = tx.query_row(sql, [wanted], |row| Ok((row.get(0)?, row.get(1)?)));
            Ok(row.optional()?)
        })
        .await?;
    let (account, stored) = found.unzip();
    match (app.passwords.check(password, stored).await?, account) {
        (Ok(true), Some(account)) => {
            app.wrong_passwords.give_back(&name);
            Ok(Ok(account))
        }
        (Ok(_), _) => Ok(Err(Problem::WrongPassword)),
        (Err(_), _) => {
            app.wrong_passwords.give_back(&name);
            Ok(Err(Problem::Busy))
        }
    }
}

/// An authorization code that waits for the app.
pub(crate) struct Code {
    pub(crate) account: i64,
    pub(crate) redirect_uri: String,
    pub(crate) challenge: String,
}

async fn has_room(app: &App, account: i64) -> anyhow::Result<bool> {
    let max = app.settings.max_computers;
    app.db
        .run(move |tx| -> anyhow::Result<_> { Ok(computers(tx, account)? < max) })
        .await
}

pub(crate) fn computers(tx: &rusqlite::Transaction<'_>, account: i64) -> rusqlite::Result<u64> {
    let sql = "SELECT COUNT(*) FROM devices WHERE account_id = ?1";
    tx.query_row(sql, [account], |row| row.get(0))
}

async fn send_code(app: &App, request: &AppRequest, account: i64) -> PageResult {
    if !has_room(app, account).await? {
        return Ok(pages::too_many_computers(&app.settings).into_response());
    }
    let code = Code {
        account,
        redirect_uri: request.redirect_uri.clone(),
        challenge: request.code_challenge.clone(),
    };
    Ok(match app.codes.add(code, now_ms())? {
        Some(code) => request.answer(app, "code", &code),
        None => pages::busy().into_response(),
    })
}

/// Why somebody went to the provider.
pub(crate) enum Purpose {
    App(AppRequest),
    Terminal { code: String },
    Invite { token: Hash },
}

pub(crate) struct ProviderSignIn {
    purpose: Purpose,
    nonce: String,
    verifier: String,
}

async fn to_provider(app: &App, purpose: Purpose) -> PageResult {
    let Some(provider) = &app.provider else {
        return Ok(pages::wrong_request().into_response());
    };
    let (nonce, verifier) = (new_secret()?, new_secret()?);
    let waiting = ProviderSignIn {
        purpose,
        nonce: nonce.clone(),
        verifier: verifier.clone(),
    };
    let Some(state) = app.at_provider.add(waiting, now_ms())? else {
        return Ok(pages::busy().into_response());
    };
    Ok(match provider.address(&state, &nonce, &verifier).await {
        Ok(address) => pages::to_provider(&app.settings, address).into_response(),
        Err(error) => {
            tracing::error!("Cannot start a sign-in at the OpenID provider: {error:#}");
            pages::provider_failed(&app.settings).into_response()
        }
    })
}

#[derive(Deserialize)]
pub(crate) struct ProviderAnswer {
    state: String,
    code: Option<String>,
}

/// Where the provider sends the browser back to.
pub(crate) async fn callback(
    State(app): State<Arc<App>>,
    answer: Result<Query<ProviderAnswer>, QueryRejection>,
) -> PageResult {
    let (Ok(Query(answer)), Some(provider)) = (answer, &app.provider) else {
        return Ok(pages::wrong_request().into_response());
    };
    let Some(sign_in) = app.at_provider.take(&answer.state, now_ms()) else {
        return Ok(pages::too_late().into_response());
    };
    let Some(code) = answer.code else {
        // The person said no there, or the provider did.
        return Ok(match sign_in.purpose {
            Purpose::App(request) => request.answer(&app, "error", "access_denied"),
            _ => pages::not_signed_in().into_response(),
        });
    };
    let identity = provider
        .identity(&code, &sign_in.verifier, &sign_in.nonce, now_ms())
        .await;
    let identity = match identity {
        Ok(identity) => identity,
        Err(error) => {
            tracing::error!("A sign-in at the OpenID provider failed: {error:#}");
            return Ok(pages::provider_failed(&app.settings).into_response());
        }
    };
    if let Purpose::Invite { token } = sign_in.purpose {
        return confirm_invite(&app, token, identity).await;
    }
    let open = app.settings.open_sign_up;
    let account = app
        .db
        .run(move |tx| account_of(tx, &identity, open))
        .await?;
    match (account, sign_in.purpose) {
        (Some(account), Purpose::App(request)) => send_code(&app, &request, account).await,
        (Some(account), Purpose::Terminal { code }) => {
            confirm_terminal(&app, account, code, "").await
        }
        _ => Ok(pages::no_account(&app.settings).into_response()),
    }
}

/// A step that waits for a yes. After a sign-in at the provider it must be
/// asked in the browser that came back from there: somebody could start here
/// and send the address at the provider to another person.
pub(crate) enum Confirm {
    Terminal { account: i64, code: String },
    Invite { token: Hash, identity: Identity },
}

#[derive(Deserialize)]
pub(crate) struct ConfirmForm {
    ticket: String,
    answer: String,
}

async fn confirm_terminal(app: &App, account: i64, code: String, name: &str) -> PageResult {
    if !app.terminals.is_waiting(&code, now_ms()) {
        let problem = Some(Problem::WrongCode);
        return Ok(pages::connect(&app.settings, "", name, problem).into_response());
    }
    if !has_room(app, account).await? {
        return Ok(pages::too_many_computers(&app.settings).into_response());
    }
    let shown = show_user_code(&code);
    let name = app.db.run(move |tx| account_name(tx, account)).await?;
    let ticket = app
        .confirms
        .add(Confirm::Terminal { account, code }, now_ms())?;
    Ok(match ticket {
        Some(ticket) => pages::confirm_terminal(&ticket, &name, &shown).into_response(),
        None => pages::busy().into_response(),
    })
}

async fn confirm_invite(app: &App, token: Hash, identity: Identity) -> PageResult {
    let found = app.db.run(move |tx| find_invite(tx, &token)).await?;
    let Some((name, exists)) = found else {
        return Ok(pages::dead_invite().into_response());
    };
    let ticket = app
        .confirms
        .add(Confirm::Invite { token, identity }, now_ms())?;
    Ok(match ticket {
        Some(ticket) => {
            pages::confirm_invite(&app.settings, &ticket, &name, exists).into_response()
        }
        None => pages::busy().into_response(),
    })
}

pub(crate) async fn confirm(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    form: Result<Form<ConfirmForm>, FormRejection>,
) -> PageResult {
    if !from_our_page(&app, &headers) {
        return Ok(pages::other_site().into_response());
    }
    let Ok(Form(form)) = form else {
        return Ok(pages::wrong_request().into_response());
    };
    let Some(step) = app.confirms.take(&form.ticket, now_ms()) else {
        return Ok(pages::too_late().into_response());
    };
    let yes = form.answer == "yes";
    match step {
        Confirm::Terminal { account, code } => {
            let decision = if yes {
                Decision::Connect { account }
            } else {
                Decision::Refuse
            };
            let page = match (app.terminals.decide(&code, decision, now_ms()), yes) {
                (false, _) => pages::too_late(),
                (true, true) => pages::terminal_connected(),
                (true, false) => pages::nothing_changed(),
            };
            Ok(page.into_response())
        }
        Confirm::Invite { .. } if !yes => Ok(pages::nothing_changed().into_response()),
        Confirm::Invite { token, identity } => {
            accept(&app, token, Credential::Provider(identity)).await
        }
    }
}

async fn accept(app: &App, token: Hash, credential: Credential) -> PageResult {
    let accepted = app
        .db
        .run(move |tx| accept_invite(tx, &token, &credential))
        .await?;
    let page = match accepted {
        Accepted::Yes => pages::account_ready(&app.settings),
        Accepted::DeadInvite => pages::dead_invite(),
        Accepted::IdentityInUse => pages::identity_in_use(&app.settings),
    };
    Ok(page.into_response())
}

/// Only shows the invite: programs that preview links open it as well.
pub(crate) async fn invite(State(app): State<Arc<App>>, Path(token): Path<String>) -> PageResult {
    invite_page(&app, &token, None).await
}

async fn invite_page(app: &App, token: &str, problem: Option<Problem>) -> PageResult {
    let hash = sha256(token.as_bytes());
    let found = app.db.run(move |tx| find_invite(tx, &hash)).await?;
    Ok(match found {
        Some((name, exists)) => {
            pages::invite(&app.settings, token, &name, exists, problem).into_response()
        }
        None => pages::dead_invite().into_response(),
    })
}

pub(crate) async fn invite_form(
    State(app): State<Arc<App>>,
    Path(token): Path<String>,
    headers: HeaderMap,
    form: Result<Form<SignInForm>, FormRejection>,
) -> PageResult {
    if !from_our_page(&app, &headers) {
        return Ok(pages::other_site().into_response());
    }
    let Ok(Form(form)) = form else {
        return Ok(pages::wrong_request().into_response());
    };
    let hash = sha256(token.as_bytes());
    if form.with.is_some() {
        return to_provider(&app, Purpose::Invite { token: hash }).await;
    }
    let short = form.password.chars().count() < MIN_PASSWORD_CHARS;
    let works = app
        .db
        .run(move |tx| -> anyhow::Result<_> { Ok(find_invite(tx, &hash)?.is_some()) })
        .await?;
    // Hashing takes work, so an invite that does not work never gets that far.
    if short || !works {
        return invite_page(&app, &token, Some(Problem::ShortPassword)).await;
    }
    match app.passwords.hash(form.password).await? {
        Ok(password) => accept(&app, hash, Credential::Password(password)).await,
        Err(_) => invite_page(&app, &token, Some(Problem::Busy)).await,
    }
}

pub(crate) async fn connect(State(app): State<Arc<App>>) -> Page {
    pages::connect(&app.settings, "", "", None)
}

pub(crate) async fn connect_form(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    form: Result<Form<SignInForm>, FormRejection>,
) -> PageResult {
    if !from_our_page(&app, &headers) {
        return Ok(pages::other_site().into_response());
    }
    let Ok(Form(form)) = form else {
        return Ok(pages::wrong_request().into_response());
    };
    let again = |problem| {
        let page = pages::connect(&app.settings, &form.code, &form.name, Some(problem));
        Ok(page.into_response())
    };
    let Some(code) = read_user_code(&form.code) else {
        return again(Problem::WrongCode);
    };
    if form.with.is_some() {
        return to_provider(&app, Purpose::Terminal { code }).await;
    }
    // Whether the code is right is said only to somebody with an account, so
    // nobody else can try codes.
    match check_password(&app, &form.name, form.password.clone()).await? {
        Ok(account) => confirm_terminal(&app, account, code, &form.name).await,
        Err(problem) => again(problem),
    }
}

/// Ends the sign-in whose code was used a second time.
pub(crate) fn end_token_of_code(
    tx: &rusqlite::Transaction<'_>,
    code: &str,
) -> rusqlite::Result<usize> {
    tx.execute(
        "DELETE FROM devices WHERE code_hash = ?1",
        params![sha256(code.as_bytes())],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_port_of_this_computer_gets_the_code() {
        assert!(is_loopback_redirect("http://127.0.0.1:1/"));
        assert!(is_loopback_redirect("http://127.0.0.1:65535/"));
        for address in [
            "http://127.0.0.1/",
            "http://127.0.0.1:/",
            "http://127.0.0.1:0/",
            "http://127.0.0.1:080/",
            "http://127.0.0.1:+80/",
            "http://127.0.0.1:65536/",
            "http://127.0.0.1:8080",
            "http://127.0.0.1:8080//",
            "http://127.0.0.1:8080/a",
            "http://127.0.0.1:8080/?a=/",
            "http://127.0.0.1:8080@evil.example/",
            "http://127.0.0.1:8080.evil.example/",
            "http://127.0.0.1.evil.example:8080/",
            "https://127.0.0.1:8080/",
            "HTTP://127.0.0.1:8080/",
            "http://localhost:8080/",
            "http://[::1]:8080/",
            " http://127.0.0.1:8080/",
            "http://127.0.0.1:8080/\n",
        ] {
            assert!(!is_loopback_redirect(address), "{address:?}");
        }
    }
}
