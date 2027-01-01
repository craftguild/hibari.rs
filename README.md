<h1 align="center">hibari.rs</h1>

<p align="center">
  <a href="https://github.com/Essk/ai-contribution-level">
    <img src="https://raw.githubusercontent.com/Essk/ai-contribution-level/main/badges/level-3.svg" alt="AI Contribution Level 3">
  </a>
</p>

hibari serves music and video from a home library to DLNA devices and web browsers.
It indexes local folders and mounted storage and can convert FLAC and other audio to MP3 or Opus as you listen.
The Rust executable includes the audio codecs and a browser player with a queue, crossfade and a ten-band equalizer.

![The hibari.rs Library with a folder tree, album and artist columns, and a track playing in the bottom bar.](docs/images/library.png)

Playback in a sample library with synthetic audio and fictional track details.

## Quick start

Install the latest release in `~/.local/bin`.

```sh
curl -fsSL https://raw.githubusercontent.com/craftguild/hibari.rs/main/scripts/install.sh | sh
```

Put a FLAC file in `~/Music` before the first start, or set `directories` in `~/.config/hibari/config.toml`.
Start the server in one terminal.

```sh
~/.local/bin/hibari server
```

In a second terminal, run `~/.local/bin/hibari ui`.
Open the URL shown in the `UI listening` log and select a track.
Select **Admin** in the upper right to view the scan status and DLNA endpoints.
Press Ctrl-C in each terminal to stop the services.

## System requirements

Prebuilt binaries support macOS on Apple silicon and Linux x86_64 with glibc.
The installer needs `curl` and either `shasum` or `sha256sum`.
The executable needs a writable home directory and readable media directories.
The server needs at least one of IPv4 and IPv6 and a private Unix socket.
The UI uses a browser with audio or video playback support.
No separate codec installation is required.
DLNA and playlists listen on loopback by default. They serve media without authentication when enabled on a LAN.

## Build requirements

Use Rust 1.95.0, a C compiler, CMake 3.31, Git, Python 3, Make, Node.js 24, npm and tokei 15.0.0.
The Rust toolchain configuration includes the `wasm32-unknown-unknown` target for the equalizer.
The pinned CraftGuild engine supports macOS arm64 and Linux x86_64 GNU hosts.
`make setup` fetches the locked dependencies, generates the TypeScript client and prepares Chromium for the browser tests.
Run `make tools` and `make contracts` after changing the GraphQL schema or browser operations.
The Rust contract is generated from the same schema and included in the repository.

Build from a checkout and install the binary in `~/.local/bin`.

```sh
make setup
make build
make install PREFIX="$HOME/.local"
```

The binary is at `target/<target-triple>/release/hibari`.

Run `make check` for the Rust and browser tests, lint and size checks.
The dual-stack network tests use both IPv4 and IPv6 loopback.
Run `make acceptance` to exercise the selected binary with an isolated home directory and an empty executable search path.

## Usage

- `hibari server` watches the configured folders, maintains the SQLite index and serves DLNA clients.
- `hibari ui` starts the browser player on loopback. Use the same account for both commands.
- `hibari sbom` prints the embedded CycloneDX JSON. `hibari licenses` prints the codec and Web UI notices.

### Configuration

The first start creates `~/.config/hibari/config.toml`. The same directory holds `library.sqlite3`, the server lock and the private socket.
Set only the values you want to change and restart the services.
Keep shared settings above the service tables.

| Shared setting | Default | Meaning |
| --- | --- | --- |
| `directories` | Existing `~/Music` and `~/Movies` | Non-overlapping absolute paths to scan recursively. |
| `scan_seconds` | `300` | Reconciliation interval in seconds, from 1 to 86400. |
| `audio` | `"mp3"` | DLNA and Playlist audio format and initial browser preference. Use `"mp3"` at 192 kbps, `"opus"` at 128 kbps or `"original"`. |
| `buffer_mib` | `256` | Server-side media buffer limit in MiB, from 1 to 4096. |

| Setting in `[dlna]` | Default | Meaning |
| --- | --- | --- |
| `name` | `"hibari"` | Non-blank, single-line name for the DLNA server and its root folder. |
| `bind` | Loopback | DLNA IP addresses. Use a list of local addresses, `"0.0.0.0"` for all IPv4 addresses or `"::"` for all IPv6 addresses. |
| `port` | `8200` | DLNA HTTP port. |
| `interfaces` | All eligible interfaces | Interface names to use for SSDP. The HTTP listener addresses come from `bind`. |
| `discovery` | `true` | Advertise the server, answer SSDP searches and discover renderers. |

| Setting in `[ui]` | Default | Meaning |
| --- | --- | --- |
| `bind` | Loopback | A list of loopback IP addresses for the Web UI. Use `["::1"]` for IPv6 only. |
| `port` | `8201` | Web UI HTTP port. |

Each listener uses the IP families of the addresses in its `bind` list.
When `bind` is omitted, the service uses both `127.0.0.1` and `::1` where available.
Every explicitly listed address must be available when the service starts.

```toml
directories = ["/Volumes/Music", "/Volumes/Videos"]
audio = "mp3"

[dlna]
bind = ["192.168.1.20"]
name = "Living Room"

[ui]
port = 8201
```

The server watches changes and periodically checks for missed events. A missing or empty directory removes its items from the library. An interrupted scan keeps the previous index. The next scan picks up files that return after a mount reconnects.

### Mounting S3 buckets and NFS shares

Mount the storage on the host before starting `hibari server`.
For an S3 bucket, use a filesystem client such as [rclone mount](https://rclone.org/commands/rclone_mount/).
For an NFS share, use your operating system's NFS client.
A read-only mount is sufficient.

Add the absolute paths of the mounted folders to `directories` in `~/.config/hibari/config.toml`.
Keep any local folders you want to index in the same list.

```toml
directories = ["/mnt/s3/music", "/mnt/nfs/videos"]
```

Replace the example paths with your mount points and make sure the server account can read the files.
Start the server and open the Web UI to browse the folders after the first scan.

### DLNA and playlists

To enable DLNA on your network, add your LAN address to `bind` in `[dlna]` and restart `hibari server`.
Use `bind = ["0.0.0.0", "::"]` to listen on all IPv4 and IPv6 addresses.
For IPv6 discovery with a specific bind, include the link-local address with its interface name, such as `"fe80::1234%en0"`.
Restart the server if that interface is recreated.
Use your DLNA client's UPnP browser to find the server by name on the local network.
For manual registration, copy the **DLNA device URL** for an IPv4 or non-link-local IPv6 endpoint from Admin.
For supported videos, the server offers the original video and a separate audio stream that the client can select.

Copy the **Playlist** address for the same endpoint to use it in a player that accepts M3U URLs.
The Web UI also serves the playlist at `/library.m3u`.
The playlist uses relative links to the same server. Audio uses the configured profile when supported. Video and unsupported audio use the original file.
Reopen the playlist after changes to the library.

### Logs

Both commands write one JSON object per line to standard output.
To save the logs, run these commands in separate terminals.

```sh
hibari server >> server.jsonl
hibari ui >> ui.jsonl
```

Filter by `kind` for access, playback, transcoding or prefetch events.
The `component` field identifies the command.
By default, hibari logs every HTTP request and application events at INFO or higher.
Dependencies log at WARN or higher.

Each access record includes the TCP peer address and the full request line, including query parameters.
For a local reverse proxy, the peer is `127.0.0.1` or `::1`.
Keep the log files private because media URLs can include session and queue IDs.
The access log omits authorization headers, cookies, request bodies and WebSocket messages.

```json
{"timestamp":"2026-12-31T04:48:48.571Z","level":"INFO","component":"server","kind":"access","event":"finished","message":"HTTP request","target":"hibari::http::access","request_id":"f2d9233b-38dc-45cc-a669-6cb8e6601bac","remote_addr":"127.0.0.1","remote_user":"-","time_local":"31/Dec/2026:13:48:48 +0900","request":"GET /library.m3u HTTP/1.1","status":200,"body_bytes_sent":93,"http_referer":"-","http_user_agent":"node","duration_ms":0,"range":"-","outcome":"completed"}
```

For a media request, match its `request_id` to the server's `media` response event.
Follow the `transcode_id` or `prefetch_id` in that event to see how the server prepared the bytes.
See the [network](docs/adr/0003-network-boundaries.md) and [playback](docs/adr/0004-playback-on-slow-storage.md) decisions for details.

## Known limitations

- Video playback uses the original file. The browser or DLNA renderer must support its codecs.
- The server can prepare a queue ahead of playback only when it knows the order. External DLNA apps control their own queues.
- A DLNA client can request the full byte range to enable seeking. The first request may wait for conversion to finish so the server can report the exact size. Seeking outside the buffer can trigger another conversion.
- The browser uses Media Source or a service worker when available to reuse prepared prefixes. Lock-screen controls depend on the browser.
- EQ requires WebAssembly and AudioWorklet on HTTPS or loopback. If initialization fails, playback uses the browser's normal audio output.
- When a device interrupts the audio context, the player pauses and tries to resume from the same position. Select **Play** if the browser requires a gesture.
- S3 requires a mounted filesystem. Direct bucket access is outside the current scope.

## License

The application is available under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE).
The MP3 bindings use LGPL-3.0, Opus uses BSD-3-Clause and Symphonia uses MPL-2.0.
React, React DOM, Scheduler, graphql-ws and Tailwind CSS use MIT. Lucide includes ISC and MIT notices. IBM Plex Sans and IBM Plex Sans JP use OFL-1.1.
Run `hibari licenses` for the bundled notices and `hibari sbom` for the locked components.

### Codec sources and rebuilding

Distribute the corresponding application and component sources, notices and build instructions with the executable.
Use the matching Cargo.lock and the original source archives for [mp3lame-encoder 0.3.0](https://crates.io/api/v1/crates/mp3lame-encoder/0.3.0/download), [mp3lame-sys 0.2.0](https://crates.io/api/v1/crates/mp3lame-sys/0.2.0/download), [opus 0.3.1](https://crates.io/api/v1/crates/opus/0.3.1/download), [audiopus_sys 0.2.2](https://crates.io/api/v1/crates/audiopus_sys/0.2.2/download) and [Symphonia 0.6.1](https://github.com/pdeljanov/Symphonia/tree/v0.6.1).

To rebuild with a modified LAME library, extract the native source archive into `vendor/mp3lame-sys-0.2.0`, edit it and add this entry to Cargo.toml.

```toml
[patch.crates-io]
mp3lame-sys = { path = "vendor/mp3lame-sys-0.2.0" }
```

Run `cargo update -p mp3lame-sys`, then `make setup`, `make build` and `make acceptance`.
