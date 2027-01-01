# ADR 0002 — Playback ownership and buffering

Accepted on 2026-12-28.

## Context

A fixed track count gives unpredictable storage use for mixed audio and video queues. A mobile connection also makes downloading entire unplayed tracks expensive.

## Decision

A browser tab owns one client and one renderer. Its session is the Header with the session ID, queue identity, current position and state. The ordered Details identify media versions and output profiles by unique position within the queue. The queue may be empty while Music Only excludes the current video and all other items. Shuffle fixes the order at creation.

Changing shuffle replaces the queue using the original selection and preserves the current stream when its media version and profile match. Turning shuffle off restores the selection order.

The ordered selection is stored once per session.
Each occurrence has a position that identifies its cycle and slot in the selection or a unique manual insertion before that slot.
The server uses a single traversal for navigation, queue pages and prefetch.
When playback advances within the same queue, the browser keeps the visible occurrence in place.
If the user scrolls while the browser refreshes the queue, it uses the latest position and reloads the first page when the user returns to the top.
An insertion adds one entry ahead of the remaining selection, after existing pending insertions, even when the media ID is already present.
An insertion can come from another library selection.
Adding a group appends its playable items to the manual entries in default album order.
Each item has its own occurrence, including repeated media.
The group shares one queue identity change and one history record under the playback lock.
During playback or pause, keep the current item and shuffle setting.
When playback has stopped or ended, use the group as the new selection and start playback with shuffle off.
With no active playback, adding a track opens a new selection and starts playback.
A jump consumes skipped insertions and leaves the previous played entry available for backward navigation.
Removing an upcoming entry excludes only its occurrence, so a later cycle can still play that track.
A new selection clears edits.
Shuffle and repeat changes clear removals and preserve pending insertions.
Music Only temporarily hides upcoming videos, including manual insertions.
Count visible selection entries in the current cycle, including those already played, and visible manual entries from the current position onward.
Exclude removals from that cycle and entries hidden by Music Only.
Enable Shuffle only when a different playable item is available.

Repeat is a per-tab playback preference. Repeat one shows only the current entry and restarts it on natural completion.
Adding a track or group turns repeat one off. Repeat all wraps navigation and prefetch at the queue boundary. Each prefetch pass visits each entry at most once within the existing byte budget.

The server serializes replacement, cursor movement and state reports under one lock. Each new session starts in Ready with no previous state. Playback reports Playing, Paused, Stopped, Ended or Failed. A track change starts in Ready.
An overlapping transition records a single Playing to Playing change at the new position when the next song starts.
The outgoing song remains a temporary audio source within the same session.
Its completion does not advance the queue. Repeated state reports produce no history entry.
An edit rotates the queue identity and records the new position even if the playback state stays the same.
Record one transition under the playback lock for each settings change that replaces the queue.
Preserve Playing or Paused when the stream continues and enter Ready when playback requires a new stream.
Stale queue IDs and superseded sequence numbers cannot change playback.

The session records each transition with a monotonic ID, session and queue IDs, position, previous and new states and UTC time. It updates state and append-only history together. The server discards the session, queue and history on close or expiry.

The server reserves up to 256 MiB per session by default and shares media bytes across overlapping requests. Consumption and skips free capacity. The browser keeps up to 1.2 MB of upcoming prefixes with Crossfade off and 8 MiB with it on. External DLNA requests can read ahead within the requested resource.

Original files expose their length and support direct byte seeks. Converted streams start at zero and acquire a length only when conversion finishes successfully. The same reader serves both through a bounded window identified by media ID, version and effective encoding, including bitrate or quality.

The server streams a request without a range immediately. For a short, bounded range it prepares only the requested bytes and uses an asterisk in the Content-Range header when the total is unknown. To resolve a suffix or an open range starting later in the stream, it advances the window to the end and keeps recent bytes for reuse. If the requested bytes have already been discarded, it starts another conversion. Concurrent readers share a window only while their combined span fits the configured capacity.

DLNA advertises byte seeking for converted audio.
A DLNA request for `bytes=0-` returns a partial response with the exact total length so the client can display the playback position.
The server measures the converted length on demand and serves the measured bytes from the same window when they fit.
Each client can retain its most recent complete conversion within the configured limit until it starts another resource or expires.
This allows a player to request the tail after the first response finishes.
The private UI can start streaming an open range from zero before the length is known.

Each queue entry describes the output MIME type, known size, target bitrate and presence of video. The server sets the prefix targets according to [ADR 0004](0004-playback-on-slow-storage.md). The browser requests prefixes with HTTP byte ranges, uses Media Source when supported and otherwise uses native playback. A service worker can join a prefix to the rest of the stream and carry forward a length learned from the response.
For a prefetched stream, the worker serves bounded ranges even when a seek starts beyond the prefix.
It requests only the missing bytes and verifies the returned range before forwarding them.
Keeping the response path consistent prevents Chromium from rejecting a direct response after a worker response for the same source.
Retry an interrupted bounded response once from the first byte the browser has yet to receive.
If the retry fails, discard the prefix so a new browser request cannot restart the same retry cycle.
If a network error still reaches the player, reopen the current track once at its last position using a distinct URL.
A decoding error on a prefetched stream can also use this direct path.
Keep an unsupported original selected and stop playback.

Seek directly within the buffered ranges of a Media Source stream.
Outside those ranges, cancel the current read and reopen the same track with `seekable=true` on the private UI.
Use the same path for a positive seek when native playback reports a finite duration and only position zero is seekable.
The server resolves the open range using the exact converted length.
Wait for the duration and a usable seekable range before applying the last requested position.
Preserve the playback rate, play or pause state, session, queue and occurrence.
Suspend prefetch and crossfade during the seek and exclude the wait from startup and stall measurements.
Cancel pending prefix downloads but keep completed prefixes for the same queue so the next song can start before the server replies to the seek update.
A skip, stop or session close cancels the pending seek.

## Browser crossfade

Keep the selected duration in browser storage with a default of zero and a range of one to fifteen seconds.
Apply the overlap to automatic music transitions, including shuffle and repeat all.
Use normal playback for manual skips, repeat one and video.
Use two media elements and complementary linear gain ramps before the shared equalizer and volume control.
Cap the overlap at half of the next song and half of the current song minus its preceding overlap.
When a second source starts late, shorten the ramp to the remaining time.
If it cannot start before the first ends, use the normal transition.

Pause both elements and hold their gains until playback resumes.
A seek, skip or queue change releases the outgoing element.
A duration change applies at the next transition.
Turning Crossfade off ends the current overlap with a short ramp.
Stop and session close cancel all pending reads and release both elements.

## Consequences

A prepared skip can reuse local data. A cold request still depends on the storage and network. The browser uses native playback where prefix reuse is unavailable. A disconnected tab cannot resume its old session.

An uncached seek into converted audio can require decoding from the beginning to reach the requested byte offset. A DLNA player that requests the complete byte range can wait for conversion before playback starts. If the output exceeds the buffer limit, the server can read the source again to serve the beginning.
