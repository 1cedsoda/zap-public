use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("distributor_accounts", |table| {
            table.id();
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.string("distributor");
            table.text("settings");
            table.timestamps();
            table.unique(["user_id", "distributor"]);
        })
        .await
}
