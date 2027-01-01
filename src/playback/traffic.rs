use super::buffer::Lease;
use serde::Serialize;
use std::{
    io::{self, Read, Seek, SeekFrom},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    time::Instant,
};
use symphonia::core::io::MediaSource;
use uuid::Uuid;

#[derive(Default)]
pub struct Traffic {
    pub(crate) changes: crate::updates::Changes,
    read: AtomicU64,
    delivered: AtomicU64,
    dlna_first_ms: AtomicU64,
}

#[derive(Serialize, Clone)]
pub struct Totals {
    pub read: u64,
    pub delivered: u64,
    pub dlna_first_ms: Option<u64>,
}

impl Traffic {
    pub(crate) fn new(changes: crate::updates::Changes) -> Self {
        Self {
            changes,
            ..Self::default()
        }
    }

    pub fn totals(&self) -> Totals {
        Totals {
            read: self.read.load(Relaxed),
            delivered: self.delivered.load(Relaxed),
            dlna_first_ms: self.dlna_first_ms.load(Relaxed).checked_sub(1),
        }
    }
}

pub(super) struct Input<R, F> {
    reader: R,
    needed: F,
    traffic: Arc<Traffic>,
    bytes: u64,
    id: String,
    read_bytes: Arc<AtomicU64>,
    transcode_id: Option<Uuid>,
}

impl<R, F> Input<R, F> {
    pub fn new(
        reader: R,
        needed: F,
        traffic: Arc<Traffic>,
        id: String,
        read_bytes: Arc<AtomicU64>,
        transcode_id: Option<Uuid>,
    ) -> Self {
        Self {
            reader,
            needed,
            traffic,
            bytes: 0,
            id,
            read_bytes,
            transcode_id,
        }
    }
}

impl<R: Read, F: Fn() -> bool> Read for Input<R, F> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let cancelled = || io::Error::new(io::ErrorKind::BrokenPipe, "no consumers");
        if !(self.needed)() {
            return Err(cancelled());
        }
        let count = self.reader.read(buf)?;
        self.traffic.read.fetch_add(count as u64, Relaxed);
        self.traffic.changes.mark();
        self.bytes += count as u64;
        if !(self.needed)() {
            return Err(cancelled());
        }
        Ok(count)
    }
}

impl<R: Seek, F> Seek for Input<R, F> {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.reader.seek(position)
    }
}

impl<R: MediaSource, F: Fn() -> bool + Send + Sync> MediaSource for Input<R, F> {
    fn is_seekable(&self) -> bool {
        self.reader.is_seekable()
    }
    fn byte_len(&self) -> Option<u64> {
        self.reader.byte_len()
    }
}

impl<R, F> Drop for Input<R, F> {
    fn drop(&mut self) {
        self.read_bytes.store(self.bytes, Relaxed);
        crate::logging::record!(
            INFO,
            Media,
            "source_read",
            media_id = self.id,
            transcode_id = self.transcode_id.map(|id| id.to_string()),
            read_bytes = self.bytes,
            "source read"
        );
    }
}

pub struct Delivery {
    request_id: Uuid,
    transcode_id: Option<Uuid>,
    pub prefetch_id: Option<Uuid>,
    traffic: Arc<Traffic>,
    id: String,
    remote: bool,
    start: Instant,
    first_ms: Option<u64>,
    bytes: u64,
}

impl Delivery {
    pub fn new(traffic: Arc<Traffic>, id: String, remote: bool, request_id: Uuid) -> Self {
        Self {
            request_id,
            transcode_id: None,
            prefetch_id: None,
            traffic,
            id,
            remote,
            start: Instant::now(),
            first_ms: None,
            bytes: 0,
        }
    }

    pub fn attach(&mut self, lease: &Lease) {
        let next = lease.transcode_id();
        if self.transcode_id.is_some() && next != self.transcode_id {
            crate::logging::record!(INFO, Media, "source_changed",
                request_id = %self.request_id, media_id = self.id,
                transcode_id = self.transcode_id.map(|id| id.to_string()), delivered_bytes = self.bytes,
                "Media response switched producers"
            );
        }
        self.transcode_id = next;
    }

    pub fn sent(&mut self, count: usize) {
        if self.first_ms.is_none() {
            let ms = self.start.elapsed().as_millis() as u64;
            self.first_ms = Some(ms);
            if self.remote {
                self.traffic.dlna_first_ms.store(ms + 1, Relaxed);
            }
        }
        self.traffic.delivered.fetch_add(count as u64, Relaxed);
        self.traffic.changes.mark();
        self.bytes += count as u64;
    }
}

impl Drop for Delivery {
    fn drop(&mut self) {
        crate::logging::record!(INFO, Media, "response",
            request_id = %self.request_id,
            transcode_id = self.transcode_id.map(|id| id.to_string()),
            prefetch_id = self.prefetch_id.map(|id| id.to_string()),
            media_id = self.id,
            dlna = self.remote,
            first_ms = self.first_ms,
            duration_ms = self.start.elapsed().as_millis() as u64,
            delivered_bytes = self.bytes,
            "media response"
        );
    }
}
