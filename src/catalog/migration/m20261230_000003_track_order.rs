use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        for name in ["disc_number", "track_number"] {
            let mut table = Table::alter();
            table.table("media").add_column(
                ColumnDef::new(name)
                    .big_integer()
                    .check(Expr::col(name).gt(0)),
            );
            manager.alter_table(table).await?;
        }
        let mut table = Table::alter();
        table.table("media").add_column(
            ColumnDef::new("order_tags_scanned")
                .boolean()
                .not_null()
                .default(false)
                .check(Expr::col("order_tags_scanned").is_in([0, 1])),
        );
        manager.alter_table(table).await
    }

    async fn down(&self, _: &SchemaManager) -> Result<(), DbErr> {
        Err(DbErr::Custom(
            "downgrade would discard track order metadata".into(),
        ))
    }

    fn use_transaction(&self) -> Option<bool> {
        Some(true)
    }
}
