use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("psn_tokens", |table| {
            // Always 1: one owner, one PlayStation account.
            table.big_integer("id").primary();
            table.text("access_token");
            table.big_integer("access_expires_at");
            table.text("refresh_token");
            table.big_integer("refresh_expires_at");
        })
        .await
}
