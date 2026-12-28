//! Sony's login: an NPSSO cookie buys a code, the code buys tokens.
//! There is no public API, so this does what the PlayStation Android app does.

use laravel::http::client::{self, Client, reqwest};
use serde::Deserialize;
use url::Url;

const AUTH_BASE: &str = "https://ca.account.sony.com/api/authz/v3/oauth";
// Public constants baked into the app. They identify the app, not you.
const CLIENT_ID: &str = "09515159-7237-4370-9b40-3806e67c0891";
const CLIENT_SECRET: &str = "ucPjka5tntB2KqsP";
const REDIRECT_URI: &str = "com.scee.psxandroid.scecompcall://redirect";
const SCOPE: &str = "psn:mobile.v2.core psn:clientapp";

#[derive(Deserialize)]
pub struct Tokens {
    pub access_token: String,
    pub expires_in: i64,
    pub refresh_token: String,
    pub refresh_token_expires_in: i64,
}

pub fn looks_like_npsso(value: &str) -> bool {
    !value.is_empty() && value.len() <= 128 && value.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// `None` when Sony turns the NPSSO down, which means it is wrong or expired.
pub async fn login(npsso: &str) -> laravel::Result<Option<Tokens>> {
    // Anything else could add cookies or headers to the request below.
    if !looks_like_npsso(npsso) {
        return Ok(None);
    }

    // The code arrives in a redirect to the app, which must not be followed.
    let response = Client::new()
        .configure_transport(|t| t.redirect(reqwest::redirect::Policy::none()))
        .get(format!("{AUTH_BASE}/authorize"))
        .query([
            ("access_type", "offline"),
            ("client_id", CLIENT_ID),
            ("redirect_uri", REDIRECT_URI),
            ("response_type", "code"),
            ("scope", SCOPE),
        ])
        .header("Cookie", format!("npsso={npsso}"))
        .await?;

    if !response.redirect() {
        return Err(unexpected("authorize", response.status().as_u16()));
    }
    let code = response
        .header("location")
        .and_then(|location| Url::parse(location).ok())
        .and_then(|url| {
            url.query_pairs()
                .find(|(name, _)| name == "code")
                .map(|(_, code)| code.into_owned())
        });
    let Some(code) = code else {
        return Ok(None);
    };

    request_tokens(&[
        ("grant_type", "authorization_code"),
        ("code", &code),
        ("redirect_uri", REDIRECT_URI),
        ("token_format", "jwt"),
    ])
    .await
}

/// `None` when the refresh token no longer works.
pub async fn refresh(refresh_token: &str) -> laravel::Result<Option<Tokens>> {
    request_tokens(&[
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh_token),
        ("scope", SCOPE),
        ("token_format", "jwt"),
    ])
    .await
}

async fn request_tokens(form: &[(&str, &str)]) -> laravel::Result<Option<Tokens>> {
    let response = client::post(format!("{AUTH_BASE}/token"))
        .basic_auth(CLIENT_ID, CLIENT_SECRET)
        .form(form.to_vec())
        .await?;

    if response.successful() {
        return Ok(Some(response.json()?));
    }
    // Only this means the grant is dead. Anything else may work next time.
    let body: serde_json::Value = response.json().unwrap_or_default();
    if body["error"] == "invalid_grant" {
        return Ok(None);
    }

    Err(unexpected("token", response.status().as_u16()))
}

fn unexpected(endpoint: &str, status: u16) -> laravel::Error {
    std::io::Error::other(format!("Sony's {endpoint} endpoint answered {status}")).into()
}
