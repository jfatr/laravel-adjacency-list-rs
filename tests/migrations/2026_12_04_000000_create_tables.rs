use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("categories", |table| {
            table.id();
            table.string("name");
            table.big_integer("parent_id").nullable();
        })
        .await?;
    // Custom keys: children point to the parent's `slug`, not to its `id`.
    tx.schema()
        .create("folders", |table| {
            table.id();
            table.string("slug").unique();
            table.string("parent_slug").nullable();
        })
        .await
}
