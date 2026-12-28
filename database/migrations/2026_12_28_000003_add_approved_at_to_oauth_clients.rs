use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("oauth_clients", |table| {
            table.big_integer("approved_at").nullable();
        })
        .await?;

    // Clients connected before this column existed must not be treated as unused.
    tx.query(
        "UPDATE oauth_clients SET approved_at = 0 \
         WHERE id IN (SELECT client_id FROM oauth_refresh_tokens)",
    )
    .statement()
    .await?;

    Ok(())
}
