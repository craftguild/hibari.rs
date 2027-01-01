use super::{BLOCK, Bytes, Item, Media, Origin, Source};
use crate::{codec::Encoding, logging::record, playback::traffic::Input};
use std::{
    io::{self, Write},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    time::Instant,
};
use symphonia::core::io::MediaSource;
use uuid::Uuid;

impl Source {
    pub(super) fn run<R: MediaSource + 'static>(
        self: Arc<Self>,
        start: usize,
        origin: Origin,
        open: impl FnOnce(&Item) -> anyhow::Result<R>,
    ) {
        let item = &self.item;
        let read_bytes = Arc::new(AtomicU64::new(0));
        let mut started = None;
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let file = open(item)?;
            let media = Media::new(item, self.encoding);
            if self.encoding != Encoding::Original {
                started = Some(Instant::now());
                let id = self.transcode_id.get_or_init(Uuid::new_v4);
                let (trigger, request_id, prefetch_id) = match origin {
                    Origin::Request(id, trigger) => (trigger, Some(id.to_string()), None),
                    Origin::Prefetch(id) => ("prefetch", None, Some(id.to_string())),
                };
                record!(INFO, Transcode, "started",
                    transcode_id = %id, media_id = item.id, input_codec = item.audio,
                    output = %self.encoding, bitrate = self.encoding.target_bitrate(),
                    trigger, request_id, prefetch_id, "Transcode started"
                );
            }
            let check = self.clone();
            let input = Input::new(
                file,
                move || {
                    let mut state = check.state.lock().unwrap();
                    state.cancelled = state.leases.is_empty();
                    !state.cancelled
                },
                self.traffic.clone(),
                item.id.clone(),
                read_bytes.clone(),
                self.transcode_id.get().copied(),
            );
            media.read(start, input, Producer(&self))
        }));
        let (outcome, generated_bytes) = {
            let mut state = self.state.lock().unwrap();
            state.failed = !matches!(result, Ok(Ok(()))) || state.cancelled;
            state.finished = true;
            let outcome = if state.cancelled {
                "cancelled"
            } else if state.failed {
                "failed"
            } else {
                "completed"
            };
            self.ready.notify_waiters();
            (outcome, state.end - start)
        };
        if let (Some(id), Some(started)) = (self.transcode_id.get(), started) {
            record!(INFO, Transcode, "finished",
                transcode_id = %id, media_id = item.id, input_codec = item.audio,
                output = %self.encoding, bitrate = self.encoding.target_bitrate(),
                outcome, duration_ms = started.elapsed().as_millis() as u64,
                read_bytes = read_bytes.load(Relaxed), generated_bytes,
                "Transcode finished"
            );
        }
        if outcome == "failed" {
            let reason = match result {
                Ok(Err(error)) => format!("{error:#}"),
                Err(_) => "producer panicked".to_owned(),
                Ok(Ok(())) => unreachable!(),
            };
            record!(
                WARN,
                Media,
                "read_failed",
                media_id = item.id,
                reason,
                transcode_id = self.transcode_id.get().map(Uuid::to_string),
                "Media read or conversion failed"
            );
        }
    }
}

struct Producer<'a>(&'a Source);

impl Write for Producer<'_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let mut state = self.0.state.lock().unwrap();
        loop {
            let Some(demand) = state.leases.values().map(|range| range.end).max() else {
                state.cancelled = true;
                return Err(io::Error::new(io::ErrorKind::BrokenPipe, "no consumers"));
            };
            if state.end < demand {
                let size = data.len().min(demand - state.end).min(BLOCK);
                state
                    .blocks
                    .push_back(Bytes::copy_from_slice(&data[..size]));
                state.end += size;
                state.discard();
                self.0.ready.notify_waiters();
                return Ok(size);
            }
            state = self.0.demand.wait(state).unwrap();
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
