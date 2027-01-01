use anyhow::{Context, Result};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectOptions, Database, DatabaseConnection, EntityTrait,
    QueryFilter, Set, TransactionTrait,
};
use sea_orm_migration::MigratorTrait;
use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
    sync::{Arc, RwLock},
};
use tokio::sync::watch;
use uuid::Uuid;

pub mod browse;
mod library;
pub mod media;
mod migration;
pub mod scan;

pub type Item = media::Model;

#[derive(Clone)]
pub struct Catalog {
    database: DatabaseConnection,
    current: Arc<RwLock<Arc<Snapshot>>>,
    revisions: watch::Sender<i64>,
    pub uuid: String,
}

#[derive(Default)]
pub struct Snapshot {
    pub revision: i64,
    pub items: BTreeMap<String, Item>,
}

fn order_by_folder(items: &mut [&Item]) {
    items.sort_by_key(|item| (&item.folder, &item.title, &item.id));
}

impl Snapshot {
    pub fn ordered_items(&self) -> Vec<&Item> {
        let mut items: Vec<_> = self.items.values().collect();
        order_by_folder(&mut items);
        items
    }
}

impl Catalog {
    async fn connect(path: &Path) -> Result<DatabaseConnection> {
        let file = path.to_owned();
        let mut options = ConnectOptions::new("sqlite://library.sqlite3?mode=rwc");
        options
            .sqlx_logging(false)
            .max_connections(1)
            .map_sqlx_sqlite_opts(move |opts| {
                opts.filename(&file)
                    .create_if_missing(true)
                    .foreign_keys(true)
            });
        Ok(Database::connect(options).await?)
    }

    pub async fn open(path: &Path) -> Result<Self> {
        let database = Self::connect(path).await?;
        let transaction = database.begin().await?;
        migration::Migrator::up(&transaction, None).await?;
        let info = match library::Entity::find_by_id(1).one(&transaction).await? {
            Some(info) => info,
            None => {
                library::ActiveModel {
                    id: Set(1),
                    uuid: Set(Uuid::new_v4().to_string()),
                    revision: Set(0),
                }
                .insert(&transaction)
                .await?
            }
        };
        let items = media::Entity::find()
            .all(&transaction)
            .await?
            .into_iter()
            .map(|item| (item.id.clone(), item))
            .collect();
        transaction.commit().await?;
        Ok(Self {
            database,
            revisions: watch::Sender::new(info.revision),
            uuid: info.uuid,
            current: Arc::new(RwLock::new(Arc::new(Snapshot {
                revision: info.revision,
                items,
            }))),
        })
    }

    pub fn snapshot(&self) -> Arc<Snapshot> {
        self.current.read().unwrap().clone()
    }

    pub(crate) fn revisions(&self) -> watch::Receiver<i64> {
        self.revisions.subscribe()
    }

    async fn reconcile(&self, root: &str, fresh: HashMap<String, Item>) -> Result<()> {
        let old = self.snapshot();
        let removed: Vec<_> = old
            .items
            .values()
            .filter(|item| item.root == root && fresh.get(&item.id) != Some(item))
            .map(|item| item.id.clone())
            .collect();
        let inserted: Vec<_> = fresh
            .into_values()
            .filter(|item| old.items.get(&item.id) != Some(item))
            .collect();
        if removed.is_empty() && inserted.is_empty() {
            return Ok(());
        }
        let txn = self.database.begin().await?;
        for group in removed.chunks(200) {
            media::Entity::delete_many()
                .filter(media::Column::Id.is_in(group.to_vec()))
                .exec(&txn)
                .await?;
        }
        for group in inserted.chunks(50) {
            media::Entity::insert_many(group.iter().cloned().map(media::ActiveModel::from))
                .exec(&txn)
                .await?;
        }
        let revision = old
            .revision
            .checked_add(1)
            .context("library revision overflow")?;
        library::ActiveModel {
            id: Set(1),
            revision: Set(revision),
            ..Default::default()
        }
        .update(&txn)
        .await?;
        txn.commit().await?;
        let mut items = old.items.clone();
        for id in &removed {
            items.remove(id);
        }
        for item in inserted {
            items.insert(item.id.clone(), item);
        }
        *self.current.write().unwrap() = Arc::new(Snapshot { revision, items });
        self.revisions.send_replace(revision);
        crate::logging::record!(
            INFO,
            Catalog,
            "updated",
            revision,
            removed = removed.len(),
            root,
            "catalog updated"
        );
        Ok(())
    }
}
