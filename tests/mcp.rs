use laravel::Application;
use laravel::testing::MakesHttpRequests;
use serde_json::json;

const METADATA: &str = "http://localhost/.well-known/oauth-protected-resource/api/mcp";

fn app() -> Application {
    psn_mcp::application()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("APP_URL", "http://localhost")
        .with_env("DB_CONNECTION", "sqlite")
        .with_env("DATABASE_URL", "sqlite::memory:")
        .refresh_database()
        .create()
}

#[laravel::test(app = app)]
async fn refuses_a_call_without_a_token(app: Application) {
    app.post("/api/mcp")
        .json(json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }))
        .await
        .assert_status(401)
        .assert_header(
            "WWW-Authenticate",
            &format!(r#"Bearer resource_metadata="{METADATA}""#),
        );
}

#[laravel::test(app = app)]
async fn refuses_an_unknown_token(app: Application) {
    app.post("/api/mcp")
        .token("not-a-real-token")
        .json(json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }))
        .await
        .assert_status(401)
        .assert_header(
            "WWW-Authenticate",
            &format!(r#"Bearer error="invalid_token", resource_metadata="{METADATA}""#),
        );
}

#[laravel::test(app = app)]
async fn publishes_resource_metadata(app: Application) {
    for path in [
        "/.well-known/oauth-protected-resource",
        "/.well-known/oauth-protected-resource/api/mcp",
    ] {
        app.get(path)
            .await
            .assert_ok()
            .assert_json_path("resource", "http://localhost/api/mcp")
            .assert_json_path("authorization_servers", ["http://localhost"]);
    }
}

#[laravel::test(app = app)]
async fn publishes_authorization_server_metadata(app: Application) {
    app.get("/.well-known/oauth-authorization-server")
        .await
        .assert_ok()
        .assert_json_path("issuer", "http://localhost")
        .assert_json_path("registration_endpoint", "http://localhost/oauth/register")
        .assert_json_path("code_challenge_methods_supported", ["S256"]);
}

#[laravel::test(app = app)]
async fn reports_that_it_is_up(app: Application) {
    app.get("/up").await.assert_ok();
}
