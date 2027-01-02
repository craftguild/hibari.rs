use crate::{catalog::scan, codec, net::peer_address, playback, server::App};
use axum::{
    Extension,
    body::Body,
    extract::{ConnectInfo, Path, Query, State},
    http::{HeaderMap, Method, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use uuid::Uuid;

pub(crate) mod access;
mod range;
#[cfg(test)]
mod tests;

#[derive(Default, Clone)]
pub struct Peers {
    entries: Arc<Mutex<HashMap<String, Peer>>>,
    changes: crate::updates::Changes,
}

#[derive(Clone, Serialize)]
pub struct Peer {
    pub name: String,
    pub address: String,
    pub role: &'static str,
    #[serde(skip)]
    seen: Instant,
    #[serde(skip)]
    expires: Duration,
    #[serde(skip)]
    retained: Option<Arc<playback::buffer::Lease>>,
    pub active: usize,
}

struct Connection(Peers, String);

impl Drop for Connection {
    fn drop(&mut self) {
        if let Some(peer) = self.0.entries.lock().unwrap().get_mut(&self.1) {
            peer.active -= 1;
            peer.seen = Instant::now();
            self.0.changes.mark();
        }
    }
}

impl Peers {
    pub(crate) fn new(changes: crate::updates::Changes) -> Self {
        Self {
            entries: Default::default(),
            changes,
        }
    }

    fn record(
        &self,
        key: String,
        name: String,
        address: String,
        role: &'static str,
        expires: Duration,
        active: bool,
    ) {
        let mut peers = self.entries.lock().unwrap();
        let previous = peers.remove(&key);
        let current = previous.as_ref().map_or(0, |peer| peer.active);
        peers.insert(
            key,
            Peer {
                name,
                address,
                role,
                seen: Instant::now(),
                expires,
                retained: previous.and_then(|peer| peer.retained),
                active: current + usize::from(active),
            },
        );
        self.changes.mark();
    }

    pub fn discovered(&self, key: String, name: String, address: SocketAddr, expires: Duration) {
        self.record(key, name, peer_address(address), "renderer", expires, false);
    }

    pub fn remove(&self, key: &str) {
        if self.entries.lock().unwrap().remove(key).is_some() {
            self.changes.mark();
        }
    }

    pub fn client(&self, addr: SocketAddr, headers: &HeaderMap, streaming: bool) -> String {
        let name = headers
            .get(header::USER_AGENT)
            .and_then(|h| h.to_str().ok())
            .unwrap_or("DLNA")
            .chars()
            .take(150)
            .collect::<String>();
        let address = peer_address(addr);
        let key = format!("{address}/{name}");
        self.record(
            key.clone(),
            name,
            address,
            "client",
            Duration::from_secs(90),
            streaming,
        );
        key
    }

    pub fn expire(&self) {
        let mut peers = self.entries.lock().unwrap();
        let count = peers.len();
        peers.retain(|_, peer| peer.active > 0 || peer.seen.elapsed() < peer.expires);
        if count != peers.len() {
            self.changes.mark();
        }
    }

    pub(crate) fn list(&self) -> Vec<Peer> {
        self.entries.lock().unwrap().values().cloned().collect()
    }
}

pub async fn cover(
    State(app): State<App>,
    Path((id, version)): Path<(String, String)>,
) -> Response {
    let library = app.catalog.snapshot();
    let Some(item) = library
        .items
        .get(&id)
        .filter(|item| item.version == version && item.has_cover == Some(true))
        .cloned()
    else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let image = tokio::task::spawn_blocking(move || {
        let file = scan::open(&item)?;
        codec::cover(file, std::path::Path::new(&item.path))
    })
    .await;
    match image {
        Ok(Ok(Some((mime, data)))) => (
            [
                (header::CONTENT_TYPE, mime),
                (header::CACHE_CONTROL, "private, max-age=86400"),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            ],
            data,
        )
            .into_response(),
        Ok(Ok(None)) => StatusCode::NOT_FOUND.into_response(),
        Ok(Err(error)) => {
            crate::logging::record!(WARN, Media, "cover_failed", media_id=id, reason=%error, "cover unavailable");
            StatusCode::NOT_FOUND.into_response()
        }
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

type Resource = (String, String, String);

enum Client {
    Browser(Slice),
    External(Option<SocketAddr>),
}

pub(crate) fn external_seekable(start_immediately: bool, media: playback::Media<'_>) -> bool {
    !start_immediately || media.direct_size().is_some()
}

#[derive(Default, Deserialize)]
pub struct Slice {
    #[serde(default)]
    start: usize,
    #[serde(default)]
    seekable: bool,
    length: Option<usize>,
    session: Option<Uuid>,
    queue: Option<Uuid>,
    index: Option<usize>,
}

pub async fn browser_media(
    State(app): State<App>,
    Extension(request): Extension<access::RequestId>,
    Path(resource): Path<Resource>,
    Query(slice): Query<Slice>,
    method: Method,
    headers: HeaderMap,
) -> Response {
    media(
        &app,
        resource,
        method,
        headers,
        Client::Browser(slice),
        request.0,
    )
    .await
}

pub async fn external_media(
    State(app): State<App>,
    Extension(request): Extension<access::RequestId>,
    Path(resource): Path<Resource>,
    connection: Option<Extension<ConnectInfo<crate::net::TcpConnection>>>,
    method: Method,
    headers: HeaderMap,
) -> Response {
    let remote = connection.map(|Extension(ConnectInfo(connection))| connection.peer);
    media(
        &app,
        resource,
        method,
        headers,
        Client::External(remote),
        request.0,
    )
    .await
}

async fn media(
    app: &App,
    (id, version, profile): Resource,
    method: Method,
    headers: HeaderMap,
    client: Client,
    request_id: Uuid,
) -> Response {
    let library = app.catalog.snapshot();
    let Some(item) = library
        .items
        .get(&id)
        .filter(|item| item.version == version)
    else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Ok(encoding) = profile.parse::<codec::Encoding>() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let media = playback::Media::new(item, encoding);
    if !media.available() {
        return StatusCode::UNSUPPORTED_MEDIA_TYPE.into_response();
    }
    let external = matches!(client, Client::External(_));
    let (slice, remote) = match client {
        Client::Browser(slice) => (slice, None),
        Client::External(remote) => {
            if !media.advertised(app.config.audio) {
                return StatusCode::NOT_FOUND.into_response();
            }
            let seekable = external_seekable(app.delivery.start_immediately(), media);
            (
                Slice {
                    seekable,
                    ..Slice::default()
                },
                remote,
            )
        }
    };
    let immediate = external && !slice.seekable;
    let capacity = app.config.buffer_bytes();
    let header = headers
        .get(header::RANGE)
        .filter(|_| method == Method::GET && !immediate);
    let mut delivery = playback::traffic::Delivery::new(
        app.playback.cache.traffic.clone(),
        id,
        remote.is_some(),
        request_id,
    );
    if slice.session.is_some() || slice.queue.is_some() || slice.index.is_some() {
        return range::prefix(&app.playback, media, header, slice, delivery).await;
    }
    let transfer = match range::prepare(
        &app.playback.cache,
        media,
        header,
        &slice,
        capacity,
        request_id,
    )
    .await
    {
        Ok(transfer) => transfer,
        Err(response) => return response,
    };
    let range::Transfer {
        bytes,
        size,
        partial,
        lease,
    } = transfer;
    let (start, limit) = (bytes.start, bytes.end);
    let seekable = !immediate && (slice.seekable || size.is_some());
    let mut response = Response::builder()
        .status(if partial {
            StatusCode::PARTIAL_CONTENT
        } else {
            StatusCode::OK
        })
        .header(header::CONTENT_TYPE, media.mime())
        .header("transferMode.dlna.org", "Streaming")
        .header(
            "contentFeatures.dlna.org",
            crate::dlna::features(encoding.profile(), seekable),
        );
    if external {
        response = response.header(header::CACHE_CONTROL, "no-store");
    }
    if immediate {
        response = response.header(header::ACCEPT_RANGES, "none");
    } else if seekable || partial {
        response = response.header(header::ACCEPT_RANGES, "bytes");
    }
    if size.is_some() || partial {
        response = response.header(header::CONTENT_LENGTH, limit - start);
    }
    if partial {
        let total = size.map_or_else(|| "*".into(), |size| size.to_string());
        response = response.header(
            header::CONTENT_RANGE,
            format!("bytes {start}-{}/{total}", limit - 1),
        );
    }
    if method == Method::HEAD {
        // An empty body would make Axum infer a zero length for an unmeasured stream.
        let body = futures_util::stream::empty::<std::io::Result<bytes::Bytes>>();
        return response.body(Body::from_stream(body)).unwrap();
    }
    let ahead = if remote.is_some() {
        capacity.min(512_000)
    } else {
        32768
    };
    let origin =
        playback::buffer::Origin::Request(request_id, if start == 0 { "stream" } else { "range" });
    let mut lease = lease.unwrap_or_else(|| app.playback.cache.stream(media, bytes, ahead, origin));
    let first = lease.next(start, limit, ahead).await;
    delivery.attach(&lease);
    let first = match first {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return range::unsatisfiable(lease.length()),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let connection = remote.map(|addr| {
        let key = app.peers.client(addr, &headers, true);
        if start == 0 {
            // VLC can request the tail after the first response has already finished.
            let retained = size
                .filter(|length| {
                    partial && media.direct_size().is_none() && lease.length() == Some(*length)
                })
                .map(|length| Arc::new(app.playback.cache.reserve(media, 0..length, origin)));
            if let Some(peer) = app.peers.entries.lock().unwrap().get_mut(&key) {
                peer.retained = retained;
            }
        }
        Connection(app.peers.clone(), key)
    });
    let stream = futures_util::stream::try_unfold(
        (lease, start, Some(first), connection, delivery),
        move |(mut lease, offset, first, connection, mut delivery)| async move {
            let bytes = if let Some(bytes) = first {
                Some(bytes)
            } else {
                lease.next(offset, limit, ahead).await?
            };
            Ok::<_, std::io::Error>(bytes.map(|bytes| {
                let next = offset + bytes.len();
                delivery.attach(&lease);
                delivery.sent(bytes.len());
                (bytes, (lease, next, None, connection, delivery))
            }))
        },
    );
    response.body(Body::from_stream(stream)).unwrap()
}
