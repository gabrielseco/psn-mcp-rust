//! Registered clients: the rule for their redirect URIs, and storage.

use laravel::db;
use url::{Host, Url};

const MAX_URI_LENGTH: usize = 500;
/// Clients nobody has approved. Anyone can create these, so they're capped.
const MAX_UNAPPROVED: i64 = 5000;
/// The only web addresses an approval may go to, besides your own machine. Whole
/// addresses, not hosts: these sites have other pages that strangers control.
const APP_CALLBACKS: [&str; 3] = [
    "https://claude.ai/api/mcp/auth_callback",
    "https://claude.com/api/mcp/auth_callback",
    "https://chatgpt.com/connector_platform_oauth_redirect",
];

pub struct Client {
    pub name: Option<String>,
    pub redirect_uris: Vec<String>,
}

pub async fn find(id: &str) -> laravel::Result<Option<Client>> {
    let row = db::query!("SELECT name, redirect_uris FROM oauth_clients WHERE id = {id}")
        .select_one()
        .await?;

    let Some(row) = row else { return Ok(None) };
    let stored_uris: String = row.try_get("redirect_uris")?;

    Ok(Some(Client {
        name: row.try_get("name")?,
        redirect_uris: serde_json::from_str(&stored_uris)?,
    }))
}

/// Save a new client and return its ID. Check the URIs with `allows_redirect` first.
pub async fn create(name: Option<&str>, redirect_uris: &[String]) -> laravel::Result<String> {
    make_room().await?;

    let id = laravel::str::random(40);
    let stored_uris = serde_json::to_string(redirect_uris).expect("strings serialize");
    let now = laravel::time::Timestamp::now();
    db::query!(
        "INSERT INTO oauth_clients (id, name, redirect_uris, created_at, updated_at) \
         VALUES ({id}, {name}, {stored_uris}, {now}, {now})"
    )
    .insert()
    .await?;

    Ok(id)
}

/// Drop the oldest unapproved clients. Refusing new ones instead would let anyone
/// who fills the table stop the owner from ever connecting another.
async fn make_room() -> laravel::Result<()> {
    let keep = MAX_UNAPPROVED - 1;
    db::query!(
        "DELETE FROM oauth_clients WHERE approved_at IS NULL AND id NOT IN \
         (SELECT id FROM oauth_clients WHERE approved_at IS NULL \
          ORDER BY created_at DESC LIMIT {keep})"
    )
    .delete()
    .await?;

    Ok(())
}

/// Remember that the owner let this client in, so it is never dropped.
pub async fn mark_approved(id: &str) -> laravel::Result<()> {
    let now = laravel::time::Timestamp::now().as_second();
    db::query!("UPDATE oauth_clients SET approved_at = {now} WHERE id = {id}")
        .update()
        .await?;

    Ok(())
}

/// Where a code may be sent: a known app, or the user's own machine.
pub fn allows_redirect(uri: &str) -> bool {
    // Plain ASCII only: lookalike letters and direction marks could make the
    // consent page show one address and mean another.
    if uri.len() > MAX_URI_LENGTH || !uri.bytes().all(|b| b.is_ascii_graphic()) {
        return false;
    }
    let Ok(url) = Url::parse(uri) else {
        return false;
    };
    if url.fragment().is_some() || !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    match url.scheme() {
        "https" => APP_CALLBACKS.contains(&url.as_str()),
        "http" => match url.host() {
            Some(Host::Domain(domain)) => domain == "localhost",
            Some(Host::Ipv4(ip)) => ip.is_loopback(),
            Some(Host::Ipv6(ip)) => ip.is_loopback(),
            None => false,
        },
        _ => false,
    }
}
