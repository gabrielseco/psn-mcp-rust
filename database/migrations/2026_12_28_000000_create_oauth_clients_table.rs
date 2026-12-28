use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("oauth_clients", |table| {
            table.string("id").primary();
            table.string("name").nullable();
            // A JSON array. The authorize page accepts only these.
            table.text("redirect_uris");
            table.timestamps();
        })
        .await
}
