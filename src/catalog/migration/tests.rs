use super::{Migrator, initial};
use crate::{
    catalog::{
        Catalog, media,
        scan::{Status, fingerprint, refresh},
    },
    config::Config,
};
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, IntoActiveModel, QueryFilter, Set};
use sea_orm_migration::MigratorTrait;
use sha2::{Digest, Sha256};
use std::fs;

#[tokio::test]
async fn upgrade_reads_unchanged_files_once_even_when_numbers_are_missing() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Music");
    fs::create_dir(&root).unwrap();
    let config = Config {
        home: temp.path().join(".config"),
        directories: vec![root.clone()],
        ..Config::default()
    };
    fs::create_dir(&config.home).unwrap();
    let path = root.join("Song.wav");
    fs::copy("tests/fixtures/silent.wav", &path).unwrap();
    let metadata = path.metadata().unwrap();
    let name = path.to_str().unwrap();
    let id = format!("{:x}", Sha256::digest(name.as_bytes()))[..32].to_owned();
    let database = Catalog::connect(&config.database()).await.unwrap();
    Migrator::up(&database, Some(2)).await.unwrap();
    initial::media::Model {
        id: id.clone(),
        root: root.to_str().unwrap().into(),
        path: name.into(),
        folder: "Music".into(),
        version: fingerprint(&metadata),
        title: "Song".into(),
        artist: String::new(),
        album: String::new(),
        duration_ms: 1000,
        bytes: metadata.len() as i64,
        mime: "audio/wav".into(),
        audio: "PCM".into(),
        video: String::new(),
        convertible: true,
    }
    .into_active_model()
    .insert(&database)
    .await
    .unwrap();
    media::Entity::update_many()
        .set(media::ActiveModel {
            has_cover: Set(Some(false)),
            ..Default::default()
        })
        .filter(media::Column::Id.eq(&id))
        .exec(&database)
        .await
        .unwrap();
    database.close().await.unwrap();

    let catalog = Catalog::open(&config.database()).await.unwrap();
    let before = catalog.snapshot();
    assert_eq!(before.items[&id].has_cover, Some(false));
    assert!(!before.items[&id].order_tags_scanned);
    let status = Status::default();
    refresh(&catalog, &config, &status).await.unwrap();
    let after = catalog.snapshot();
    assert_eq!(after.items[&id].version, before.items[&id].version);
    assert!(after.items[&id].order_tags_scanned);
    assert_eq!(after.items[&id].track_number, None);
    assert_eq!(after.items[&id].disc_number, None);
    assert_eq!(after.revision, before.revision + 1);
    drop(catalog);
    let reopened = Catalog::open(&config.database()).await.unwrap();
    refresh(&reopened, &config, &status).await.unwrap();
    assert_eq!(reopened.snapshot().revision, after.revision);
}
