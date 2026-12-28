mod mcp;
mod oauth;
mod proxy;
pub mod psn;
mod web;

use laravel::foundation::ApplicationBuilder;
use laravel::http::middleware::Throttle;
use laravel::prelude::*;

laravel::db::migrations!(fn migrations = "database/migrations");

/// The application, shared by the server binary and the tests.
pub fn application() -> ApplicationBuilder {
    Application::configure()
        .with_migrations(migrations())
        // Set by hand: the framework only finds sections by itself in a crate named `app`.
        .with_config(|config, env| {
            config.set(web::Site::from_env(env));
            config.set(proxy::Proxies::from_env(env));
        })
        .with_middleware(|middleware, config| {
            let proxies = &config.section::<proxy::Proxies>().trusted;
            middleware.trust_proxies(proxies);
        })
        .with_commands(|commands, _| {
            commands.add::<oauth::revoke::revoke_all>();
            commands.add::<psn::disconnect::disconnect_psn>();
        })
        .with_routing(|routing, _| {
            routing.health("/up");
            routing.api(api);
            routing.routes(oauth::metadata::routes);
            routing.routes(registration);
            routing.routes(authorization);
            routing.routes(playstation);
        })
}

fn registration(route: &mut Router) {
    route
        .post("/oauth/register", oauth::register::store)
        .middleware(Throttle::per_minute(10));
}

fn authorization(route: &mut Router) {
    route.get("/oauth/authorize", oauth::authorize::show);
    // Each of these asks Sony to sign someone in.
    route
        .post("/oauth/authorize", oauth::authorize::approve)
        .middleware(Throttle::per_minute(5));
    route
        .post("/oauth/token", oauth::token::issue)
        .middleware(Throttle::per_minute(30));
}

fn playstation(route: &mut Router) {
    route.get("/", web::home);
    route.get("/privacy", web::privacy);
    route
        .post("/psn/delete", psn::page::delete)
        .middleware(Throttle::per_minute(5));
    route.get("/psn", psn::page::show);
    route
        .post("/psn", psn::page::connect)
        .middleware(Throttle::per_minute(5));
}

fn api(route: &mut Router) {
    route
        .any("/mcp", mcp::handle)
        .middleware(oauth::guard::require_token);
}
