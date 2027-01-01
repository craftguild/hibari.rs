use crate::catalog::Catalog;
use std::{sync::Arc, time::Duration};
use tokio::sync::{Notify, watch};

// Multiple reads and deliveries can complete in a single display update.
#[derive(Clone, Default)]
pub struct Changes(Arc<Notify>);

impl Changes {
    pub fn mark(&self) {
        self.0.notify_one();
    }

    pub async fn publish(&self, catalog: Catalog, sender: watch::Sender<u64>) {
        let mut revisions = catalog.revisions();
        loop {
            tokio::select! {
                _ = self.0.notified() => {}
                result = revisions.changed() => if result.is_err() { return; }
            }
            sender.send_modify(|value| *value = value.wrapping_add(1));
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }
}
