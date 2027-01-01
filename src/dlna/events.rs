use super::{directory, escaped, peer_url::PeerUrl};
use crate::{net::TcpConnection, server::App};
use axum::{
    extract::{ConnectInfo, Path, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode},
    response::{IntoResponse, Response},
};
use std::{
    collections::HashMap,
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use uuid::Uuid;

#[derive(Clone, Default)]
pub struct Events(Arc<Mutex<HashMap<String, Subscription>>>);

struct Subscription {
    service: String,
    address: SocketAddr,
    callback: PeerUrl,
    expires: Instant,
    revision: Option<i64>,
    sequence: u32,
}

fn value<'a>(headers: &'a HeaderMap, key: &str) -> &'a str {
    headers
        .get(key)
        .and_then(|header| header.to_str().ok())
        .unwrap_or_default()
}

pub async fn subscribe(
    State(app): State<App>,
    Path(service): Path<String>,
    ConnectInfo(connection): ConnectInfo<TcpConnection>,
    method: Method,
    headers: HeaderMap,
) -> Response {
    if !matches!(service.as_str(), "ContentDirectory" | "ConnectionManager") {
        return StatusCode::NOT_FOUND.into_response();
    }
    let mut address = connection.peer;
    address.set_port(0);
    let sid = value(&headers, "sid");
    let mut subscriptions = app.events.0.lock().unwrap();
    let timeout = value(&headers, "timeout")
        .split_once('-')
        .and_then(|(_, time)| time.parse().ok())
        .unwrap_or(1800_u64)
        .clamp(1, 1800);
    let expires = Instant::now() + Duration::from_secs(timeout);
    let id = if !sid.is_empty() {
        let Some(existing) = subscriptions
            .get_mut(sid)
            .filter(|s| s.address == address && s.service == service)
        else {
            return StatusCode::PRECONDITION_FAILED.into_response();
        };
        if method == "UNSUBSCRIBE" {
            subscriptions.remove(sid);
            return StatusCode::OK.into_response();
        }
        existing.expires = expires;
        sid.to_owned()
    } else {
        if method != "SUBSCRIBE" || !value(&headers, "nt").eq_ignore_ascii_case("upnp:event") {
            return StatusCode::PRECONDITION_FAILED.into_response();
        }
        let Some(callback) = value(&headers, "callback")
            .strip_prefix('<')
            .and_then(|s| s.strip_suffix('>'))
            .and_then(|s| PeerUrl::from_peer(s, address, connection.local?))
        else {
            return StatusCode::PRECONDITION_FAILED.into_response();
        };
        let id = format!("uuid:{}", Uuid::new_v4());
        subscriptions.insert(
            id.clone(),
            Subscription {
                service,
                address,
                callback,
                expires,
                revision: None,
                sequence: 0,
            },
        );
        id
    };
    (
        StatusCode::OK,
        [("SID", id), ("TIMEOUT", format!("Second-{timeout}"))],
    )
        .into_response()
}

pub async fn publish(app: &App) {
    let mut timer = tokio::time::interval(Duration::from_secs(1));
    loop {
        timer.tick().await;
        let library = app.catalog.snapshot();
        let mut subscriptions = app.events.0.lock().unwrap();
        subscriptions.retain(|_, sub| sub.expires > Instant::now());
        for (id, sub) in subscriptions.iter_mut() {
            if sub.revision == Some(library.revision) {
                continue;
            }
            sub.revision = Some(library.revision);
            let properties = if sub.service == "ContentDirectory" {
                format!(
                    "<e:property><SystemUpdateID>{}</SystemUpdateID></e:property>",
                    library.revision as u32
                )
            } else {
                format!(
                    "<e:property><SourceProtocolInfo>{}</SourceProtocolInfo></e:property><e:property><SinkProtocolInfo/></e:property><e:property><CurrentConnectionIDs>0</CurrentConnectionIDs></e:property>",
                    escaped(&directory::protocols(app, &library))
                )
            };
            let body = format!(
                r#"<e:propertyset xmlns:e="urn:schemas-upnp-org:event-1-0">{properties}</e:propertyset>"#
            );
            let mut headers = HeaderMap::new();
            headers.insert(
                "content-type",
                HeaderValue::from_static("text/xml; charset=utf-8"),
            );
            headers.insert("nt", HeaderValue::from_static("upnp:event"));
            headers.insert("nts", HeaderValue::from_static("upnp:propchange"));
            headers.insert(
                "sid",
                HeaderValue::from_str(id).expect("generated subscription ID"),
            );
            headers.insert("seq", HeaderValue::from(sub.sequence));
            sub.sequence = sub.sequence.wrapping_add(1).max(1);
            let callback = sub.callback.clone();
            tokio::spawn(async move {
                if let Err(error) = callback
                    .request(
                        Method::from_bytes(b"NOTIFY").expect("UPnP method"),
                        headers,
                        body.into(),
                        Duration::from_secs(4),
                        None,
                    )
                    .await
                {
                    crate::logging::record!(WARN, Dlna, "notification_failed", peer=%callback.target, source=%crate::net::peer_address(callback.source), reason=%error, "UPnP event delivery failed");
                }
            });
        }
    }
}
