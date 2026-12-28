use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use laravel::Application;
use laravel::http::client::{self, Request};
use laravel::testing::{
    InteractsWithDatabase, MakesConsoleRequests, MakesHttpRequests, TestResponse,
};
use serde_json::{Value, json};
use url::Url;

const REDIRECT: &str = "https://claude.ai/api/mcp/auth_callback";
// The worked example from RFC 7636, appendix B.
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
const CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";

fn app() -> Application {
    psn_mcp::application()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("APP_URL", "http://localhost")
        .with_env(
            "APP_KEY",
            "base64:MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=",
        )
        .with_env("DB_CONNECTION", "sqlite")
        .with_env("DATABASE_URL", "sqlite::memory:")
        .refresh_database()
        .create()
}

async fn register(app: &Application, name: &str) -> String {
    let body = app
        .post("/oauth/register")
        .json(json!({ "client_name": name, "redirect_uris": [REDIRECT] }))
        .await
        .json();
    body["client_id"].as_str().unwrap().to_owned()
}

fn request(client_id: &str) -> Value {
    json!({
        "client_id": client_id,
        "redirect_uri": REDIRECT,
        "response_type": "code",
        "code_challenge": CHALLENGE,
        "code_challenge_method": "S256",
        "state": "xyz",
    })
}

fn authorize_url(request: &Value) -> String {
    let mut url = Url::parse("http://localhost/oauth/authorize").unwrap();
    for (key, value) in request.as_object().unwrap() {
        url.query_pairs_mut()
            .append_pair(key, value.as_str().unwrap());
    }
    format!("{}?{}", url.path(), url.query().unwrap())
}

async fn approve(app: &Application, client_id: &str) -> TestResponse {
    let mut form = request(client_id);
    form["npsso"] = json!("user42");
    app.post("/oauth/authorize").form(form).await
}

fn param(response: &TestResponse, name: &str) -> Option<String> {
    let location = Url::parse(response.header("Location")?).unwrap();
    location
        .query_pairs()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.into_owned())
}

async fn new_code(app: &Application, client_id: &str) -> String {
    param(&approve(app, client_id).await, "code").expect("a code")
}

fn exchange_form(client_id: &str, code: &str) -> Value {
    json!({
        "grant_type": "authorization_code",
        "client_id": client_id,
        "redirect_uri": REDIRECT,
        "code": code,
        "code_verifier": VERIFIER,
    })
}

#[laravel::test(app = app)]
async fn owner_approves_and_the_client_gets_a_token(app: Application) {
    let _sony = fake_sony();
    let client_id = register(&app, "Claude").await;

    app.get(authorize_url(&request(&client_id)))
        .await
        .assert_ok()
        .assert_see("Claude")
        .assert_see(REDIRECT);

    let approved = approve(&app, &client_id).await;
    approved.assert_status(303);
    assert_eq!(param(&approved, "state").as_deref(), Some("xyz"));
    let code = param(&approved, "code").unwrap();

    app.post("/oauth/token")
        .form(exchange_form(&client_id, &code))
        .await
        .assert_ok()
        .assert_json_path("token_type", "Bearer")
        .assert_json_path("expires_in", 3600);

    app.assert_database_count("oauth_access_tokens", 1).await;
}

#[laravel::test(app = app)]
async fn never_redirects_to_an_unregistered_address(app: Application) {
    let client_id = register(&app, "Claude").await;
    let mut wrong_uri = request(&client_id);
    wrong_uri["redirect_uri"] = json!("https://evil.example/callback");

    for bad in [wrong_uri, request("no-such-client")] {
        let response = app.get(authorize_url(&bad)).await;
        response.assert_status(400);
        assert_eq!(response.header("Location"), None);
    }
}

#[laravel::test(app = app)]
async fn requires_pkce_with_sha_256(app: Application) {
    let client_id = register(&app, "Claude").await;
    let mut plain = request(&client_id);
    plain["code_challenge_method"] = json!("plain");

    let response = app.get(authorize_url(&plain)).await;

    response.assert_status(303);
    assert_eq!(
        param(&response, "error").as_deref(),
        Some("invalid_request")
    );
}

#[laravel::test(app = app)]
async fn escapes_the_client_name(app: Application) {
    let client_id = register(&app, "<script>alert(1)</script>").await;

    let page = app.get(authorize_url(&request(&client_id))).await.text();

    assert!(!page.contains("<script>"));
    assert!(page.contains("&lt;script&gt;"));
}

#[laravel::test(app = app)]
async fn a_code_works_only_once(app: Application) {
    let _sony = fake_sony();
    let client_id = register(&app, "Claude").await;
    let form = exchange_form(&client_id, &new_code(&app, &client_id).await);

    app.post("/oauth/token")
        .form(form.clone())
        .await
        .assert_ok();
    app.post("/oauth/token")
        .form(form)
        .await
        .assert_status(400)
        .assert_json_path("error", "invalid_grant");
}

#[laravel::test(app = app)]
async fn a_token_request_must_match_the_code(app: Application) {
    let _sony = fake_sony();
    let client_id = register(&app, "Claude").await;

    for (field, value) in [
        ("code_verifier", "a".repeat(43)),
        ("client_id", "someone-else".to_owned()),
        ("redirect_uri", "https://evil.example/callback".to_owned()),
    ] {
        let mut form = exchange_form(&client_id, &new_code(&app, &client_id).await);
        form[field] = json!(value);

        app.post("/oauth/token")
            .form(form)
            .await
            .assert_status(400)
            .assert_json_path("error", "invalid_grant");
    }

    app.assert_database_count("oauth_access_tokens", 0).await;
}

async fn tokens(app: &Application, client_id: &str) -> Value {
    let code = new_code(app, client_id).await;
    app.post("/oauth/token")
        .form(exchange_form(client_id, &code))
        .await
        .json()
}

async fn call_tool(app: &Application, access_token: &Value, name: &str) -> TestResponse {
    call_tool_with(app, access_token, name, json!({})).await
}

async fn call_tool_with(
    app: &Application,
    access_token: &Value,
    name: &str,
    arguments: Value,
) -> TestResponse {
    app.post("/api/mcp")
        .token(access_token.as_str().unwrap())
        .json(json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": name, "arguments": arguments },
        }))
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", "2025-06-18")
        .await
}

async fn call_ping(app: &Application, access_token: &Value) -> TestResponse {
    call_tool(app, access_token, "ping").await
}

fn refresh_form(client_id: &str, refresh_token: &Value) -> Value {
    json!({
        "grant_type": "refresh_token",
        "client_id": client_id,
        "refresh_token": refresh_token,
    })
}

/// What a client does, starting with nothing but the server's MCP address.
#[laravel::test(app = app)]
async fn from_first_401_to_ping_and_refresh(app: Application) {
    let _sony = fake_sony();
    let refused = app.post("/api/mcp").json(json!({})).await;
    refused.assert_status(401);
    let challenge = refused.header("WWW-Authenticate").unwrap();
    let resource_url = challenge.split('"').nth(1).unwrap();

    let path = |url: &Value| Url::parse(url.as_str().unwrap()).unwrap().path().to_owned();
    let resource = app.get(path(&json!(resource_url))).await.json();
    assert_eq!(resource["authorization_servers"][0], "http://localhost");
    let server = app
        .get("/.well-known/oauth-authorization-server")
        .await
        .json();

    let registered = app
        .post(path(&server["registration_endpoint"]))
        .json(json!({ "redirect_uris": [REDIRECT] }))
        .await
        .json();
    let client_id = registered["client_id"].as_str().unwrap();

    let first = tokens(&app, client_id).await;
    call_ping(&app, &first["access_token"])
        .await
        .assert_ok()
        .assert_see("pong");

    let second = app
        .post(path(&server["token_endpoint"]))
        .form(refresh_form(client_id, &first["refresh_token"]))
        .await
        .json();
    assert_ne!(second["refresh_token"], first["refresh_token"]);
    call_ping(&app, &second["access_token"]).await.assert_ok();
}

#[laravel::test(app = app)]
async fn an_expired_access_token_is_refused(app: Application) {
    let _sony = fake_sony();
    let client_id = register(&app, "Claude").await;
    let issued = tokens(&app, &client_id).await;

    app.scope(|| async {
        laravel::db::query!("UPDATE oauth_access_tokens SET expires_at = 0")
            .update()
            .await
    })
    .await
    .unwrap();

    call_ping(&app, &issued["access_token"])
        .await
        .assert_status(401)
        .assert_header_contains("WWW-Authenticate", "invalid_token");
}

#[laravel::test(app = app)]
async fn a_reused_refresh_token_revokes_everything(app: Application) {
    let _sony = fake_sony();
    let client_id = register(&app, "Claude").await;
    let first = tokens(&app, &client_id).await;
    let form = refresh_form(&client_id, &first["refresh_token"]);
    let second = app.post("/oauth/token").form(form.clone()).await.json();

    app.post("/oauth/token")
        .form(form)
        .await
        .assert_status(400)
        .assert_json_path("error", "invalid_grant");

    call_ping(&app, &second["access_token"])
        .await
        .assert_status(401);
    app.assert_database_empty("oauth_refresh_tokens").await;
}

#[laravel::test(app = app)]
async fn another_client_cannot_use_a_refresh_token(app: Application) {
    let _sony = fake_sony();
    let client_id = register(&app, "Claude").await;
    let first = tokens(&app, &client_id).await;

    app.post("/oauth/token")
        .form(refresh_form("someone-else", &first["refresh_token"]))
        .await
        .assert_status(400);

    // The owner of the token is unaffected.
    app.post("/oauth/token")
        .form(refresh_form(&client_id, &first["refresh_token"]))
        .await
        .assert_ok();
}

#[laravel::test(app = app)]
async fn new_tokens_clear_out_expired_ones(app: Application) {
    let _sony = fake_sony();
    let client_id = register(&app, "Claude").await;
    tokens(&app, &client_id).await;
    app.scope(|| async {
        laravel::db::query!("UPDATE oauth_access_tokens SET expires_at = 0")
            .update()
            .await?;
        laravel::db::query!("UPDATE oauth_refresh_tokens SET expires_at = 0")
            .update()
            .await
    })
    .await
    .unwrap();

    tokens(&app, &client_id).await;

    app.assert_database_count("oauth_access_tokens", 1).await;
    app.assert_database_count("oauth_refresh_tokens", 1).await;
}

#[laravel::test(app = app)]
async fn registrations_are_capped_but_approved_clients_stay(app: Application) {
    let _sony = fake_sony();
    let approved = register(&app, "Claude").await;
    new_code(&app, &approved).await;

    // As many waiting for approval as there is room for.
    app.scope(|| async {
        laravel::db::query!(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 5000) \
             INSERT INTO oauth_clients (id, redirect_uris, created_at, updated_at) \
             SELECT 'old-' || i, '[]', '2000-01-01', '2000-01-01' FROM n"
        )
        .statement()
        .await
        .unwrap();
    })
    .await;

    register(&app, "Newcomer").await;

    // 5000 waiting for approval, plus the approved one.
    app.assert_database_count("oauth_clients", 5001).await;
    app.get(authorize_url(&request(&approved)))
        .await
        .assert_ok();
}

#[laravel::test(app = app)]
async fn refuses_addresses_that_can_pass_for_another(app: Application) {
    for uri in [
        "https://cl\u{430}ude.ai/api/mcp/auth_callback",
        "https://claude.ai/\u{202e}callback",
        "https://claude.ai/a b",
    ] {
        app.post("/oauth/register")
            .json(json!({ "redirect_uris": [uri] }))
            .await
            .assert_status(400);
    }
}

#[laravel::test(app = app)]
async fn the_consent_page_names_the_host(app: Application) {
    let client_id = register(&app, "Claude").await;

    app.get(authorize_url(&request(&client_id)))
        .await
        .assert_see("<strong class=\"host\">claude.ai</strong>");
}

#[laravel::test(app = app)]
async fn a_failed_refresh_can_be_retried(app: Application) {
    let _sony = fake_sony();
    let client_id = register(&app, "Claude").await;
    let first = tokens(&app, &client_id).await;
    let form = refresh_form(&client_id, &first["refresh_token"]);
    // Storing the new token fails, as it would on a full disk.
    app.scope(|| async {
        laravel::db::query!(
            "CREATE TRIGGER fail BEFORE INSERT ON oauth_refresh_tokens \
             BEGIN SELECT RAISE(ABORT, 'disk full'); END"
        )
        .statement()
        .await
    })
    .await
    .unwrap();

    app.post("/oauth/token")
        .form(form.clone())
        .await
        .assert_status(500);
    app.scope(|| async { laravel::db::query!("DROP TRIGGER fail").statement().await })
        .await
        .unwrap();

    app.post("/oauth/token").form(form).await.assert_ok();
}

#[laravel::test(app = app)]
async fn the_owner_can_disconnect_everyone(app: Application) {
    let _sony = fake_sony();
    let client_id = register(&app, "Claude").await;
    let issued = tokens(&app, &client_id).await;

    app.command("oauth:revoke").await.assert_successful();

    call_ping(&app, &issued["access_token"])
        .await
        .assert_status(401);
    app.post("/oauth/token")
        .form(refresh_form(&client_id, &issued["refresh_token"]))
        .await
        .assert_status(400);
}

async fn tokens_for(app: &Application, client_id: &str, npsso: &str) -> Value {
    let mut form = request(client_id);
    form["npsso"] = json!(npsso);
    let code = param(&app.post("/oauth/authorize").form(form).await, "code").expect("a code");
    app.post("/oauth/token")
        .form(exchange_form(client_id, &code))
        .await
        .json()
}

#[laravel::test(app = app)]
async fn each_user_only_ever_reads_as_themselves(app: Application) {
    let sony = fake_sony()
        .with("*/users/42/profiles", json!({ "onlineId": "first-user" }))
        .with("*/users/7/profiles", json!({ "onlineId": "second-user" }));
    // The same client registration, approved by two people.
    let client_id = register(&app, "Claude").await;
    let first = tokens_for(&app, &client_id, "user42").await;
    let second = tokens_for(&app, &client_id, "user7").await;
    app.assert_database_count("psn_tokens", 2).await;

    for (issued, mine, theirs) in [
        (&first, "first-user", "second-user"),
        (&second, "second-user", "first-user"),
    ] {
        call_tool(&app, &issued["access_token"], "psn_get_profile")
            .await
            .assert_see(mine)
            .assert_dont_see(theirs);
    }

    // Refreshing keeps the account.
    let renewed = app
        .post("/oauth/token")
        .form(refresh_form(&client_id, &second["refresh_token"]))
        .await
        .json();
    call_tool(&app, &renewed["access_token"], "psn_get_profile")
        .await
        .assert_see("second-user");

    // One user's stolen token being caught doesn't disconnect the other.
    app.post("/oauth/token")
        .form(refresh_form(&client_id, &second["refresh_token"]))
        .await
        .assert_status(400);
    call_tool(&app, &renewed["access_token"], "psn_get_profile")
        .await
        .assert_status(401);
    call_tool(&app, &first["access_token"], "psn_get_profile")
        .await
        .assert_see("first-user");

    sony.assert_sent(|r| r.url().ends_with("/users/7/profiles"));
}

#[laravel::test(app = app)]
async fn a_refused_npsso_approves_nothing(app: Application) {
    let _sony = client::fake()
        .with(
            "*/oauth/authorize*",
            client::response().status(302).header(
                "location",
                "com.scee.psxandroid.scecompcall://redirect?error=login_required",
            ),
        )
        .prevent_stray_requests();
    let client_id = register(&app, "Claude").await;

    approve(&app, &client_id)
        .await
        .assert_status(422)
        .assert_see("accept that NPSSO");

    app.assert_database_count("oauth_codes", 0).await;
}

/// A Sony where the NPSSO `user<N>` belongs to account N.
fn fake_sony() -> client::HttpFake {
    client::fake()
        .with("*/oauth/authorize*", |request: &Request| {
            let account = (1..100)
                .find(|n| request.has_header("cookie", &format!("npsso=user{n}")))
                .expect("a test NPSSO");
            client::response().status(302).header(
                "location",
                &format!("com.scee.psxandroid.scecompcall://redirect?code={account}"),
            )
        })
        .with("*/oauth/token", |request: &Request| {
            let account = request.data()["code"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            let claims = URL_SAFE_NO_PAD.encode(json!({ "account_id": account }).to_string());
            client::response().json(json!({
                "access_token": format!("h.{claims}.s"), "expires_in": 3600,
                "refresh_token": "r", "refresh_token_expires_in": 5_000_000,
            }))
        })
        .prevent_stray_requests()
}

#[laravel::test(app = app)]
async fn the_game_and_trophy_tools_ask_sony_the_right_things(app: Application) {
    let sony = fake_sony().with("*m.np.playstation.com/*", json!({ "found": true }));
    let client_id = register(&app, "Claude").await;
    let issued = tokens(&app, &client_id).await;
    let token = &issued["access_token"];
    app.post("/psn")
        .form([("npsso", "user42")])
        .await
        .assert_ok();

    let game =
        json!({ "npCommunicationId": "NPWR1_00", "npServiceName": "trophy2", "limit": 9000 });
    for (tool, arguments, address) in [
        (
            "psn_get_played_games",
            json!({}),
            "/gamelist/v2/users/42/titles?",
        ),
        (
            "psn_get_trophy_summary",
            json!({}),
            "/trophy/v1/users/42/trophySummary",
        ),
        (
            "psn_get_trophy_titles",
            json!({ "offset": 5 }),
            "/users/42/trophyTitles?limit=50&offset=5",
        ),
        (
            "psn_get_title_trophies",
            game.clone(),
            "/v1/npCommunicationIds/NPWR1_00/trophyGroups/all/trophies?npServiceName=trophy2&limit=500",
        ),
        (
            "psn_get_earned_trophies",
            game,
            "/users/42/npCommunicationIds/NPWR1_00/trophyGroups/all/",
        ),
    ] {
        call_tool_with(&app, token, tool, arguments)
            .await
            .assert_ok()
            .assert_see("found");
        sony.assert_sent(|r| r.url().contains(address));
    }

    // Would otherwise reach a different address.
    let sneaky = json!({ "npCommunicationId": "../users", "npServiceName": "trophy" });
    call_tool_with(&app, token, "psn_get_title_trophies", sneaky)
        .await
        .assert_see("not a valid");
}

#[laravel::test(app = app)]
async fn the_social_tools_search_list_and_check_presence(app: Application) {
    let sony = fake_sony()
        .with(
            "*/universalSearch",
            json!({ "domainResponses": [{ "results": [
                { "socialMetadata": { "onlineId": "found-player", "accountId": "7" } }
            ] }] }),
        )
        .with(
            "*/users/42/friends*",
            json!({ "friends": ["7", "8"], "totalItemCount": 2 }),
        )
        .with("*/users/7/profiles", json!({ "onlineId": "best-friend" }))
        .with("*/users/8/profiles", 403)
        .with(
            "*/basicPresences*",
            json!({ "availability": "unavailable" }),
        );
    let client_id = register(&app, "Claude").await;
    let issued = tokens(&app, &client_id).await;
    let token = &issued["access_token"];
    app.post("/psn")
        .form([("npsso", "user42")])
        .await
        .assert_ok();

    call_tool_with(
        &app,
        token,
        "psn_search_players",
        json!({ "query": "found" }),
    )
    .await
    .assert_see("found-player");
    // A friend whose profile is private stays in the list.
    call_tool(&app, token, "psn_get_friends")
        .await
        .assert_see("best-friend")
        .assert_see(r#"\"accountId\":\"8\""#);
    call_tool(&app, token, "psn_get_presence")
        .await
        .assert_see("unavailable");
    call_tool_with(&app, token, "psn_get_presence", json!({ "accountId": "7" })).await;
    sony.assert_sent(|r| r.url().contains("/users/42/basicPresences?type=primary"));
    sony.assert_sent(|r| r.url().contains("/users/7/basicPresences"));

    call_tool_with(
        &app,
        token,
        "psn_get_presence",
        json!({ "accountId": "7/../42" }),
    )
    .await
    .assert_see("is a number");
}

#[laravel::test(app = app)]
async fn only_known_apps_can_ask_for_access(app: Application) {
    for (uri, status) in [
        ("https://claude.ai/api/mcp/auth_callback", 201),
        ("http://127.0.0.1:5000/callback", 201),
        ("https://chatgpt.com/connector_platform_oauth_redirect", 201),
        // Same trusted site, someone else's page.
        ("https://chatgpt.com/aip/g-abc/oauth/callback", 400),
        ("https://claude.ai/api/mcp/auth_callback?next=x", 400),
        ("https://evil.example/callback", 400),
        ("https://claude.ai.evil.example/callback", 400),
    ] {
        app.post("/oauth/register")
            .json(json!({ "redirect_uris": [uri] }))
            .await
            .assert_status(status);
    }
}

#[laravel::test(app = app)]
async fn deleting_an_account_leaves_the_others(app: Application) {
    let _sony = fake_sony();
    let client_id = register(&app, "Claude").await;
    let first = tokens_for(&app, &client_id, "user42").await;
    let second = tokens_for(&app, &client_id, "user7").await;

    app.post("/psn/delete")
        .form([("npsso", "user7")])
        .await
        .assert_ok()
        .assert_see("is gone");

    app.assert_database_count("psn_tokens", 1).await;
    app.assert_database_count("oauth_access_tokens", 1).await;
    app.assert_database_count("oauth_refresh_tokens", 1).await;
    call_ping(&app, &second["access_token"])
        .await
        .assert_status(401);
    call_ping(&app, &first["access_token"]).await.assert_ok();
}

#[laravel::test(app = app)]
async fn a_full_server_takes_no_new_accounts(app: Application) {
    let _sony = fake_sony();
    app.scope(|| async {
        for n in 1000..1100 {
            let account = n.to_string();
            laravel::db::query!(
                "INSERT INTO psn_tokens (account_id, access_token, access_expires_at, \
                 refresh_token, refresh_expires_at) VALUES ({account}, 'x', 0, 'x', 9999999999)"
            )
            .insert()
            .await
            .unwrap();
        }
    })
    .await;
    let client_id = register(&app, "Claude").await;

    approve(&app, &client_id)
        .await
        .assert_status(503)
        .assert_see("new accounts");
}

#[laravel::test(app = app)]
async fn tool_calls_are_limited_per_account(app: Application) {
    let _sony = fake_sony().with("*/users/*/profiles", json!({ "onlineId": "someone" }));
    let client_id = register(&app, "Claude").await;
    let first = tokens_for(&app, &client_id, "user42").await;
    let second = tokens_for(&app, &client_id, "user7").await;

    for _ in 0..60 {
        call_tool(&app, &first["access_token"], "psn_get_profile").await;
    }

    call_tool(&app, &first["access_token"], "psn_get_profile")
        .await
        .assert_see("Too many requests");
    call_tool(&app, &second["access_token"], "psn_get_profile")
        .await
        .assert_see("someone");
}

#[laravel::test(app = app)]
async fn the_public_pages_say_what_this_is(app: Application) {
    app.get("/")
        .await
        .assert_ok()
        .assert_see("http://localhost/api/mcp")
        .assert_see("not affiliated with Sony");
    app.get("/privacy")
        .await
        .assert_ok()
        .assert_see("could use");
}

#[laravel::test(app = app)]
async fn every_tool_says_it_only_reads(app: Application) {
    let _sony = fake_sony();
    let client_id = register(&app, "Claude").await;
    let issued = tokens(&app, &client_id).await;

    let listed = app
        .post("/api/mcp")
        .token(issued["access_token"].as_str().unwrap())
        .json(json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }))
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", "2025-06-18")
        .await
        .json();

    let tools = listed["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 11);
    for tool in tools {
        assert_eq!(tool["annotations"]["readOnlyHint"], true, "{tool}");
        assert!(tool["title"].is_string(), "{tool}");
    }
}

#[laravel::test(app = app)]
async fn nonsense_cannot_use_up_the_sign_ins(app: Application) {
    let _sony = fake_sony();
    app.scope(|| async {
        for _ in 0..100 {
            assert!(
                psn_mcp::psn::store::connect("not an npsso")
                    .await
                    .unwrap()
                    .is_err()
            );
        }
        assert!(
            psn_mcp::psn::store::connect("user42")
                .await
                .unwrap()
                .is_ok()
        );
        // Sign-ins used up: leaving still works.
        for _ in 0..59 {
            assert!(psn_mcp::psn::store::connect("user7").await.unwrap().is_ok());
        }
        assert!(
            psn_mcp::psn::store::connect("user7")
                .await
                .unwrap()
                .is_err()
        );
        assert!(psn_mcp::psn::store::delete("user42").await.unwrap().is_ok());
    })
    .await;
}

#[laravel::test(app = app)]
async fn expired_accounts_give_up_their_place(app: Application) {
    let _sony = fake_sony();
    app.scope(|| async {
        for n in 1000..1100 {
            let account = n.to_string();
            laravel::db::query!(
                "INSERT INTO psn_tokens (account_id, access_token, access_expires_at, \
                 refresh_token, refresh_expires_at) VALUES ({account}, 'x', 0, 'x', 0)"
            )
            .insert()
            .await
            .unwrap();
        }
        assert!(
            psn_mcp::psn::store::connect("user42")
                .await
                .unwrap()
                .is_ok()
        );
    })
    .await;

    app.assert_database_count("psn_tokens", 1).await;
}

#[laravel::test(app = app)]
async fn disconnecting_everyone_ends_app_access_too(app: Application) {
    let _sony = fake_sony();
    let client_id = register(&app, "Claude").await;
    let issued = tokens(&app, &client_id).await;

    app.command("psn:disconnect").await.assert_successful();

    call_ping(&app, &issued["access_token"])
        .await
        .assert_status(401);
}
