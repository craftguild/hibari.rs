# hibari.rs design overview

The Rust executable provides a DLNA media server and a browser player. The server watches configured storage, maintains the SQLite catalog, converts audio and serves media over HTTP. The UI runs on loopback and connects to the server through a private Unix socket.

## Web API

The private UI relays GraphQL queries and mutations over HTTP and subscriptions over WebSocket to Chigiri on the Unix socket.
The server publishes library and status revisions so the browser can refresh the visible page and open Admin dialog.
The schema generates both the Rust resolver contract and the TypeScript client.
Media, covers and playlists use HTTP.
DLNA, Playlist and the Web UI use IPv4 and IPv6 loopback by default.
A configured `dlna.bind` opens DLNA and playlists on the specified addresses.
Use `ui.bind` to select the loopback addresses for the Web UI.
Admin lists the addresses available on the listeners, and the status subscription reports changes as network interfaces appear and disappear.
Each DLNA response takes its URL from the local address of its TCP connection.
SSDP discovers clients and advertises the server on eligible LAN interfaces.

## Library

A successful scan reconciles one root and increments the library revision in the same transaction when items change. A missing root or a completed empty scan removes that root's items. A failed traversal retains the last successful index. A file version identifies its media URL and cached bytes. A single server owns the catalog and socket under an exclusive file lock.

SeaORM applies a named migration from frozen initial entities. The catalog and server identity persist across restarts. Subsequent schema changes use forward migrations.

The catalog records whether each file has a supported embedded cover. The next successful scan fills in unknown values from older catalogs. The private UI fetches the image by media ID and file version on demand.

DLNA clients can browse configured roots, including empty ones, and follow nested folders to their media.
Each browse request reads the catalog and returns one level of the tree.
The M3U playlist lists all items in a single sequence.

The browser switches between a folder tree and an artist list. Selecting a folder includes its descendants. The artist list groups items across sources by their trimmed artist tag and puts items without a name under Unknown Artist. Each view remembers its selection. The browser requests children when a folder opens and loads artists in pages.
The media table shows title, album, artist, duration and original format on every screen.
Its columns scroll together horizontally while the page controls stay in place.
The default order is album, disc number, track number, title and media ID.
Click a column heading to cycle through ascending order, descending order and the default order.
The browser remembers the explicit sort selection and clears it when the listener restores the default.
The server sorts the full selection before paging it in groups of 50.
Selecting a track creates a queue in that order across all pages.
Sorting the table during playback affects the next selection.
Playback uses the current entry, its neighbors and bounded prefix targets.
The Queue button opens the current and upcoming entries in pages of 50.
Close the queue with the Queue button or the close button in its upper-right corner.
Right-click or press and hold a library row to open its menu.
Choose Add to Queue, File Information, Copy Title or Copy Title and Artist.
File Information shows the original file format, tags and codec details for each track.
The keyboard shortcut Shift+F10 opens the same menu.
Added tracks play in insertion order before the rest of the selection.
Use Add to Queue on a folder, artist or All Media to add every matching item in the default order.
The current search and Music Only filter apply across all pages.
With playback stopped, adding a group starts its first playable item and turns off shuffle.
Choose an upcoming entry to play it immediately or open its menu to remove that occurrence.
The queue count includes active entries in the current cycle and the current and pending manual additions.
Shuffle is available when another playable item is present.

Music Only excludes files with video tracks before counting, paginating and creating a queue. A playing video stays in the session header while the queue contains only music.
The video finishes normally and playback advances to the following song.

## Playback

A browser tab owns a playback session with an ordered queue and a current position.
Its audio preference selects MP3, Opus or original audio independently of other clients.
The browser seeks directly within buffered audio.
For an unbuffered position in a Media Source stream, it reopens the track with an exact length and applies the last requested position.
The player preserves the current queue, playback speed and play or pause state during this operation.
The player reloads at the current position when the selected output changes. The server gives current playback priority and adjusts upcoming prefixes using skip delays and stalls across sessions on the same root. The browser separately limits its downloaded prefixes. External DLNA clients control their own queues.

The playback bar spans the bottom of the viewport and the video area expands above it. The library ends above the player and adjusts to its measured height. The sidebar and media list scroll independently. Track titles use IBM Plex Sans and IBM Plex Sans JP at weight 600, with Japanese subsets loaded on demand.
The media list footer shows the number of matching items and the page controls when needed.

The browser can overlap two consecutive songs during automatic playback.
The new song becomes current when it starts, and the previous song fades out.
The browser applies one ten-band equalizer to the mixed audio. The portable Rust library owns the filters and presets.
The WebAssembly adapter disables automatic gain reduction and peak limiting. The browser keeps the listening preferences and runs the equalizer in an AudioWorklet.

DLNA, Playlist and the browser use one byte-range reader for music and video. The reader can seek directly in original files and can replay a conversion from the beginning when the requested bytes have left the buffer. Converted streams report their exact length only after a successful end of stream.

## Architecture decisions

- [Embedded audio codecs and original video](adr/0001-embedded-codecs.md)
- [Playback ownership and buffering](adr/0002-playback-sessions.md)
- [LAN discovery and private UI access](adr/0003-network-boundaries.md)
- [Playback on slow storage](adr/0004-playback-on-slow-storage.md)
- [Browser equalization and shared PCM processing](adr/0005-browser-equalization.md)
- [GraphQL and per-tab delivery settings](adr/0006-web-graphql.md)
