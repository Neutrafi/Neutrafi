//! The pages in the browser: plain HTML, one stylesheet, no script.

use std::fmt::Write;

use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};

use crate::settings::Settings;

pub(crate) const STYLE: &str = include_str!("style.css");

/// The two waves of the app mark.
const MARK: &str = r##"<svg width="27" height="18" viewBox="9 14 30 20" fill="none" aria-hidden="true"><path d="M10.5 24c2.8-9.8 5.6-9.8 6.4-4.9S21.2 33.8 24 24s5.6-9.8 6.4-4.9S34.7 33.8 37.5 24" stroke="currentColor" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round"/></svg>"##;

const TRY_AGAIN: &str = "Go back to Neutrafi to try again.";

pub(crate) struct Page {
    status: StatusCode,
    title: String,
    body: String,
    /// Where a form may lead besides this server. Browsers apply `form-action`
    /// to the redirects after a posted form as well.
    form_leads_to: Option<String>,
    go_to: Option<String>,
    wait_seconds: Option<i64>,
}

impl Page {
    fn new(status: StatusCode, title: &str, body: String) -> Self {
        Self {
            status,
            title: title.to_owned(),
            body,
            form_leads_to: None,
            go_to: None,
            wait_seconds: None,
        }
    }

    /// A page with a heading and one line of text.
    fn message(status: StatusCode, title: &str, text: &str) -> Self {
        let body = format!(
            "<h1>{}</h1><p class=\"quiet\">{}</p>",
            esc(title),
            esc(text)
        );
        Self::new(status, title, body)
    }

    pub(crate) fn form_leads_to(mut self, address: &str) -> Self {
        self.form_leads_to = Some(address.trim_end_matches('/').to_owned());
        self
    }
}

impl IntoResponse for Page {
    fn into_response(self) -> Response {
        let refresh = self.go_to.as_deref().map_or_else(String::new, |address| {
            format!(
                "<meta http-equiv=\"refresh\" content=\"0;url={}\">",
                esc(address)
            )
        });
        let html = format!(
            "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
             <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
             <meta name=\"color-scheme\" content=\"light dark\">{refresh}\
             <title>{title} · Neutrafi Sync</title>\
             <link rel=\"stylesheet\" href=\"/style.css?v={version}\"></head>\
             <body><main><p class=\"brand\">{MARK} Neutrafi Sync</p>{body}</main></body></html>",
            title = esc(&self.title),
            version = env!("CARGO_PKG_VERSION"),
            body = self.body,
        );
        let policy = format!(
            "default-src 'none'; style-src 'self'; base-uri 'none'; frame-ancestors 'none'; \
             form-action 'self' {}",
            self.form_leads_to.unwrap_or_default()
        );
        let mut headers = HeaderMap::new();
        headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/html; charset=utf-8"),
        );
        // `same-origin` keeps the invite in the address away from other sites.
        // `no-referrer` would also send `Origin: null` with our own forms.
        headers.insert(
            header::REFERRER_POLICY,
            HeaderValue::from_static("same-origin"),
        );
        if let Ok(policy) = HeaderValue::from_str(policy.trim_end()) {
            headers.insert(header::CONTENT_SECURITY_POLICY, policy);
        }
        if let Some(seconds) = self.wait_seconds {
            headers.insert(header::RETRY_AFTER, HeaderValue::from(seconds));
        }
        (self.status, headers, html).into_response()
    }
}

/// Text that is safe between tags and inside quoted attributes.
fn esc(text: &str) -> String {
    let mut safe = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => safe.push_str("&amp;"),
            '<' => safe.push_str("&lt;"),
            '>' => safe.push_str("&gt;"),
            '"' => safe.push_str("&quot;"),
            '\'' => safe.push_str("&#39;"),
            other => safe.push(other),
        }
    }
    safe
}

/// What is wrong with a form that is shown again.
#[derive(Clone, Copy)]
pub(crate) enum Problem {
    WrongPassword,
    TooMany { seconds: i64 },
    Busy,
    ShortPassword,
    WrongCode,
}

impl Problem {
    fn text(self) -> &'static str {
        match self {
            Self::WrongPassword => "Wrong name or password.",
            Self::TooMany { .. } => "Too many attempts. Wait one minute, then try again.",
            Self::Busy => "The server is busy. Wait one minute, then try again.",
            Self::ShortPassword => "This password is too short. Use 12 characters or more.",
            Self::WrongCode => {
                "This code does not work. Check it, or start again in the terminal for a new one."
            }
        }
    }

    fn status(self) -> StatusCode {
        match self {
            Self::WrongPassword => StatusCode::FORBIDDEN,
            Self::TooMany { .. } => StatusCode::TOO_MANY_REQUESTS,
            Self::Busy => StatusCode::SERVICE_UNAVAILABLE,
            Self::ShortPassword | Self::WrongCode => StatusCode::UNPROCESSABLE_ENTITY,
        }
    }
}

/// Starts a form page. The title begins with the problem, because a screen
/// reader reads it first.
fn form_page(title: &str, heading: &str, problem: Option<Problem>, rest: &str) -> Page {
    let mut body = format!("<h1>{}</h1>", esc(heading));
    let Some(problem) = problem else {
        body.push_str(rest);
        return Page::new(StatusCode::OK, title, body);
    };
    let text = problem.text();
    let _ = write!(
        body,
        "<p class=\"error\" id=\"problem\" role=\"alert\">{text}</p>{rest}"
    );
    let mut page = Page::new(problem.status(), &format!("{text} {title}"), body);
    page.wait_seconds = match problem {
        Problem::TooMany { seconds } => Some(seconds),
        Problem::Busy => Some(60),
        _ => None,
    };
    page
}

fn described(problem: Option<Problem>) -> &'static str {
    if problem.is_some() {
        " aria-describedby=\"problem\""
    } else {
        ""
    }
}

fn name_and_password(name: &str, problem: Option<Problem>, focus: bool) -> String {
    let described = described(problem);
    let (on_name, on_password) = match (focus, problem) {
        (false, _) => ("", ""),
        (true, None) => (" autofocus", ""),
        (true, Some(_)) => ("", " autofocus"),
    };
    format!(
        "<label for=\"name\">Name</label>\
         <input id=\"name\" name=\"name\" value=\"{name}\" autocomplete=\"username\" \
         autocapitalize=\"none\" spellcheck=\"false\" maxlength=\"64\" required{described}{on_name}>\
         <label for=\"password\">Password</label>\
         <input id=\"password\" name=\"password\" type=\"password\" \
         autocomplete=\"current-password\" required{described}{on_password}>",
        name = esc(name),
    )
}

/// The button of the provider. It skips the check of the fields above it.
fn provider_button(settings: &Settings) -> String {
    settings
        .provider
        .as_ref()
        .map_or_else(String::new, |provider| {
            format!(
            "<div class=\"provider\"><button class=\"second\" name=\"with\" value=\"provider\" \
             formnovalidate>Continue with {}</button></div>",
            esc(&provider.name)
        )
        })
}

/// `query` is the validated query of the app's request.
pub(crate) fn sign_in(
    settings: &Settings,
    query: &str,
    until: i64,
    name: &str,
    problem: Option<Problem>,
) -> Page {
    let form = format!(
        "<form method=\"post\" action=\"/authorize?{query}\">\
         <input type=\"hidden\" name=\"until\" value=\"{until}\">{fields}\
         <p class=\"actions\"><button>Sign in</button></p>{provider}</form>",
        query = esc(query),
        fields = name_and_password(name, problem, true),
        provider = provider_button(settings),
    );
    form_page("Sign in", &settings.server_name, problem, &form)
}

pub(crate) fn connect(
    settings: &Settings,
    code: &str,
    name: &str,
    problem: Option<Problem>,
) -> Page {
    let form = format!(
        "<p class=\"quiet\">Go on only if you started this yourself a moment ago.</p>\
         <form method=\"post\" action=\"/connect\">\
         <label for=\"code\">Code from the terminal</label>\
         <input id=\"code\" name=\"code\" value=\"{code}\" autocomplete=\"off\" \
         autocapitalize=\"characters\" spellcheck=\"false\" maxlength=\"20\" required autofocus{described}>\
         {fields}<p class=\"actions\"><button>Go on</button></p>{provider}</form>",
        code = esc(code),
        described = described(problem),
        fields = name_and_password(name, problem, false),
        provider = provider_button(settings),
    );
    form_page("Connect a terminal", "Connect a terminal", problem, &form)
}

/// Asks in the browser that signed in. Somebody could have sent a link that
/// skips the first page.
pub(crate) fn confirm_terminal(ticket: &str, account: &str, code: &str) -> Page {
    let rest = format!(
        "<p>A computer asks to connect to the account <strong>{account}</strong>. \
         Its terminal shows this code:</p><p class=\"code\">{code}</p>\
         <p>Go on only if you started this yourself a moment ago.</p>\
         <form method=\"post\" action=\"/confirm\">\
         <input type=\"hidden\" name=\"ticket\" value=\"{ticket}\"><p class=\"actions\">\
         <button name=\"answer\" value=\"yes\">Connect</button>\
         <button class=\"second\" name=\"answer\" value=\"no\">Cancel</button></p></form>",
        account = esc(account),
        code = esc(code),
        ticket = esc(ticket),
    );
    form_page("Connect a terminal", "Connect a terminal", None, &rest)
}

pub(crate) fn invite(
    settings: &Settings,
    token: &str,
    name: &str,
    exists: bool,
    problem: Option<Problem>,
) -> Page {
    let (heading, button) = invite_words(exists);
    let form = format!(
        "<p class=\"quiet\">You are invited to {server}. This link works once.</p>\
         <form method=\"post\" action=\"/invite/{token}\"><label for=\"name\">Name</label>\
         <input id=\"name\" name=\"name\" value=\"{name}\" autocomplete=\"username\" readonly>\
         <label for=\"password\">Password, 12 characters or more</label>\
         <input id=\"password\" name=\"password\" type=\"password\" minlength=\"12\" \
         autocomplete=\"new-password\" required autofocus{described}>\
         <p class=\"actions\"><button>{button}</button></p>{provider}</form>\
         <p class=\"quiet after\">{next}</p>",
        server = esc(&settings.server_name),
        token = esc(token),
        name = esc(name),
        described = described(problem),
        provider = provider_button(settings),
        next = esc(&open_neutrafi(settings, "Then open")),
    );
    form_page(heading, heading, problem, &form)
}

fn invite_words(exists: bool) -> (&'static str, &'static str) {
    if exists {
        ("Change how you sign in", "Save password")
    } else {
        ("Create your account", "Create account")
    }
}

fn open_neutrafi(settings: &Settings, start: &str) -> String {
    let address = if settings.issuer.starts_with("https:") {
        &settings.host
    } else {
        &settings.issuer
    };
    format!("{start} Neutrafi: Settings › Sync › Use your own server…, and enter {address}.")
}

pub(crate) fn confirm_invite(settings: &Settings, ticket: &str, name: &str, exists: bool) -> Page {
    let (heading, _) = invite_words(exists);
    let rest = format!(
        "<p>From now on, the account <strong>{name}</strong> signs in with your {provider} \
         account.</p><form method=\"post\" action=\"/confirm\">\
         <input type=\"hidden\" name=\"ticket\" value=\"{ticket}\"><p class=\"actions\">\
         <button name=\"answer\" value=\"yes\">Go on</button>\
         <button class=\"second\" name=\"answer\" value=\"no\">Cancel</button></p></form>",
        name = esc(name),
        provider = esc(provider_name(settings)),
        ticket = esc(ticket),
    );
    form_page(heading, heading, None, &rest)
}

pub(crate) fn provider_name(settings: &Settings) -> &str {
    settings
        .provider
        .as_ref()
        .map_or("provider", |provider| &provider.name)
}

/// Leads on to the provider. A redirect would not do: browsers check it, and
/// all redirects of the provider after it, against `form-action`.
pub(crate) fn to_provider(settings: &Settings, address: String) -> Page {
    let provider = provider_name(settings);
    let body = format!(
        "<h1>Continue with {provider}</h1><p><a href=\"{address}\">Go to {provider}</a></p>",
        provider = esc(provider),
        address = esc(&address),
    );
    let mut page = Page::new(StatusCode::OK, &format!("Continue with {provider}"), body);
    page.go_to = Some(address);
    page
}

pub(crate) fn account_ready(settings: &Settings) -> Page {
    let next = open_neutrafi(settings, "Now open");
    Page::message(StatusCode::OK, "Your account is ready", &next)
}

pub(crate) fn signed_in() -> Page {
    Page::message(
        StatusCode::OK,
        "You're signed in",
        "You can close this tab and go back to Neutrafi.",
    )
}

pub(crate) fn not_signed_in() -> Page {
    let text = format!("Nothing changed. {TRY_AGAIN}");
    Page::message(StatusCode::OK, "You did not sign in", &text)
}

pub(crate) fn terminal_connected() -> Page {
    Page::message(
        StatusCode::OK,
        "The terminal is connected",
        "You can close this tab and go back to the terminal.",
    )
}

pub(crate) fn nothing_changed() -> Page {
    Page::message(StatusCode::OK, "Nothing changed", "You can close this tab.")
}

pub(crate) fn dead_invite() -> Page {
    Page::message(
        StatusCode::NOT_FOUND,
        "This link does not work any more",
        "Ask the owner of this server for a new one.",
    )
}

pub(crate) fn no_account(settings: &Settings) -> Page {
    let title = format!(
        "This {} account has no account here",
        provider_name(settings)
    );
    Page::message(
        StatusCode::FORBIDDEN,
        &title,
        "Ask the owner of this server for an invite.",
    )
}

pub(crate) fn identity_in_use(settings: &Settings) -> Page {
    let title = format!(
        "This {} account is already in use here",
        provider_name(settings)
    );
    Page::message(
        StatusCode::CONFLICT,
        &title,
        "Another account of this server signs in with it. Open the link again and choose a password.",
    )
}

pub(crate) fn too_many_computers(settings: &Settings) -> Page {
    let text = format!(
        "This account has {} computers, and this server allows no more. Sign out one that you do not use in Neutrafi: Settings › Sync.",
        settings.max_computers
    );
    Page::message(StatusCode::FORBIDDEN, "Too many computers", &text)
}

pub(crate) fn provider_failed(settings: &Settings) -> Page {
    let title = format!("{} did not confirm the sign-in", provider_name(settings));
    let text = format!("Nothing changed. {TRY_AGAIN}");
    Page::message(StatusCode::BAD_GATEWAY, &title, &text)
}

pub(crate) fn too_late() -> Page {
    Page::message(StatusCode::BAD_REQUEST, "This took too long", TRY_AGAIN)
}

pub(crate) fn busy() -> Page {
    let mut page = Page::message(
        StatusCode::SERVICE_UNAVAILABLE,
        "The server is busy",
        "Wait one minute, then try again.",
    );
    page.wait_seconds = Some(60);
    page
}

pub(crate) fn wrong_request() -> Page {
    Page::message(
        StatusCode::BAD_REQUEST,
        "This link is not complete",
        TRY_AGAIN,
    )
}

pub(crate) fn other_site() -> Page {
    Page::message(
        StatusCode::FORBIDDEN,
        "This form did not come from this server",
        "Open the address of this server yourself and try again.",
    )
}

pub(crate) fn not_found() -> Page {
    Page::message(
        StatusCode::NOT_FOUND,
        "There is nothing here",
        "This is a Neutrafi Sync server. Enter its address in Neutrafi: Settings › Sync.",
    )
}

pub(crate) fn server_problem() -> Page {
    Page::message(
        StatusCode::INTERNAL_SERVER_ERROR,
        "The server has a problem",
        "Try again later. The owner of this server finds the reason in its log.",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_from_outside_cannot_become_markup() {
        assert_eq!(
            esc("<a href=\"x\" title='&'>"),
            "&lt;a href=&quot;x&quot; title=&#39;&amp;&#39;&gt;"
        );
    }
}
