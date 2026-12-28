//! `psn-mcp oauth:revoke`: cut every client off, for when the password may have leaked.
//! Change the password as well, or whoever has it can simply connect again.

use laravel::console::{Console, command};

use super::grant;

/// Delete every code and token. Clients must be approved again.
#[command("oauth:revoke")]
pub async fn revoke_all(console: &mut Console) -> laravel::Result<()> {
    grant::revoke_all().await?;
    console.info("All clients are disconnected.");

    Ok(())
}
