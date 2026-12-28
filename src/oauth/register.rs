//! Dynamic client registration (RFC 7591): how claude.ai introduces itself.
//!
//! Anyone can call this. Registering grants nothing: a token still needs the
//! person to approve on the authorize page.

use super::client;
use laravel::axum::Json;
use laravel::axum::extract::rejection::JsonRejection;
use laravel::axum::http::{StatusCode, header};
use laravel::axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::json;

const MAX_REDIRECT_URIS: usize = 5;
const MAX_NAME_LENGTH: usize = 200;

#[derive(Deserialize)]
pub struct Registration {
    redirect_uris: Vec<String>,
    client_name: Option<String>,
}

pub async fn store(body: Result<Json<Registration>, JsonRejection>) -> laravel::Result<Response> {
    let Ok(Json(registration)) = body else {
        return Ok(refuse(
            "invalid_client_metadata",
            "Send a JSON object with a redirect_uris array.",
        ));
    };

    let uris = &registration.redirect_uris;
    if uris.is_empty()
        || uris.len() > MAX_REDIRECT_URIS
        || !uris.iter().all(|uri| client::allows_redirect(uri))
    {
        return Ok(refuse(
            "invalid_redirect_uri",
            "Use 1 to 5 redirect URIs: the Claude or ChatGPT connector callback, or http on localhost.",
        ));
    }

    let name = registration.client_name;
    if name
        .as_ref()
        .is_some_and(|name| name.len() > MAX_NAME_LENGTH)
    {
        return Ok(refuse(
            "invalid_client_metadata",
            "client_name is too long.",
        ));
    }

    let id = client::create(name.as_deref(), uris).await?;

    Ok((
        StatusCode::CREATED,
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({
            "client_id": id,
            "client_name": name,
            "redirect_uris": uris,
            // Public clients only: there is no secret, PKCE protects the code.
            "token_endpoint_auth_method": "none",
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
        })),
    )
        .into_response())
}

fn refuse(error: &str, description: &str) -> Response {
    (
        StatusCode::BAD_REQUEST,
        Json(json!({ "error": error, "error_description": description })),
    )
        .into_response()
}
