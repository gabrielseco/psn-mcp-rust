//! OAuth for the MCP endpoint.

pub mod authorize;
pub mod client;
pub mod grant;
pub mod guard;
pub mod metadata;
pub mod register;
pub mod revoke;
pub mod token;

const MCP_PATH: &str = "/api/mcp";
const RESOURCE_METADATA_PATH: &str = "/.well-known/oauth-protected-resource";

fn app_url(path: &str) -> String {
    format!("{}{path}", laravel::config().app.url)
}
