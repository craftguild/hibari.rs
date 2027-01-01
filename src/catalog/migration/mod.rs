use sea_orm_migration::prelude::*;

mod initial;
mod m20261228_000001_initial;
mod m20261228_000002_cover;
mod m20261230_000003_track_order;

#[cfg(test)]
mod tests;

pub struct Migrator;

#[async_trait::async_trait]
impl MigratorTrait for Migrator {
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        vec![
            Box::new(m20261228_000001_initial::Migration),
            Box::new(m20261228_000002_cover::Migration),
            Box::new(m20261230_000003_track_order::Migration),
        ]
    }
}
