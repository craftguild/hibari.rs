# ADR 0003 — LAN discovery and private UI access

Accepted on 2026-12-28.

## Context

The home network has DLNA devices. A phone on a routed VPN needs a stable address for the server and a browser entry point.

## Decision

Bind the DLNA, playlist and Web UI listeners to IPv4 and IPv6 loopback by default.
Keep separate IPv4 and IPv6 sockets on each service port.
Use the addresses in `dlna.bind` and `ui.bind` to select each listener's IP families.
A wildcard address applies only to its own family.
A specific address limits the listener to that address.
Accept loopback addresses in `ui.bind`.

Derive the device description and media resource URLs from the local address of the accepted TCP connection.
The playlist uses relative media URLs.
Admin receives the current DLNA listener addresses through the status subscription, with manually usable URLs for non-scoped addresses.

Advertise the same MediaServer identity on each active multicast interface with an address served by a DLNA listener.
Allow an optional list of interface names to limit SSDP participation.
Use one multicast membership per interface and IP family.
Advertise one served IPv4 address per subnet on the interface and use the link-local address for IPv6.
Answer unicast searches from their local destination and use the most specific shared subnet for IPv4 multicast replies when available.
Use IPv6 scope IDs in socket operations, peer identities and access records. Omit them from UPnP URLs.
Constrain event subscriptions and renderer description requests to the peer that supplied the URL and use the local address associated with that request.

Refresh the interface inventory during operation.
Track multicast membership and announcement deadlines in memory for each interface.
Record joins, departures and retry reasons in structured logs.
Retry socket and interface failures after one second and double the delay up to 60 seconds.
Remove departed interfaces and announce new or recovered interfaces immediately.
Keep the multicast membership when a joined interface changes its advertised addresses.
Reopen the family socket if it cannot leave a departed membership.
Keep the address inventory available when SSDP is disabled.

Build the ContentDirectory hierarchy from the catalog.
Include every configured root and only those subfolders with media in their subtree.
Derive each folder ID from the configured root and the relative path so that identically named roots stay distinct.
Return immediate folders and items in each browse page and report the same parent IDs and child counts in metadata.
List folders before items by default and sort the combined list by title when requested.
Start conversion when a client requests a media resource.

Relay browser requests to the server over a user-owned Unix socket. Use an HTTPS reverse proxy on the same host for remote browser access. Keep administration routes on the private listener.
Relay GraphQL subscriptions over the same Unix socket using the graphql-transport-ws protocol.
Require a matching browser origin on upgrades and check the forwarded HTTPS scheme for a reverse proxy.

Serve a read-only M3U playlist at `/library.m3u` on both listeners for clients that open a URL directly. Use the first DLNA resource for each catalog item and resolve media links relative to the playlist URL. This keeps each stream on the origin selected by the client.
Serve DLNA and playlist media under `/media/` and browser queue media under `/player/media/` on the private UI.
The Admin Playlist setting controls DLNA and M3U on both listeners and persists in `delivery.toml` in the Hibari configuration directory.
With the setting off, convert the full track before serving ranges that need an exact size. Requests without a range can stream during conversion.
With the setting on, stream converted audio from the beginning for every request and advertise that byte seeking is unavailable. Direct delivery of original files continues to support ranges.

Record each HTTP request once at the public-facing listener that accepted it.
Generate a fresh `request_id` there and discard any client-supplied `x-hibari-request-id` header.
The UI passes the new ID to the server over the Unix socket without creating a second access record.
Use the TCP peer for `remote_addr` and ignore forwarded addresses.
Record the nginx combined fields separately, using `-` for unavailable values.
Include the query string in `request` and preserve the local time offset in `time_local`.
Exclude authorization headers, cookies, request bodies and WebSocket messages.

Count the body bytes consumed by the HTTP layer and record the elapsed time when the response finishes, fails or is dropped.
Record zero body bytes for HEAD and for a WebSocket upgrade, which ends at the handshake.
Use status 499 for a disconnect before a response is available.

Write one JSON object per line to standard output from a dedicated writer thread.
Drain pending lines on orderly shutdown and leave storage and rotation to the caller.
Application events declare their `kind` explicitly and use `target` to identify the source.
Log application events at INFO and above and dependency events at WARN and above.

## Consequences

The network controls access to the unauthenticated DLNA listener. A phone needs a route to the advertised address and a DLNA client that accepts a device URL. The UI reports discovered renderers separately from HTTP requests. External controllers manage their renderers.
Admin includes the listening interface for link-local addresses.
