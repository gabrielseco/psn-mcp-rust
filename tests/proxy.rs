use laravel::Application;
use laravel::testing::MakesHttpRequests;
use serde_json::json;

const PROXY: [u8; 4] = [10, 0, 0, 1];

fn app() -> Application {
    psn_mcp::application()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("TRUSTED_PROXIES", "10.0.0.1")
        .with_env("DB_CONNECTION", "sqlite")
        .with_env("DATABASE_URL", "sqlite::memory:")
        .refresh_database()
        .create()
}

/// Registration allows 10 a minute per address, which shows whose address counted.
async fn register(app: &Application, peer: [u8; 4], forwarded: &str) -> u16 {
    app.post("/oauth/register")
        .with_ip(peer)
        .json(json!({ "redirect_uris": ["https://claude.ai/api/mcp/auth_callback"] }))
        .header("X-Forwarded-For", forwarded)
        .await
        .status()
        .as_u16()
}

#[laravel::test(app = app)]
async fn a_trusted_proxy_says_who_is_calling(app: Application) {
    for _ in 0..10 {
        assert_eq!(register(&app, PROXY, "203.0.113.1").await, 201);
    }

    assert_eq!(register(&app, PROXY, "203.0.113.1").await, 429);
    assert_eq!(register(&app, PROXY, "203.0.113.2").await, 201);
}

#[laravel::test(app = app)]
async fn nobody_else_can_claim_another_address(app: Application) {
    let stranger = [198, 51, 100, 7];
    for n in 0..10 {
        assert_eq!(
            register(&app, stranger, &format!("203.0.113.{n}")).await,
            201
        );
    }

    assert_eq!(register(&app, stranger, "203.0.113.99").await, 429);
}

/// The list in fly.toml, with the header as Fly builds it: the caller, then the
/// app's own address. Anything the caller wrote itself comes before both.
fn behind_fly() -> Application {
    let fly_toml = include_str!("../fly.toml");
    let trusted = fly_toml
        .lines()
        .find_map(|line| line.trim().strip_prefix("TRUSTED_PROXIES = "))
        .expect("fly.toml lists the proxies")
        .trim_matches('"');

    psn_mcp::application()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("TRUSTED_PROXIES", trusted)
        .with_env("DB_CONNECTION", "sqlite")
        .with_env("DATABASE_URL", "sqlite::memory:")
        .refresh_database()
        .create()
}

#[laravel::test(app = behind_fly)]
async fn counts_each_caller_behind_fly(app: Application) {
    let fly_proxy = [172, 19, 6, 129];
    let through_fly = |sent: &str| format!("{sent}, 66.241.125.25");

    // A different forged address each time doesn't buy more attempts.
    for n in 0..10 {
        let header = through_fly(&format!("192.0.2.{n}, 203.0.113.1"));
        assert_eq!(register(&app, fly_proxy, &header).await, 201);
    }
    let header = through_fly("192.0.2.99, 203.0.113.1");
    assert_eq!(register(&app, fly_proxy, &header).await, 429);

    // Someone else is unaffected.
    let header = through_fly("203.0.113.2");
    assert_eq!(register(&app, fly_proxy, &header).await, 201);
}
