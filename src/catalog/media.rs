use sea_orm::entity::prelude::*;
use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize)]
#[sea_orm(table_name = "media")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    #[serde(skip)]
    #[sea_orm(indexed)]
    pub root: String,
    #[serde(skip)]
    pub path: String,
    pub folder: String,
    pub version: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: i64,
    pub bytes: i64,
    pub mime: String,
    pub audio: String,
    pub video: String,
    pub convertible: bool,
    pub has_cover: Option<bool>,
    pub disc_number: Option<i64>,
    pub track_number: Option<i64>,
    pub order_tags_scanned: bool,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}
impl ActiveModelBehavior for ActiveModel {}
