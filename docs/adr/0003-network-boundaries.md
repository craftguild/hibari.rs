# ADR 0003 — LAN discovery and private UI access

Accepted on 2026-12-28.

## Context

The home network has DLNA devices. A phone on a routed VPN needs a stable address for the server and a browser entry point.

## Decision

Advertise a MediaServer over SSDP on the selected IPv4 interface. Provide a device description, ContentDirectory and ConnectionManager on the LAN port. Use the advertised LAN address for manual registration and media URLs.

Prefer the configured advertising address, then a specific bind address, then the address selected by the multicast route.
Start the library and private endpoint while waiting for an address.
Publish the selected address to SSDP, the device description, media resources and Admin from one shared value.
Notify subscribers when the address changes or becomes unavailable.
Retry failed socket setup, group membership, sends and receives after one second.
Double the delay after each failure up to 60 seconds and select the automatic address again on each retry.
Advertise immediately on recovery and reset the delay after a successful announcement.
Stop retries on shutdown.
With discovery disabled, resolve the address for manual access without sending or receiving SSDP traffic.

Build the ContentDirectory hierarchy from the catalog.
Include every configured root and only those subfolders with media in their subtree.
Derive each folder ID from the configured root and the relative path so that identically named roots stay distinct.
Return immediate folders and items in each browse page and report the same parent IDs and child counts in metadata.
List folders before items by default and sort the combined list by title when requested.
Start conversion when a client requests a media resource.

Bind the UI to IPv4 loopback and relay browser requests to the server over a user-owned Unix socket. Use an HTTPS reverse proxy on the same host for remote browser access. Keep administration routes on the private listener.
Relay GraphQL subscriptions over the same Unix socket using the graphql-transport-ws protocol.
Require a matching browser origin on upgrades and check the forwarded HTTPS scheme for a reverse proxy.

Serve a read-only M3U playlist at `/library.m3u` on both listeners for clients that open a URL directly. Use the first DLNA resource for each catalog item and resolve media links relative to the playlist URL. This keeps each stream on the origin selected by the client.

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
Admin shows Unavailable for the device and playlist addresses until an address is selected.
