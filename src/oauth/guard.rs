//! The bearer token check on the MCP endpoint.

use laravel::axum::http::{HeaderValue, StatusCode, header};
use laravel::http::{Next, Request, Response, middleware};

use super::grant;
use super::{MCP_PATH, RESOURCE_METADATA_PATH, app_url};

/// The PlayStation account a request's token belongs to.
#[derive(Clone)]
pub struct Account(pub String);

/// Guard for the MCP endpoint. The 401 tells the client where to start the
/// OAuth flow.
#[middleware]
pub async fn require_token(mut request: Request, next: Next) -> laravel::Result<Response> {
    let authorization = request.headers().get(header::AUTHORIZATION);
    let token = authorization
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split_once(' '))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("Bearer"))
        .map(|(_, token)| token);
    if let Some(token) = token
        && let Some(account) = grant::access_token_account(token).await?
    {
        request.extensions_mut().insert(Account(account));
        return Ok(next.run(request).await);
    }

    let metadata = app_url(&format!("{RESOURCE_METADATA_PATH}{MCP_PATH}"));
    let error = if authorization.is_some() {
        r#"error="invalid_token", "#
    } else {
        ""
    };
    let challenge =
        HeaderValue::try_from(format!(r#"Bearer {error}resource_metadata="{metadata}""#))
            .expect("APP_URL is a valid header value");

    Ok(Response::new((
        StatusCode::UNAUTHORIZED,
        [(header::WWW_AUTHENTICATE, challenge)],
    )))
}
