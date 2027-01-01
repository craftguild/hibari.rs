use super::initial::{library, media};
use sea_orm::Schema;
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let schema = Schema::new(manager.get_database_backend());
        let mut library = schema.create_table_from_entity(library::Entity);
        library.check(Expr::col(library::Column::Id).eq(1));
        library.check(Expr::col(library::Column::Revision).gte(0));
        manager.create_table(library).await?;
        let mut media = schema.create_table_from_entity(media::Entity);
        media.check(Expr::col(media::Column::Bytes).gt(0));
        media.check(Expr::col(media::Column::DurationMs).gte(0));
        manager.create_table(media).await?;
        for index in schema.create_index_from_entity(media::Entity) {
            manager.create_index(index).await?;
        }
        Ok(())
    }

    async fn down(&self, _: &SchemaManager) -> Result<(), DbErr> {
        Err(DbErr::Custom("downgrade would discard the library".into()))
    }

    fn use_transaction(&self) -> Option<bool> {
        Some(true)
    }
}
