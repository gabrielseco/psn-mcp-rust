//! The discovery documents clients read before they have a token.

use laravel::axum::Json;
use laravel::prelude::Router;
use serde_json::{Value, json};

use super::{MCP_PATH, RESOURCE_METADATA_PATH, app_url};

/// The public discovery routes. Clients read these before they have a token.
pub fn routes(route: &mut Router) {
    // RFC 9728 puts the resource's path after the well-known prefix. Some clients
    // only try the root, so serve both.
    route.get(RESOURCE_METADATA_PATH, resource_metadata);
    route.get(
        "/.well-known/oauth-protected-resource/api/mcp",
        resource_metadata,
    );
    route.get("/.well-known/oauth-authorization-server", server_metadata);
}

/// What is protected, and which server issues tokens for it (RFC 9728).
async fn resource_metadata() -> Json<Value> {
    Json(json!({
        "resource": app_url(MCP_PATH),
        "authorization_servers": [app_url("")],
        "bearer_methods_supported": ["header"],
    }))
}

/// Where to register, authorize and get tokens (RFC 8414).
async fn server_metadata() -> Json<Value> {
    Json(json!({
        "issuer": app_url(""),
        "authorization_endpoint": app_url("/oauth/authorize"),
        "token_endpoint": app_url("/oauth/token"),
        "registration_endpoint": app_url("/oauth/register"),
        "response_types_supported": ["code"],
        "grant_types_supported": ["authorization_code", "refresh_token"],
        "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": ["none"],
    }))
}
