use laravel::db::Transaction;

/// Everything now belongs to a PlayStation account. Nothing stored before says
/// which, so it is dropped: clients have to be approved again.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    for table in [
        "oauth_codes",
        "oauth_access_tokens",
        "oauth_refresh_tokens",
        "psn_tokens",
    ] {
        tx.schema().drop_if_exists(table).await?;
    }

    tx.schema()
        .create("psn_tokens", |table| {
            table.string("account_id").primary();
            table.text("access_token");
            table.big_integer("access_expires_at");
            table.text("refresh_token");
            table.big_integer("refresh_expires_at");
        })
        .await?;

    tx.schema()
        .create("oauth_codes", |table| {
            table.string("code_hash").primary();
            table.string("client_id");
            table.string("account_id");
            table.text("redirect_uri");
            table.string("code_challenge");
            table.big_integer("expires_at");
        })
        .await?;

    tx.schema()
        .create("oauth_access_tokens", |table| {
            table.string("token_hash").primary();
            table.string("client_id");
            table.string("account_id");
            table.big_integer("expires_at");
        })
        .await?;

    tx.schema()
        .create("oauth_refresh_tokens", |table| {
            table.string("token_hash").primary();
            table.string("client_id");
            table.string("account_id");
            table.big_integer("expires_at");
            // Kept after use, to notice a token that comes back.
            table.boolean("used").default(false);
        })
        .await
}
