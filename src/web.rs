//! The pages people see: one layout, the home page and the privacy note.

use laravel::axum::http::{StatusCode, header};
use laravel::axum::response::{Html, IntoResponse, Response};
use laravel::config::Section;

const REPOSITORY: &str = "https://github.com/gabrielseco/psn-mcp-rust";

#[derive(Clone, Section)]
pub struct Site {
    /// Where people reach whoever runs this server.
    #[env("CONTACT")]
    pub contact: Option<String>,
}

const STYLE: &str = "
:root{color-scheme:light dark;--bg:#f4f5f7;--card:#fff;--ink:#16181d;--mute:#5c6370;
  --line:#dfe2e8;--accent:#0b57d0;--on-accent:#fff;--warn:#a1260d;--warn-bg:#fdece8}
@media(prefers-color-scheme:dark){:root{--bg:#101216;--card:#191c22;--ink:#e8eaee;
  --mute:#9aa1ad;--line:#2b303a;--accent:#8ab4f8;--on-accent:#0b1b33;--warn:#ffb4a4;
  --warn-bg:#3a1a14}}
*{box-sizing:border-box}
body{margin:0;background:var(--bg);color:var(--ink);font:16px/1.55 system-ui,sans-serif}
main{max-width:33rem;margin:0 auto;padding:2.5rem 1rem}
.card{background:var(--card);border:1px solid var(--line);border-radius:14px;padding:1.75rem}
h3{font-size:.95rem;margin:1.1rem 0 .3rem}h1{font-size:1.5rem;line-height:1.25;margin:0 0 .75rem}h2{font-size:1.05rem;margin:1.75rem 0 .5rem}
a{color:var(--accent)}code{word-break:break-all;font-size:.9em}
.host{display:block;font-size:1.35rem}.mute{color:var(--mute);font-size:.9rem}
ol{padding-left:1.25rem}li{margin:.35rem 0}
label{display:block;font-weight:600;margin:1.25rem 0 .35rem}
input[type=password]{width:100%;padding:.7rem .8rem;font:inherit;color:inherit;
  background:var(--bg);border:1px solid var(--line);border-radius:9px}
button{width:100%;margin-top:1.25rem;padding:.75rem;font:inherit;font-weight:600;border:0;
  border-radius:9px;background:var(--accent);color:var(--on-accent);cursor:pointer}
button.quiet{background:none;color:var(--warn);border:1px solid var(--line)}
input:focus-visible,button:focus-visible,a:focus-visible{outline:3px solid var(--accent);outline-offset:2px}
[role=alert]{background:var(--warn-bg);color:var(--warn);border-radius:9px;padding:.7rem .9rem}
footer{margin-top:1rem;text-align:center}";

/// A whole page around `body`, which must already be escaped.
pub fn page(status: StatusCode, title: &str, body: &str) -> Response {
    let html = format!(
        "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <meta name=\"description\" content=\"Ask Claude and other AI agents about your \
         PlayStation trophies, games and friends. An unofficial PSN MCP server.\">\
         <title>{title} · PSN MCP</title><style>{STYLE}</style></head>\
         <body><main><div class=\"card\">{body}</div>\
         <footer class=\"mute\"><a href=\"/\">Home</a> · <a href=\"/privacy\">Privacy</a> · \
         Unofficial, not affiliated with Sony</footer></main></body></html>"
    );
    let headers = [
        (header::CACHE_CONTROL, "no-store"),
        (header::REFERRER_POLICY, "no-referrer"),
        // No scripts, and nobody else's page may frame a form that takes an NPSSO.
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'",
        ),
    ];

    (status, headers, Html(html)).into_response()
}

pub fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

pub fn alert(message: Option<&str>) -> String {
    message
        .map(|message| format!("<p role=\"alert\">{message}</p>"))
        .unwrap_or_default()
}

/// How to get an NPSSO, and the field to paste it in.
pub const NPSSO_FIELD: &str = "<ol><li>Sign in at <a href=\"https://www.playstation.com\" \
     rel=\"noreferrer\" target=\"_blank\">playstation.com</a>.</li>\
     <li>Open <a href=\"https://ca.account.sony.com/api/v1/ssocookie\" rel=\"noreferrer\" \
     target=\"_blank\">your NPSSO page</a> and copy what it shows.</li>\
     <li>Paste it below.</li></ol>\
     <p class=\"mute\">An NPSSO works much like a password for your PlayStation account. \
     This server sends it to Sony once, does not store it, and keeps only the access \
     Sony gives back, encrypted. <a href=\"/privacy\">What that means</a>.</p>\
     <label for=\"npsso\">NPSSO</label>\
     <input type=\"password\" id=\"npsso\" name=\"npsso\" autocomplete=\"off\" required>";

pub async fn home() -> Response {
    let endpoint = escape(&format!("{}/api/mcp", laravel::config().app.url));
    page(
        StatusCode::OK,
        "PlayStation for AI agents",
        &format!(
            "<h1>Ask your AI about your PlayStation</h1>\
             <p>An MCP server for PlayStation Network. Claude and other agents can read your \
             profile, played games, trophies, friends and who is online. It only reads.</p>\
             <h2>Connect</h2><p>The server address:<br><code>{endpoint}</code></p>\
             <h3>Claude (web, desktop, mobile)</h3><ol>\
             <li>Open Settings, then Connectors, and choose Add custom connector.</li>\
             <li>Name it PSN and paste the server address.</li>\
             <li>Choose Connect, then paste your PlayStation NPSSO on the page that opens.</li></ol>\
             <h3>Claude Code</h3><p><code>claude mcp add --transport http psn {endpoint}</code>\
             <br>Then type <code>/mcp</code> and choose <code>psn</code> to sign in.</p>\
             <h3>Then ask</h3><p>\"Which games did I play last?\" or \"Who of my friends is \
             online?\"</p>\
             <h2>Good to know</h2><p>This is unofficial and not affiliated with Sony. It \
             uses the same private API as the PlayStation app, which can change or be \
             blocked at any time. <a href=\"/psn\">Reconnect or delete your account</a> · \
             <a href=\"{REPOSITORY}\">Source code</a></p>"
        ),
    )
}

pub async fn privacy() -> Response {
    let config = laravel::config();
    let contact = match &config.section::<Site>().contact {
        Some(contact) => escape(contact),
        None => format!("<a href=\"{REPOSITORY}/issues\">open an issue</a>"),
    };

    page(
        StatusCode::OK,
        "Privacy",
        &format!(
            "<h1>Privacy</h1>\
             <h2>Who runs this</h2><p>psn.rogal.app is run by gabrielseco, as a personal \
             project. A copy running elsewhere belongs to whoever set it up.</p>\
             <h2>Stored</h2><ul><li>Your PlayStation account number.</li>\
             <li>The access and refresh tokens Sony issues, encrypted.</li>\
             <li>Which apps you approved, with hashes of their tokens.</li></ul>\
             <h2>Not stored</h2><p>Your NPSSO, your password (never asked for) and what the \
             tools return. That data passes through to the app you approved.</p>\
             <p>The hosting provider, Fly.io, in Frankfurt, keeps ordinary server logs.</p>\
             <h2>The risk</h2><p>Whoever controls this server, or breaks into it, could use \
             the stored tokens to act in your PlayStation account. Connect only if you \
             accept that. You can run your own copy instead.</p>\
             <h2>Deleting</h2><p><a href=\"/psn\">Delete your account</a> to remove \
             everything above. That does not sign you out at Sony: change your PlayStation \
             password for that.</p>\
             <h2>Contact</h2><p>For questions about your data, {contact}.</p>"
        ),
    )
}
