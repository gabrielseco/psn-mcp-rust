use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("oauth_refresh_tokens", |table| {
            table.string("token_hash").primary();
            table.string("client_id");
            table.big_integer("expires_at");
            // Kept after use, to notice a token that comes back.
            table.boolean("used").default(false);
        })
        .await
}
