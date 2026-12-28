//! Authorization codes, access and refresh tokens, and the PKCE check.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use laravel::db;
use laravel::time::Timestamp;
use sha2::{Digest, Sha256};

/// The client swaps the code right away, so it needn't live long.
const CODE_LIFETIME: i64 = 60;
pub const ACCESS_TOKEN_LIFETIME: i64 = 3600;
const REFRESH_TOKEN_LIFETIME: i64 = 30 * 24 * 3600;

/// What a code was issued for. The token request has to match it.
pub struct CodeGrant {
    pub client_id: String,
    /// Whose PlayStation data the client gets.
    pub account_id: String,
    pub redirect_uri: String,
    pub code_challenge: String,
}

/// SHA-256 as base64url, which is also how PKCE's S256 is defined.
fn hash(value: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(value.as_bytes()))
}

pub async fn create_code(grant: &CodeGrant) -> laravel::Result<String> {
    let code = laravel::str::random(48);
    let code_hash = hash(&code);
    let expires_at = Timestamp::now().as_second() + CODE_LIFETIME;
    let CodeGrant {
        client_id,
        account_id,
        redirect_uri,
        code_challenge,
    } = grant;
    db::query!(
        "INSERT INTO oauth_codes (code_hash, client_id, account_id, redirect_uri, code_challenge, expires_at) \
         VALUES ({code_hash}, {client_id}, {account_id}, {redirect_uri}, {code_challenge}, {expires_at})"
    )
    .insert()
    .await?;

    Ok(code)
}

/// Take a code out of storage. It works once, even for two requests at the same moment.
pub async fn redeem_code(code: &str) -> laravel::Result<Option<CodeGrant>> {
    let code_hash = hash(code);
    let row = db::query!(
        "DELETE FROM oauth_codes WHERE code_hash = {code_hash} \
         RETURNING client_id, account_id, redirect_uri, code_challenge, expires_at"
    )
    .delete_returning()
    .await?;

    let Some(row) = row else { return Ok(None) };
    let expires_at: i64 = row.try_get("expires_at")?;
    if expires_at <= Timestamp::now().as_second() {
        return Ok(None);
    }

    Ok(Some(CodeGrant {
        client_id: row.try_get("client_id")?,
        account_id: row.try_get("account_id")?,
        redirect_uri: row.try_get("redirect_uri")?,
        code_challenge: row.try_get("code_challenge")?,
    }))
}

/// Does `verifier` belong to the challenge the client sent when it started (RFC 7636)?
pub fn verifies(challenge: &str, verifier: &str) -> bool {
    let well_formed = (43..=128).contains(&verifier.len())
        && verifier
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b));

    well_formed && hash(verifier) == challenge
}

pub async fn create_access_token(client_id: &str, account_id: &str) -> laravel::Result<String> {
    let token = laravel::str::random(64);
    let token_hash = hash(&token);
    let expires_at = Timestamp::now().as_second() + ACCESS_TOKEN_LIFETIME;
    db::query!(
        "INSERT INTO oauth_access_tokens (token_hash, client_id, account_id, expires_at) \
         VALUES ({token_hash}, {client_id}, {account_id}, {expires_at})"
    )
    .insert()
    .await?;

    Ok(token)
}

/// Drop what can no longer be used, so the tables don't grow for ever.
pub async fn purge_expired() -> laravel::Result<()> {
    let now = Timestamp::now().as_second();
    db::query!("DELETE FROM oauth_codes WHERE expires_at <= {now}")
        .delete()
        .await?;
    db::query!("DELETE FROM oauth_access_tokens WHERE expires_at <= {now}")
        .delete()
        .await?;
    db::query!("DELETE FROM oauth_refresh_tokens WHERE expires_at <= {now}")
        .delete()
        .await?;

    Ok(())
}

/// Whose data this token opens, if it is good.
pub async fn access_token_account(token: &str) -> laravel::Result<Option<String>> {
    let token_hash = hash(token);
    let now = Timestamp::now().as_second();
    let row = db::query!(
        "SELECT account_id FROM oauth_access_tokens \
         WHERE token_hash = {token_hash} AND expires_at > {now}"
    )
    .select_one()
    .await?;

    Ok(match row {
        Some(row) => Some(row.try_get("account_id")?),
        None => None,
    })
}

pub async fn create_refresh_token(client_id: &str, account_id: &str) -> laravel::Result<String> {
    let token = laravel::str::random(64);
    let token_hash = hash(&token);
    let expires_at = Timestamp::now().as_second() + REFRESH_TOKEN_LIFETIME;
    db::query!(
        "INSERT INTO oauth_refresh_tokens (token_hash, client_id, account_id, expires_at) \
         VALUES ({token_hash}, {client_id}, {account_id}, {expires_at})"
    )
    .insert()
    .await?;

    Ok(token)
}

/// Spend a refresh token and say whose it was. Each works once, and the caller
/// issues the next one.
///
/// A spent token coming back means two parties hold it, and there is no telling
/// which is the thief, so everything that client holds for that account is revoked.
pub async fn redeem_refresh_token(token: &str, client_id: &str) -> laravel::Result<Option<String>> {
    let token_hash = hash(token);
    let now = Timestamp::now().as_second();
    let spent = db::query!(
        "UPDATE oauth_refresh_tokens SET used = TRUE \
         WHERE token_hash = {token_hash} AND client_id = {client_id} \
         AND used = FALSE AND expires_at > {now} \
         RETURNING account_id"
    )
    .update_returning()
    .await?;
    if let Some(row) = spent {
        return Ok(Some(row.try_get("account_id")?));
    }

    let reused = db::query!(
        "SELECT account_id FROM oauth_refresh_tokens \
         WHERE token_hash = {token_hash} AND client_id = {client_id} AND used = TRUE"
    )
    .select_one()
    .await?;
    if let Some(row) = reused {
        revoke(client_id, row.try_get("account_id")?).await?;
    }

    Ok(None)
}

/// Cut off every client of one account.
pub async fn revoke_account(account_id: &str) -> laravel::Result<()> {
    db::query!("DELETE FROM oauth_codes WHERE account_id = {account_id}")
        .delete()
        .await?;
    db::query!("DELETE FROM oauth_access_tokens WHERE account_id = {account_id}")
        .delete()
        .await?;
    db::query!("DELETE FROM oauth_refresh_tokens WHERE account_id = {account_id}")
        .delete()
        .await?;

    Ok(())
}

/// Disconnect everyone.
pub async fn revoke_all() -> laravel::Result<()> {
    db::transaction(async |_| {
        db::query!("DELETE FROM oauth_codes").delete().await?;
        db::query!("DELETE FROM oauth_access_tokens")
            .delete()
            .await?;
        db::query!("DELETE FROM oauth_refresh_tokens")
            .delete()
            .await?;

        Ok(())
    })
    .await
}

async fn revoke(client_id: &str, account_id: String) -> laravel::Result<()> {
    db::query!(
        "DELETE FROM oauth_access_tokens \
         WHERE client_id = {client_id} AND account_id = {account_id}"
    )
    .delete()
    .await?;
    db::query!(
        "DELETE FROM oauth_refresh_tokens \
         WHERE client_id = {client_id} AND account_id = {account_id}"
    )
    .delete()
    .await?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::verifies;

    /// The worked example from RFC 7636, appendix B.
    #[test]
    fn matches_the_rfc_example() {
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let challenge = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";

        assert!(verifies(challenge, verifier));
        assert!(!verifies(challenge, &verifier.replace('d', "e")));
        assert!(!verifies(challenge, "too-short"));
    }
}
