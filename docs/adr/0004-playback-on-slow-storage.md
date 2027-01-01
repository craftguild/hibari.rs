# ADR 0004 — Playback on slow storage

Accepted on 2026-12-28.

## Context

hibari can read music from a mounted NAS share or S3 bucket.
When hibari reads media over the network, the storage connection carries the original files even if the player receives a lower-bitrate stream.
Latency and throughput on that connection affect startup, skips and seeks.

Filling the default 256 MiB buffer in queue order would hold about 46 four-minute MP3 tracks at 192 kbps.
If the source FLAC files average 800 kbps, this would require reading about 1.1 GB of audio before the listener hears most of it.

A disconnected mount can leave an empty directory behind.
The scanner can observe an empty directory even when the remote files still exist.

## Decision

Use the existing `directories` setting for local and mounted media.
Mount the storage on the host that runs hibari.
Use an SMB mount for a file share or `rclone mount` for an S3 bucket.
Use read-only access in both cases.
The mount software handles authentication, reconnection and optional disk caching of source files.
hibari indexes the files, converts audio and schedules reads according to playback demand.

Treat the byte budget in [ADR 0002](0002-playback-sessions.md) as a ceiling.
Give the current track priority and prepare only the opening seconds of the next few tracks.
Read further into the next track as the current one approaches its end.
Reprioritize reads after a skip, seek or queue change and cancel work that no reader needs.

The browser reports its playhead, duration, playable time ahead, seek and waiting states, repeat mode and playback measurements.
The server returns a list of queue positions and prefix byte limits with each accepted session update.
The browser requests only those ranges and identifies the session, queue and position on each prefix request.
The server checks the request against the current plan.

Allow one speculative read at a time per configured root.
Suspend speculative work on a root while a player there starts, seeks, waits or has less than five seconds buffered before the end of the track.
The player can prepare upcoming media once it has at least five seconds of playable data or has buffered through the end.
The first request for the current track can proceed independently of a blocked read for an upcoming track.
Cancellation takes effect when a pending file read returns.

Start with three upcoming items and five seconds per item.
Double the first item's target when the current track has ten seconds or less remaining.
Estimate byte counts from the target bitrate or from the original's size and duration.
Use at most 512000 bytes for an original with unknown duration.

Share the adjustment history by configured root across sessions and reset it on server restart.
Increase the target by one item and one second when two of the last three manual skips took more than 500 ms to start.
Halve both targets on a stall and prevent increases for 30 seconds.
Reduce both targets by one after five consecutive skips of 250 ms or less.
Keep the targets within one to five items and two to ten seconds before the final doubling.
These initial values are provisional.

Keep the session, ordered queue and transition history together under the existing playback rules.
Respect each renderer's byte limit and share converted bytes across overlapping requests.
The browser retains its own limit on downloaded prefixes.
When Crossfade is enabled, prioritize the next song and target the selected overlap plus five seconds.
The server still applies the configured capacity and gives active playback priority.
External DLNA clients control their queues, so the server reads ahead only within the requested resource.

Base the catalog on the files visible to the server.
Remove a missing root's entries and show the root as unavailable in Admin.
Accept a completed empty scan and show the root as ready with zero items.
If a traversal fails or the root changes during a scan, discard the incomplete result and retain the last successful entries and their media versions.
Retry on subsequent scans and restore the watch when a root returns.
Invalidate sessions whose queue contains a removed or changed media version.

For remote access, bind the unauthenticated DLNA listener to an address that clients can reach on a trusted network.
Follow [ADR 0003](0003-network-boundaries.md) to reach the loopback UI through an HTTPS reverse proxy on the same host.
If clients need automatic SSDP discovery, run hibari on their local network.

## Consequences

Preparing track openings can shorten skips while limiting reads of songs the listener may never play.
A cold request still depends on the source, and a seek into unbuffered converted audio can require decoding from the beginning.

Measure time from selection or a manual skip to the browser's playing event.
Count stalls from waiting to resumed playback and exclude startup, seeking, pauses and natural endings.
Admin shows the latest start and skip times and the stall count and duration per session.
The status query exposes the server's cumulative read and delivery totals.
Count source bytes once per shared reader and delivered bytes once per HTTP response body.
Log individual timings and byte counts as structured events.
Link each media response to its HTTP request with `request_id` and to the work that supplied its bytes with `transcode_id` or `prefetch_id`.
Use one `transcode_id` per encoder run, including runs shared by several requests.
Assign a new ID when a seek requires another run and omit conversion events for original media.
Log `started` with the input codec, output profile, target bitrate in bits per second and trigger.
Log `finished` with the outcome, elapsed milliseconds, source bytes read and bytes generated.
The outcome distinguishes completion, cancellation and failure.

Assign each prefetch job a `prefetch_id` and record the session, queue, occurrence, media ID and byte target.
Follow `started` with exactly one of `ready`, `cancelled` or `failed` and include the prepared byte count and elapsed time.
Releasing a ready prefix does not cancel the completed job.
Emit `policy_changed` only when a root's item count or duration target changes.
Include the previous and new targets and the reason for the adjustment.

For DLNA requests, measure the time until the server sends the first body chunk.
Measure network traffic at the storage connection because a cache hit can satisfy a read locally.

Use measurements on real devices to refine the initial targets and choose where to run the conversion.
Revisit direct S3 access if directory listings or repeated reads through the mount dominate the measured delays.
