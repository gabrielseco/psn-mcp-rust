use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    // Only hashes are stored, so a copy of the database holds nothing usable.
    tx.schema()
        .create("oauth_codes", |table| {
            table.string("code_hash").primary();
            table.string("client_id");
            table.text("redirect_uri");
            table.string("code_challenge");
            table.big_integer("expires_at");
        })
        .await?;

    tx.schema()
        .create("oauth_access_tokens", |table| {
            table.string("token_hash").primary();
            table.string("client_id");
            table.big_integer("expires_at");
        })
        .await
}
