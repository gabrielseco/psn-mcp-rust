use laravel::Application;
use laravel::testing::{InteractsWithDatabase, MakesHttpRequests};
use serde_json::{Value, json};

fn app() -> Application {
    psn_mcp::application()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DB_CONNECTION", "sqlite")
        .with_env("DATABASE_URL", "sqlite::memory:")
        .refresh_database()
        .create()
}

#[laravel::test(app = app)]
async fn registers_a_client(app: Application) {
    app.post("/oauth/register")
        .json(json!({
            "client_name": "Claude",
            "redirect_uris": ["https://claude.ai/api/mcp/auth_callback"],
        }))
        .await
        .assert_status(201)
        .assert_json_path("client_name", "Claude")
        .assert_json_path("token_endpoint_auth_method", "none")
        .assert_json_path_where("client_id", |id: String| id.len() == 40);

    app.assert_database_has("oauth_clients", json!({ "name": "Claude" }))
        .await;
}

#[laravel::test(app = app)]
async fn allows_http_only_on_the_local_machine(app: Application) {
    for uri in [
        "http://localhost:3000/callback",
        "http://127.0.0.1/callback",
        "http://[::1]:8080/callback",
    ] {
        app.post("/oauth/register")
            .json(json!({ "redirect_uris": [uri] }))
            .await
            .assert_status(201);
    }
}

#[laravel::test(app = app)]
async fn rejects_unsafe_redirect_uris(app: Application) {
    let cases: [Value; 6] = [
        json!([]),
        json!(["http://example.com/callback"]),
        json!(["https://example.com/callback#fragment"]),
        json!(["https://user@example.com/callback"]),
        json!(["javascript:alert(1)"]),
        json!(["https://ok.example/callback", "not a url"]),
    ];
    for uris in cases {
        app.post("/oauth/register")
            .json(json!({ "redirect_uris": uris }))
            .await
            .assert_status(400)
            .assert_json_path("error", "invalid_redirect_uri");
    }

    app.assert_database_count("oauth_clients", 0).await;
}

#[laravel::test(app = app)]
async fn rejects_a_body_without_redirect_uris(app: Application) {
    app.post("/oauth/register")
        .json(json!({ "client_name": "Claude" }))
        .await
        .assert_status(400)
        .assert_json_path("error", "invalid_client_metadata");
}

#[laravel::test(app = app)]
async fn limits_how_often_one_address_can_register(app: Application) {
    let body = json!({ "redirect_uris": ["https://claude.ai/api/mcp/auth_callback"] });
    for _ in 0..10 {
        app.post("/oauth/register")
            .json(body.clone())
            .await
            .assert_status(201);
    }
    app.post("/oauth/register")
        .json(body)
        .await
        .assert_status(429);
}
