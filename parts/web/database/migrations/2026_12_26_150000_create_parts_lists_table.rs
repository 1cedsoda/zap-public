use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("parts_lists", |table| {
            table.id();
            table.string("token").unique();
            table.string("name");
            table.text("source");
            table.integer("boards").default(1);
            table.json("picks");
            table.timestamps();
        })
        .await
}
