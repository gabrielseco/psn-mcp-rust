//! Swaps an authorization code or a refresh token for new tokens.

use laravel::axum::Form;
use laravel::axum::Json;
use laravel::axum::extract::rejection::FormRejection;
use laravel::axum::http::{StatusCode, header};
use laravel::axum::response::{IntoResponse, Response};
use laravel::db;
use serde::Deserialize;
use serde_json::{Value, json};

use super::grant;

#[derive(Deserialize)]
pub struct TokenRequest {
    grant_type: String,
    #[serde(default)]
    code: String,
    #[serde(default)]
    client_id: String,
    #[serde(default)]
    redirect_uri: String,
    #[serde(default)]
    code_verifier: String,
    #[serde(default)]
    refresh_token: String,
}

pub async fn issue(form: Result<Form<TokenRequest>, FormRejection>) -> laravel::Result<Response> {
    let Ok(Form(request)) = form else {
        return Ok(refuse("invalid_request"));
    };
    if !matches!(
        request.grant_type.as_str(),
        "authorization_code" | "refresh_token"
    ) {
        return Ok(refuse("unsupported_grant_type"));
    }

    // All or nothing. A failure leaves the old grant usable for a retry, and a
    // replay can't slip in between spending a token and storing its successor.
    let issued = db::transaction(async |_| spend_and_issue(&request).await).await?;
    let Some((access_token, refresh_token)) = issued else {
        return Ok(refuse("invalid_grant"));
    };

    Ok(respond(
        StatusCode::OK,
        json!({
            "access_token": access_token,
            "token_type": "Bearer",
            "expires_in": grant::ACCESS_TOKEN_LIFETIME,
            "refresh_token": refresh_token,
        }),
    ))
}

/// New access and refresh tokens, or `None` if the grant is no good. `None`
/// still commits, so a spent code stays spent and a revocation stays done.
async fn spend_and_issue(request: &TokenRequest) -> laravel::Result<Option<(String, String)>> {
    let account = if request.grant_type == "authorization_code" {
        code_account(request).await?
    } else {
        grant::redeem_refresh_token(&request.refresh_token, &request.client_id).await?
    };
    let Some(account) = account else {
        return Ok(None);
    };

    grant::purge_expired().await?;

    // Both checks tie the grant to this client ID.
    let access_token = grant::create_access_token(&request.client_id, &account).await?;
    let refresh_token = grant::create_refresh_token(&request.client_id, &account).await?;

    Ok(Some((access_token, refresh_token)))
}

/// Whose data the code grants, if the request matches it.
async fn code_account(request: &TokenRequest) -> laravel::Result<Option<String>> {
    // The code is used up here, so a wrong guess can't be followed by another.
    let Some(code) = grant::redeem_code(&request.code).await? else {
        return Ok(None);
    };
    let matches = code.client_id == request.client_id
        && code.redirect_uri == request.redirect_uri
        && grant::verifies(&code.code_challenge, &request.code_verifier);

    Ok(matches.then_some(code.account_id))
}

fn refuse(error: &str) -> Response {
    respond(StatusCode::BAD_REQUEST, json!({ "error": error }))
}

fn respond(status: StatusCode, body: Value) -> Response {
    (status, [(header::CACHE_CONTROL, "no-store")], Json(body)).into_response()
}
