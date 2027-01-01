use crate::http::access::{REQUEST_ID, RequestId};
use axum::{
    Extension,
    extract::{
        State, WebSocketUpgrade,
        ws::{CloseFrame, Message, WebSocket},
    },
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use futures_util::{SinkExt, StreamExt};
use std::{net::SocketAddr, path::PathBuf, sync::Arc, time::Duration};
use tokio::{net::UnixStream, sync::watch, time::timeout};
use tokio_tungstenite::{
    WebSocketStream, client_async_with_config,
    tungstenite::{
        Message as Remote,
        client::IntoClientRequest,
        protocol::{CloseFrame as RemoteClose, WebSocketConfig},
    },
};

const PROTOCOL: &str = "graphql-transport-ws";
const LIMIT: usize = 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone)]
pub(super) struct Relay {
    pub client: reqwest::Client,
    pub socket: PathBuf,
    pub addresses: Arc<[SocketAddr]>,
    pub shutdown: watch::Receiver<bool>,
}

pub(super) fn allowed(headers: &HeaderMap, addresses: &[SocketAddr], websocket: bool) -> bool {
    let Some(host) = headers.get(header::HOST).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    if headers.get_all(header::HOST).iter().count() != 1
        || headers.get_all(header::ORIGIN).iter().count() > 1
        || headers
            .get("sec-fetch-site")
            .is_some_and(|v| v != "same-origin" && v != "none")
    {
        return false;
    }
    let local = host
        .parse::<SocketAddr>()
        .or_else(|_| format!("{host}:80").parse())
        .is_ok_and(|addr| addresses.contains(&addr))
        || addresses.first().is_some_and(|addr| {
            (addr.port() == 80 && host == "localhost")
                || host == format!("localhost:{}", addr.port())
        });
    let remote = headers
        .get("x-forwarded-proto")
        .is_some_and(|v| v == "https")
        && headers.get("x-forwarded-host").is_none_or(|v| v == host);
    if !local && !remote {
        return false;
    }
    match headers.get(header::ORIGIN) {
        Some(origin) => {
            let (scheme, default_port) = if remote {
                ("https", ":443")
            } else {
                ("http", ":80")
            };
            let host = host.strip_suffix(default_port).unwrap_or(host);
            origin.as_bytes() == format!("{scheme}://{host}").as_bytes()
        }
        None => !websocket,
    }
}

pub(super) async fn upgrade(
    State(relay): State<Relay>,
    Extension(id): Extension<RequestId>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    if !allowed(&headers, &relay.addresses, true) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let ws = ws.protocols([PROTOCOL]);
    if ws.selected_protocol().is_none() {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let Ok(Ok(upstream)) = timeout(TIMEOUT, connect(&relay.socket, id)).await else {
        return StatusCode::BAD_GATEWAY.into_response();
    };
    ws.max_frame_size(65536)
        .max_message_size(65536)
        .write_buffer_size(0)
        .max_write_buffer_size(LIMIT + 1024)
        .on_upgrade(move |browser| bridge(browser, upstream, relay.shutdown))
}

async fn connect(
    path: &std::path::Path,
    id: RequestId,
) -> anyhow::Result<WebSocketStream<UnixStream>> {
    let mut request = "ws://localhost/graphql".into_client_request()?;
    request
        .headers_mut()
        .insert(REQUEST_ID, id.0.to_string().parse()?);
    request
        .headers_mut()
        .insert("sec-websocket-protocol", PROTOCOL.parse()?);
    request
        .headers_mut()
        .insert("x-chigiri-preflight", "1".parse()?);
    let config = WebSocketConfig::default()
        .write_buffer_size(0)
        .max_write_buffer_size(LIMIT + 1024)
        .max_message_size(Some(LIMIT))
        .max_frame_size(Some(LIMIT));
    let stream = UnixStream::connect(path).await?;
    let (upstream, response) = client_async_with_config(request, stream, Some(config)).await?;
    anyhow::ensure!(
        response
            .headers()
            .get("sec-websocket-protocol")
            .is_some_and(|v| v == PROTOCOL),
        "unexpected subprotocol"
    );
    Ok(upstream)
}

async fn bridge(
    browser: WebSocket,
    upstream: WebSocketStream<UnixStream>,
    mut shutdown: watch::Receiver<bool>,
) {
    if *shutdown.borrow() {
        return;
    }
    let (mut browser_write, mut browser_read) = browser.split();
    let (mut server_write, mut server_read) = upstream.split();
    let to_server = async {
        while let Some(Ok(message)) = browser_read.next().await {
            let message = match message {
                Message::Text(text) => Remote::Text(text.as_str().into()),
                Message::Binary(bytes) => Remote::Binary(bytes),
                Message::Close(frame) => Remote::Close(frame.map(|f| RemoteClose {
                    code: f.code.into(),
                    reason: f.reason.as_str().into(),
                })),
                // Each socket handles its own control frames.
                Message::Ping(_) | Message::Pong(_) => continue,
            };
            let close = message.is_close();
            if !matches!(
                timeout(TIMEOUT, server_write.send(message)).await,
                Ok(Ok(()))
            ) || close
            {
                break;
            }
        }
    };
    let to_browser = async {
        while let Some(Ok(message)) = server_read.next().await {
            let message = match message {
                Remote::Text(text) => Message::Text(text.as_str().into()),
                Remote::Binary(bytes) => Message::Binary(bytes),
                Remote::Close(frame) => Message::Close(frame.map(|f| CloseFrame {
                    code: f.code.into(),
                    reason: f.reason.as_str().into(),
                })),
                Remote::Frame(_) | Remote::Ping(_) | Remote::Pong(_) => continue,
            };
            let close = matches!(message, Message::Close(_));
            if !matches!(
                timeout(TIMEOUT, browser_write.send(message)).await,
                Ok(Ok(()))
            ) || close
            {
                break;
            }
        }
    };
    tokio::select! {
        _ = shutdown.changed() => {}
        _ = to_server => {}
        _ = to_browser => {}
    }
}

#[cfg(test)]
mod tests;
