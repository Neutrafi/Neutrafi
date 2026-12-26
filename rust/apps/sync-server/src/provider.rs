//! Sign-in with an OpenID provider: authorization code flow with PKCE, scope
//! `openid` only.

use anyhow::{bail, Context, Result};
use base64::prelude::{Engine, BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD};
use reqwest::{header, Client, Response, Url};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use std::time::Duration;
use tokio::sync::OnceCell;

use crate::accounts::Identity;
use crate::secret::{challenge, same};
use crate::settings::{is_safe, ProviderSettings};

/// Largest answer that is read from the provider.
const MAX_ANSWER_BYTES: usize = 256 * 1024;
/// How far the clocks of the two servers may differ.
const CLOCK_SECONDS: f64 = 60.0;
/// A token answers a sign-in of the last minutes, not an old one.
const MAX_AGE_SECONDS: f64 = 600.0;

pub(crate) struct Provider {
    settings: ProviderSettings,
    /// Where the provider sends the browser back to.
    redirect_uri: String,
    http: Client,
    /// Read at the first sign-in, so that this server starts without the
    /// provider. A provider that moves its endpoints needs a restart.
    endpoints: OnceCell<Endpoints>,
}

#[derive(Deserialize)]
struct Discovery {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
}

struct Endpoints {
    authorization: Url,
    token: Url,
}

#[derive(Deserialize)]
struct TokenAnswer {
    id_token: String,
}

#[derive(Deserialize)]
struct TokenError {
    error: String,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Audience {
    One(String),
    Many(Vec<String>),
}

#[derive(Deserialize)]
struct Claims {
    iss: String,
    sub: String,
    aud: Audience,
    azp: Option<String>,
    exp: f64,
    iat: f64,
    nonce: Option<String>,
}

impl Provider {
    pub(crate) fn new(settings: &ProviderSettings, own_address: &str) -> Result<Self> {
        let http = Client::builder()
            .timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Self {
            settings: settings.clone(),
            redirect_uri: format!("{own_address}/callback"),
            http,
            endpoints: OnceCell::new(),
        })
    }

    async fn endpoints(&self) -> Result<&Endpoints> {
        self.endpoints.get_or_try_init(|| self.discover()).await
    }

    async fn discover(&self) -> Result<Endpoints> {
        let issuer = &self.settings.issuer;
        let address = format!(
            "{}/.well-known/openid-configuration",
            issuer.trim_end_matches('/')
        );
        let answer = self.http.get(address).send().await?.error_for_status()?;
        let found: Discovery = read(answer).await.context("discovery document")?;
        if found.issuer != *issuer {
            bail!(
                "OIDC_ISSUER is {issuer}, but the provider there calls itself {}",
                found.issuer
            );
        }
        let endpoint = |address: &str| {
            let url = Url::parse(address).ok().filter(is_safe);
            url.context("The provider has an endpoint without https://")
        };
        Ok(Endpoints {
            authorization: endpoint(&found.authorization_endpoint)?,
            token: endpoint(&found.token_endpoint)?,
        })
    }

    /// The address at the provider where a person signs in.
    pub(crate) async fn address(&self, state: &str, nonce: &str, verifier: &str) -> Result<String> {
        let mut address = self.endpoints().await?.authorization.clone();
        address
            .query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("scope", "openid")
            .append_pair("client_id", &self.settings.client_id)
            .append_pair("redirect_uri", &self.redirect_uri)
            .append_pair("state", state)
            .append_pair("nonce", nonce)
            .append_pair("code_challenge", &challenge(verifier))
            .append_pair("code_challenge_method", "S256");
        Ok(address.into())
    }

    /// Exchanges the code for the identity of the person.
    pub(crate) async fn identity(
        &self,
        code: &str,
        verifier: &str,
        nonce: &str,
        now_ms: i64,
    ) -> Result<Identity> {
        let form = [
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", &self.redirect_uri),
            ("code_verifier", verifier),
        ];
        let answer = self
            .http
            .post(self.endpoints().await?.token.clone())
            .header(header::AUTHORIZATION, self.authorization()?)
            .header(header::ACCEPT, "application/json")
            .form(&form)
            .send()
            .await?;
        let status = answer.status();
        if !status.is_success() {
            // Only the error code of RFC 6749: other text could repeat secrets.
            let code = read::<TokenError>(answer).await.map(|error| error.error);
            let known = |code: &String| {
                code.len() < 64 && code.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
            };
            let code = code.ok().filter(known).unwrap_or_default();
            bail!("The provider refused the code: {status} {code}");
        }
        let token = read::<TokenAnswer>(answer)
            .await
            .context("token answer")?
            .id_token;
        let claims = claims(&token).context("ID token")?;
        claims.check(&self.settings, nonce, now_ms as f64 / 1000.0)
    }

    /// `client_secret_basic`, which every provider must offer by default. RFC
    /// 6749 section 2.3.1 wants both parts encoded as in a form.
    fn authorization(&self) -> Result<header::HeaderValue> {
        let encoded = |text: &str| -> String {
            let mut url = String::new();
            for byte in text.bytes() {
                if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'*') {
                    url.push(char::from(byte));
                } else {
                    url.push_str(&format!("%{byte:02X}"));
                }
            }
            url
        };
        let both = format!(
            "{}:{}",
            encoded(&self.settings.client_id),
            encoded(&self.settings.client_secret)
        );
        let mut value =
            header::HeaderValue::from_str(&format!("Basic {}", BASE64_STANDARD.encode(both)))?;
        value.set_sensitive(true);
        Ok(value)
    }
}

async fn read<T: DeserializeOwned>(mut answer: Response) -> Result<T> {
    let mut body = Vec::new();
    while let Some(chunk) = answer.chunk().await? {
        if body.len() + chunk.len() > MAX_ANSWER_BYTES {
            bail!("The provider's answer is too large");
        }
        body.extend_from_slice(&chunk);
    }
    // The error of serde_json could repeat a value, so it is left out.
    serde_json::from_slice(&body)
        .ok()
        .context("The provider's answer is not what OpenID Connect describes")
}

/// Reads the claims without checking the signature. OpenID Connect Core 3.1.3.7
/// point 6 allows this for a token that comes straight from the token endpoint:
/// the TLS connection already proves who sent it. `discover` makes sure that
/// the endpoint has TLS.
fn claims(token: &str) -> Result<Claims> {
    let mut parts = token.split('.');
    let (Some(_), Some(payload), Some(_), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        bail!("It does not have three parts");
    };
    let payload = BASE64_URL_SAFE_NO_PAD
        .decode(payload)
        .ok()
        .context("It is not base64url")?;
    serde_json::from_slice(&payload)
        .ok()
        .context("A claim is missing or has the wrong type")
}

impl Claims {
    fn check(self, settings: &ProviderSettings, nonce: &str, now: f64) -> Result<Identity> {
        let client_id = &settings.client_id;
        if self.iss != settings.issuer {
            bail!("It comes from another issuer");
        }
        let (listed, only) = match &self.aud {
            Audience::One(aud) => (aud == client_id, true),
            Audience::Many(auds) => (auds.contains(client_id), auds.len() == 1),
        };
        if !listed {
            bail!("It is for another client");
        }
        match &self.azp {
            Some(azp) if azp != client_id => bail!("It was issued to another client"),
            None if !only => bail!("It is for several clients and does not name ours in azp"),
            _ => {}
        }
        if self.exp <= now - CLOCK_SECONDS {
            bail!("It has expired. Is the clock of this server right?");
        }
        if self.iat > now + CLOCK_SECONDS || self.iat < now - MAX_AGE_SECONDS {
            bail!("It was not issued just now. Is the clock of this server right?");
        }
        if !self
            .nonce
            .is_some_and(|given| same(given.as_bytes(), nonce.as_bytes()))
        {
            bail!("It answers another sign-in");
        }
        if self.sub.is_empty() || self.sub.len() > 255 {
            bail!("The subject is empty or too long");
        }
        Ok(Identity {
            issuer: self.iss,
            subject: self.sub,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    const NOW: f64 = 1_800_000_000.0;

    fn check(change: Value) -> Result<Identity> {
        let mut claims = json!({
            "iss": "https://id.example.com", "sub": "42", "aud": "neutrafi",
            "exp": NOW + 300.0, "iat": NOW, "nonce": "n",
        });
        for (name, value) in change.as_object().expect("object") {
            claims[name] = value.clone();
        }
        let payload = BASE64_URL_SAFE_NO_PAD.encode(claims.to_string());
        let settings = ProviderSettings {
            issuer: "https://id.example.com".to_owned(),
            client_id: "neutrafi".to_owned(),
            client_secret: String::new(),
            name: String::new(),
        };
        super::claims(&format!("e30.{payload}.c2ln"))?.check(&settings, "n", NOW)
    }

    #[test]
    fn a_token_for_this_sign_in_gives_the_identity() {
        for change in [
            json!({}),
            json!({ "aud": ["neutrafi"] }),
            json!({ "aud": ["neutrafi", "project"], "azp": "neutrafi" }),
            json!({ "exp": NOW - 30.0, "iat": NOW + 30.0 }),
        ] {
            let identity = check(change.clone()).expect("accepted");
            assert_eq!(identity.subject, "42", "{change}");
        }
    }

    #[test]
    fn a_token_that_was_not_made_for_this_sign_in_is_refused() {
        for change in [
            json!({ "iss": "https://id.example.com/" }),
            json!({ "iss": "https://evil.example.com" }),
            json!({ "aud": "another" }),
            json!({ "aud": [] }),
            json!({ "aud": ["neutrafi", "another"] }),
            json!({ "aud": ["neutrafi", "another"], "azp": "another" }),
            json!({ "azp": "another" }),
            json!({ "exp": NOW - 61.0 }),
            json!({ "exp": null }),
            json!({ "iat": NOW - 601.0 }),
            json!({ "iat": NOW + 61.0 }),
            json!({ "nonce": "another" }),
            json!({ "nonce": null }),
            json!({ "sub": "" }),
            json!({ "sub": 42 }),
        ] {
            assert!(check(change.clone()).is_err(), "{change}");
        }
        for token in ["", "a.b", "e30.e30.c2ln", "a.b.c.d", "e30.!.c2ln"] {
            assert!(claims(token).is_err(), "{token}");
        }
    }
}
