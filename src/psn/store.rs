//! The only copy of Sony's tokens, encrypted with APP_KEY. The NPSSO is not kept.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use laravel::axum::http::StatusCode;
use laravel::rate_limit::{self, Limit};
use laravel::time::Timestamp;
use laravel::{crypt, db};
use tokio::sync::Mutex as AsyncMutex;

use super::api;
use super::auth::{self, Tokens};
use crate::oauth::grant;

/// Renew this early, so a token can't expire in the middle of a request.
const MARGIN: i64 = 60;
const MAX_ACCOUNTS: i64 = 100;
const SIGN_INS_PER_HOUR: u32 = 60;

/// One refresh at a time for each account: Sony may retire a refresh token once
/// it is used. Other accounts don't wait.
static REFRESHING: LazyLock<Mutex<HashMap<String, Arc<AsyncMutex<()>>>>> =
    LazyLock::new(Default::default);

#[derive(db::FromRow)]
struct Id {
    value: String,
}

#[derive(db::FromRow)]
struct Count {
    accounts: i64,
}

#[derive(db::FromRow)]
struct Stored {
    access_token: String,
    access_expires_at: i64,
    refresh_token: String,
    refresh_expires_at: i64,
}

/// Why an NPSSO didn't get someone in.
pub enum Refusal {
    Npsso,
    Full,
    Busy,
}

impl Refusal {
    pub fn status(&self) -> StatusCode {
        match self {
            Self::Npsso => StatusCode::UNPROCESSABLE_ENTITY,
            Self::Full => StatusCode::SERVICE_UNAVAILABLE,
            Self::Busy => StatusCode::TOO_MANY_REQUESTS,
        }
    }

    pub fn message(&self) -> &'static str {
        match self {
            Self::Npsso => "Sony didn't accept that NPSSO. Get a new one and try again.",
            Self::Full => "This server isn't taking new accounts right now.",
            Self::Busy => "Too many sign-ins right now. Try again later.",
        }
    }
}

/// Store an account's tokens and say which account it is.
pub async fn connect(npsso: &str) -> laravel::Result<Result<String, Refusal>> {
    let (account, tokens) = match sign_in(npsso, "connect").await? {
        Ok(signed_in) => signed_in,
        Err(refusal) => return Ok(Err(refusal)),
    };
    forget_expired().await?;
    let others =
        db::query!("SELECT COUNT(*) AS accounts FROM psn_tokens WHERE account_id != {account}")
            .select_one_as::<Count>()
            .await?
            .map_or(0, |row| row.accounts);
    if others >= MAX_ACCOUNTS {
        return Ok(Err(Refusal::Full));
    }
    save(&account, &tokens).await?;

    Ok(Ok(account))
}

/// Forget everything about the account an NPSSO belongs to.
pub async fn delete(npsso: &str) -> laravel::Result<Result<(), Refusal>> {
    let account = match sign_in(npsso, "delete").await? {
        Ok((account, _)) => account,
        Err(refusal) => return Ok(Err(refusal)),
    };
    db::transaction(async |_| {
        grant::revoke_account(&account).await?;
        db::query!("DELETE FROM psn_tokens WHERE account_id = {account}")
            .delete()
            .await?;

        Ok(())
    })
    .await?;

    Ok(Ok(()))
}

/// Ask Sony who an NPSSO belongs to.
async fn sign_in(npsso: &str, purpose: &str) -> laravel::Result<Result<(String, Tokens), Refusal>> {
    // Nonsense must not use up the limit.
    if !auth::looks_like_npsso(npsso) {
        return Ok(Err(Refusal::Npsso));
    }
    // For everyone together: a flood would come from this server's address, and
    // could get it blocked by Sony. Deleting has its own, so a rush of sign-ins
    // can't stop anyone leaving.
    let limit = Limit::per_hour(SIGN_INS_PER_HOUR);
    if rate_limit::attempt(&format!("sony-{purpose}"), limit)
        .await?
        .is_err()
    {
        return Ok(Err(Refusal::Busy));
    }
    let Some(tokens) = auth::login(npsso).await? else {
        return Ok(Err(Refusal::Npsso));
    };
    let account = api::account_id(&tokens.access_token)
        .ok_or_else(|| std::io::Error::other("Sony's token didn't name an account"))?;

    Ok(Ok((account, tokens)))
}

/// A working access token, or `None` if a new NPSSO is needed.
pub async fn access_token(account: &str) -> laravel::Result<Option<String>> {
    let Some(stored) = find(account).await? else {
        return Ok(None);
    };
    if stored.access_expires_at - MARGIN > Timestamp::now().as_second() {
        return Ok(Some(crypt::decrypt_string(&stored.access_token)?));
    }

    let lock = REFRESHING
        .lock()
        .expect("nothing panics while holding it")
        .entry(account.to_owned())
        .or_default()
        .clone();
    let _refreshing = lock.lock().await;
    // Someone may have refreshed while this waited.
    let Some(stored) = find(account).await? else {
        return Ok(None);
    };
    let now = Timestamp::now().as_second();
    if stored.access_expires_at - MARGIN > now {
        return Ok(Some(crypt::decrypt_string(&stored.access_token)?));
    }
    if stored.refresh_expires_at - MARGIN <= now {
        return Ok(None);
    }

    let refresh_token = crypt::decrypt_string(&stored.refresh_token)?;
    let Some(tokens) = auth::refresh(&refresh_token).await? else {
        return Ok(None);
    };

    Ok(replace(account, &stored.refresh_token, &tokens)
        .await?
        .then_some(tokens.access_token))
}

async fn find(account: &str) -> laravel::Result<Option<Stored>> {
    db::query!(
        "SELECT access_token, access_expires_at, refresh_token, refresh_expires_at \
         FROM psn_tokens WHERE account_id = {account}"
    )
    .select_one_as::<Stored>()
    .await
}

/// Store refreshed tokens, but never bring back an account deleted meanwhile.
async fn replace(account: &str, old: &str, tokens: &Tokens) -> laravel::Result<bool> {
    let now = Timestamp::now().as_second();
    let access_token = crypt::encrypt_string(&tokens.access_token)?;
    let access_expires_at = now + tokens.expires_in;
    let refresh_token = crypt::encrypt_string(&tokens.refresh_token)?;
    let refresh_expires_at = now + tokens.refresh_token_expires_in;
    let changed = db::query!(
        "UPDATE psn_tokens SET access_token = {access_token}, \
         access_expires_at = {access_expires_at}, refresh_token = {refresh_token}, \
         refresh_expires_at = {refresh_expires_at} \
         WHERE account_id = {account} AND refresh_token = {old}"
    )
    .update()
    .await?;

    Ok(changed > 0)
}

/// Accounts that can no longer be used give up their place.
async fn forget_expired() -> laravel::Result<()> {
    let now = Timestamp::now().as_second();
    let expired =
        db::query!("SELECT account_id AS value FROM psn_tokens WHERE refresh_expires_at <= {now}")
            .select_as::<Id>()
            .await?;
    for Id { value } in expired {
        grant::revoke_account(&value).await?;
        db::query!("DELETE FROM psn_tokens WHERE account_id = {value}")
            .delete()
            .await?;
    }

    Ok(())
}

/// Forget every account.
pub async fn disconnect_all() -> laravel::Result<()> {
    db::query!("DELETE FROM psn_tokens").delete().await?;

    Ok(())
}

async fn save(account: &str, tokens: &Tokens) -> laravel::Result<()> {
    let now = Timestamp::now().as_second();
    let access_token = crypt::encrypt_string(&tokens.access_token)?;
    let access_expires_at = now + tokens.expires_in;
    let refresh_token = crypt::encrypt_string(&tokens.refresh_token)?;
    let refresh_expires_at = now + tokens.refresh_token_expires_in;

    db::query!(
        "INSERT INTO psn_tokens \
         (account_id, access_token, access_expires_at, refresh_token, refresh_expires_at) \
         VALUES ({account}, {access_token}, {access_expires_at}, {refresh_token}, {refresh_expires_at}) \
         ON CONFLICT (account_id) DO UPDATE SET \
         access_token = excluded.access_token, access_expires_at = excluded.access_expires_at, \
         refresh_token = excluded.refresh_token, refresh_expires_at = excluded.refresh_expires_at"
    )
    .statement()
    .await?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use laravel::testing::InteractsWithDatabase;

    use super::*;

    fn app() -> laravel::Application {
        crate::application()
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

    /// A refresh that finishes after its account was deleted.
    #[laravel::test(app = app)]
    async fn a_late_refresh_does_not_bring_an_account_back(app: laravel::Application) {
        app.scope(|| async {
            let tokens = Tokens {
                access_token: "a".into(),
                expires_in: 3600,
                refresh_token: "r".into(),
                refresh_token_expires_in: 3600,
            };

            assert!(!replace("42", "old", &tokens).await.unwrap());
        })
        .await;

        app.assert_database_count("psn_tokens", 0).await;
    }
}
