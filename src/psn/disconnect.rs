//! `psn-mcp psn:disconnect`

use laravel::console::{Console, command};

use super::store;
use crate::oauth::grant;

/// Delete every stored PlayStation token.
#[command("psn:disconnect")]
pub async fn disconnect_psn(console: &mut Console) -> laravel::Result<()> {
    // App grants too, or they would come back to life on reconnecting.
    grant::revoke_all().await?;
    store::disconnect_all().await?;
    console.info("PlayStation account disconnected.");

    Ok(())
}
