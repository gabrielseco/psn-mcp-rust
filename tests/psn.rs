use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use laravel::Application;
use laravel::http::Method;
use laravel::http::client::{self, Request};
use laravel::testing::{InteractsWithDatabase, MakesConsoleRequests, MakesHttpRequests};
use psn_mcp::psn::store;
use serde_json::{Value, json};

const NPSSO: &str = "abc123";
const CALLBACK: &str = "com.scee.psxandroid.scecompcall://redirect";

fn app() -> Application {
    psn_mcp::application()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env(
            "APP_KEY",
            "base64:MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=",
        )
        .with_env("DB_CONNECTION", "sqlite")
        .with_env("DATABASE_URL", "sqlite::memory:")
        .refresh_database()
        .create()
}

/// Sony's redirect: with a code if it liked the NPSSO.
fn redirect(query: &str) -> client::FakeResponse {
    client::response()
        .status(302)
        .header("location", &format!("{CALLBACK}?{query}"))
}

fn jwt(name: &str) -> String {
    let claims = URL_SAFE_NO_PAD.encode(r#"{"account_id":"42"}"#);
    format!("h.{claims}.{name}")
}

fn tokens(name: &str, expires_in: i64) -> Value {
    json!({
        // A JWT naming account 42, with the test's name as its signature.
        "access_token": jwt(name),
        "expires_in": expires_in,
        "refresh_token": format!("refresh-{name}"),
        "refresh_token_expires_in": 5_000_000,
    })
}

#[derive(laravel::db::FromRow)]
struct Row {
    value: String,
}

async fn connect(app: &Application, npsso: &str) -> bool {
    app.scope(|| async { store::connect(npsso).await })
        .await
        .unwrap()
        .is_ok()
}

async fn access_token(app: &Application) -> Option<String> {
    app.scope(|| async { store::access_token("42").await })
        .await
        .unwrap()
}

#[laravel::test(app = app)]
async fn connects_and_keeps_only_encrypted_tokens(app: Application) {
    let sony = client::fake()
        .with("*/oauth/authorize*", redirect("code=the-code"))
        .with("*/oauth/token", tokens("one", 3600))
        .prevent_stray_requests();

    assert!(connect(&app, NPSSO).await);

    sony.assert_sent(|r: &Request| r.has_header("cookie", "npsso=abc123"));
    sony.assert_sent(|r| r.method() == Method::POST && r.data()["code"] == "the-code");
    assert_eq!(
        access_token(&app).await.as_deref(),
        Some(jwt("one").as_str())
    );
    let row = app
        .scope(|| async {
            laravel::db::query!(
                "SELECT access_token || ' ' || refresh_token AS value FROM psn_tokens"
            )
            .select_one_as::<Row>()
            .await
        })
        .await
        .unwrap()
        .unwrap()
        .value;
    for secret in [jwt("one").as_str(), "refresh-one", NPSSO] {
        assert!(!row.contains(secret), "{secret} is readable");
    }
}

#[laravel::test(app = app)]
async fn a_refused_npsso_stores_nothing(app: Application) {
    let _sony = client::fake()
        .with("*/oauth/authorize*", redirect("error=login_required"))
        .prevent_stray_requests();

    assert!(!connect(&app, NPSSO).await);
    // Never sent: it would add a second cookie.
    assert!(!connect(&app, "abc; other=1").await);

    app.assert_database_count("psn_tokens", 0).await;
}

#[laravel::test(app = app)]
async fn refreshes_an_expired_access_token(app: Application) {
    let sony = client::fake()
        .with("*/oauth/authorize*", redirect("code=the-code"))
        .with(
            "*/oauth/token",
            client::sequence()
                .push(tokens("one", 0))
                .push(tokens("two", 3600)),
        )
        .prevent_stray_requests();
    connect(&app, NPSSO).await;

    assert_eq!(
        access_token(&app).await.as_deref(),
        Some(jwt("two").as_str())
    );
    assert_eq!(
        access_token(&app).await.as_deref(),
        Some(jwt("two").as_str())
    );

    sony.assert_sent(|r| r.data()["refresh_token"] == "refresh-one");
    sony.assert_sent_count(3);
}

#[laravel::test(app = app)]
async fn a_dead_refresh_token_asks_for_a_new_npsso(app: Application) {
    let _sony = client::fake()
        .with("*/oauth/authorize*", redirect("code=the-code"))
        .with(
            "*/oauth/token",
            client::sequence().push(tokens("one", 0)).push(
                client::response()
                    .status(400)
                    .json(json!({ "error": "invalid_grant" })),
            ),
        )
        .prevent_stray_requests();
    connect(&app, NPSSO).await;

    assert_eq!(access_token(&app).await, None);
}

#[laravel::test(app = app)]
async fn disconnecting_deletes_the_tokens(app: Application) {
    let _sony = client::fake()
        .with("*/oauth/authorize*", redirect("code=the-code"))
        .with("*/oauth/token", tokens("one", 3600))
        .prevent_stray_requests();
    connect(&app, NPSSO).await;

    app.command("psn:disconnect").await.assert_successful();

    app.assert_database_count("psn_tokens", 0).await;
    assert_eq!(access_token(&app).await, None);
}

#[laravel::test(app = app)]
async fn connects_by_pasting_what_sony_shows(app: Application) {
    let sony = client::fake()
        .with("*/oauth/authorize*", redirect("code=the-code"))
        .with("*/oauth/token", tokens("one", 3600))
        .prevent_stray_requests();
    app.get("/psn").await.assert_see("Reconnect PlayStation");

    app.post("/psn")
        .form([("npsso", r#" {"npsso":"abc123"} "#)])
        .await
        .assert_ok()
        .assert_see("is renewed");

    sony.assert_sent(|r: &Request| r.has_header("cookie", "npsso=abc123"));
    app.assert_database_count("psn_tokens", 1).await;
}

#[laravel::test(app = app)]
async fn says_why_an_npsso_was_refused(app: Application) {
    let _sony = client::fake()
        .with("*/oauth/authorize*", redirect("error=login_required"))
        .prevent_stray_requests();

    app.post("/psn")
        .form([("npsso", NPSSO)])
        .await
        .assert_status(422)
        .assert_see("accept that NPSSO");
}
