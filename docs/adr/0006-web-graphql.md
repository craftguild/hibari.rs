# ADR 0006 — GraphQL and per-tab delivery settings

Accepted on 2026-12-29.

## Context

Large libraries make full catalog transfers expensive.
A mobile browser and a DLNA renderer can need different audio formats from the same server.
The browser needs a consistent selection across pages and a way to learn when the catalog changes.

## Decision

Use Chigiri 0.2.1 for the private GraphQL endpoint at `/graphql`.
Generate the Rust contract and TypeScript operations from one schema and verify both outputs during checks.
Serve queries and mutations by HTTP POST and subscriptions by WebSocket through the UI relay.
Keep the byte-range reader, covers, playlist and DLNA protocols on their HTTP routes.
Remove the JSON endpoints.

Publish a snapshot of library and status revisions on subscription and coalesce changes during playback.
Refresh the current page on a library change and refresh Admin while it is open.
A reconnect obtains the latest revisions.
Search titles, artists and albums on the server and page the results, folders and artists in groups of 50.
Load a folder's descendants for playback and fetch the immediate children for navigation on expansion.

Pass the optional sort key and direction in LibraryInput to both library and openQueue.
When sort is absent, order by album, disc number, track number, title and media ID.
Put unnamed albums last, treat a missing disc number as one and put unnumbered tracks last within each disc.
Store the positive disc and track numbers during scanning using the same tag reader as File Information.
The migration marks existing rows for one metadata refresh on the next successful scan, including files without numbers.
The browser uses a new storage key for explicit sorts and clears it when the third click restores the default order.
Compare trimmed, lowercased text in Unicode order with numeric runs ordered by value.
Compare durations in milliseconds and put missing values last in either direction.
Break ties by ascending title and media ID to keep page boundaries stable.

Create the queue from the selection, revision and optional selected media ID.
When the selected ID is absent, start the first playable item in default order with shuffle off.
Apply the same order to all matching entries before pagination or shuffle.
Changing the displayed order leaves the active queue intact until the listener chooses another item.
Reject a stale revision before creating a session.
Keep the ordered selection on the server and return the current entry, neighbors and bounded prefetch targets.
Replace the queue identity when settings change and reject stale reports.
Require an occurrence for updatePlayback and configurePlayback.
Check any supplied index against that occurrence and reject removed positions, mismatched indices and stale queue identities before changing the session.
Return the active count and the Shuffle availability with each playback window.
Return null for both DLNA addresses while the server is waiting for an advertising address.
The queuePage query takes the session, queue identity, current occurrence and an optional cursor.
The first page starts with the current item and each subsequent page starts after the last returned occurrence.
Each page contains up to 50 entries and provides another cursor when playback can continue.
The browser requests pages only while the queue is open and retains at most three pages of rows.
When playback advances, the browser follows the current item at the top or preserves the visible occurrence while browsing ahead.
The enqueue, removeFromQueue and jumpToQueueEntry mutations validate the same session, queue and current occurrence under the playback lock.
Enqueue also validates the media version.
The enqueueGroup mutation accepts the same queue reference, the catalog revision and a library selection.
Use the folder or artist, search and Music Only fields to resolve all matching playable items in default order on the server.
Ignore pagination and column sorting for group additions.
Reject stale or empty requests before changing the session.
Removal and navigation target an upcoming occurrence rather than a media ID.
The trackInformation query checks the media ID and version and reads tags and codec parameters on demand.
The browser can display catalog fields even when the original file cannot be read.
Keep the transition history with the session.
The optional crossfadeSeconds field on PlaybackUpdate sets the next prefix target.
Omission or zero disables crossfade, and values from one through fifteen specify the overlap in seconds.

Keep the current video in the session header when Music Only removes videos from the queue.
The cursor points to the gap before the following song.
Finish the video and advance to the next song or wrap when repeating all.
Restore the original order, including the current shuffle, when the filter is cleared.

Use the configured audio profile for DLNA and as the initial browser preference.
Store browser preferences per origin and read them when opening a tab.
Each session chooses MP3, Ogg Opus or Original.
Use MP3 CBR values from 64 to 320 kbps and MP3 VBR levels V0 through V6.
Use 32 to 256 kbps in 16 kbps increments for Opus CBR and VBR.
Compare the whole-file average with the requested bitrate when the source codec and container match.
Use 240, 220, 190, 170, 160, 130 and 120 kbps as the respective estimates for V0 through V6.
Convert when the duration is unknown or the average exceeds the target.
Use the effective encoding in the stream URL and buffer key.

## Consequences

The browser can change the output of a playing track without interrupting other sessions.
When the URL changes, reload at the same time position and restore the prior play or pause state.
Seeking into a converted stream can delay resumption.
An unsupported original stops playback on the selected entry until the listener acts.
A browser that reconnects can refresh its library without polling.
