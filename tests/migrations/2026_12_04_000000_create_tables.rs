use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("categories", |table| {
            table.id();
            table.string("name");
            table.big_integer("parent_id").nullable();
        })
        .await?;
    // Keys of different widths: an `i32` key and an `i64` parent key.
    tx.schema()
        .create("narrows", |table| {
            table.increments("id");
            table.big_integer("parent_id").nullable();
        })
        .await?;
    // Signed keys: `table.id()` is unsigned on MySQL, and depth-first order must sort negatives.
    tx.schema()
        .create("signed_nodes", |table| {
            table.big_integer("id").primary();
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
