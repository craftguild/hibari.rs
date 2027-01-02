use crate::{
    config::Config,
    http::access::{self, REQUEST_ID, RequestId},
    net,
    server::shutdown,
};
use anyhow::Result;
use axum::{
    Extension, Router,
    body::Body,
    extract::{Path, Request, State},
    http::{StatusCode, header},
    middleware,
    response::{IntoResponse, Response},
    routing::{get, post},
};

mod socket;

pub async fn serve(config: Config) -> Result<()> {
    let client = reqwest::Client::builder()
        .unix_socket(config.socket())
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let listeners = net::listen(net::ui_bindings(&config.ui)?, config.ui.port)?;
    let addresses = listeners
        .iter()
        .map(tokio::net::TcpListener::local_addr)
        .collect::<std::io::Result<Vec<_>>>()?;
    let (stop, shutdown_rx) = tokio::sync::watch::channel(false);
    let relay = socket::Relay {
        client,
        addresses: addresses.clone().into(),
        socket: config.socket(),
        shutdown: shutdown_rx,
    };
    let app = Router::new()
        .route(
            "/",
            get(|| async {
                asset(
                    "text/html; charset=utf-8",
                    include_str!("../web/index.html"),
                )
            }),
        )
        .route(
            "/style.css",
            get(|| async { asset("text/css", include_str!("../.generated/style.css")) }),
        )
        .route(
            "/app.js",
            get(|| async { asset("text/javascript", include_str!("../.generated/app.js")) }),
        )
        .route(
            "/eq-worklet.js",
            get(|| async {
                asset(
                    "text/javascript",
                    include_str!("../.generated/eq-worklet.js"),
                )
            }),
        )
        .route(
            "/eq.wasm",
            get(|| async {
                (
                    [
                        (header::CONTENT_TYPE, "application/wasm"),
                        (header::CACHE_CONTROL, "no-cache"),
                    ],
                    &include_bytes!("../.generated/eq.wasm")[..],
                )
            }),
        )
        .route(
            "/ibm-plex-sans.woff2",
            get(|| async {
                (
                    [
                        (header::CONTENT_TYPE, "font/woff2"),
                        (header::CACHE_CONTROL, "no-cache"),
                    ],
                    &include_bytes!("../.generated/ibm-plex-sans.woff2")[..],
                )
            }),
        )
        .route("/fonts/{name}", get(font))
        .route(
            "/media-worker.js",
            get(|| async { asset("text/javascript", include_str!("../web/media-worker.js")) }),
        )
        .route("/graphql", post(proxy).get(socket::upgrade))
        .route("/library.m3u", get(proxy))
        .route("/cover/{id}/{version}", get(proxy))
        .route("/media/{id}/{version}/{profile}", get(proxy))
        .route("/player/media/{id}/{version}/{profile}", get(proxy))
        .layer(middleware::from_fn(access::external))
        .with_state(relay);
    for addr in addresses {
        crate::logging::record!(INFO, Service, "listening", url=%net::base(addr), "UI listening");
    }
    let result = tokio::select! {
        result = net::serve(listeners, app) => result,
        result = shutdown() => result,
    };
    stop.send_replace(true);
    result
}

async fn font(Path(name): Path<String>) -> Response {
    let name = name.as_str();
    let bytes: Option<&'static [u8]> = include!(concat!(env!("OUT_DIR"), "/fonts.rs"));
    match bytes {
        Some(bytes) => (
            [
                (header::CONTENT_TYPE, "font/woff2"),
                (header::CACHE_CONTROL, "no-cache"),
            ],
            bytes,
        )
            .into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

fn asset(kind: &'static str, content: &'static str) -> Response {
    ([
        (header::CONTENT_TYPE,kind),
        (header::CONTENT_SECURITY_POLICY,"default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; media-src 'self' blob:; object-src 'none'; frame-ancestors 'none'; base-uri 'none'"),
        (header::CACHE_CONTROL,"no-cache"),
    ], content).into_response()
}

async fn proxy(
    State(relay): State<socket::Relay>,
    Extension(id): Extension<RequestId>,
    request: Request,
) -> Response {
    let (parts, body) = request.into_parts();
    if parts
        .headers
        .get("sec-fetch-site")
        .is_some_and(|value| value == "cross-site")
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    if parts.uri.path() == "/graphql" && !socket::allowed(&parts.headers, &relay.addresses, false) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut request = relay
        .client
        .request(parts.method, format!("http://localhost{}", parts.uri))
        .header(REQUEST_ID, id.0.to_string());
    for key in [header::RANGE, header::CONTENT_TYPE, header::ACCEPT] {
        if let Some(value) = parts.headers.get(&key) {
            request = request.header(key, value);
        }
    }
    let Ok(body) = axum::body::to_bytes(body, 2 * 1024 * 1024).await else {
        return StatusCode::PAYLOAD_TOO_LARGE.into_response();
    };
    let Ok(upstream) = request.body(body).send().await else {
        return (StatusCode::SERVICE_UNAVAILABLE, "Start hibari server").into_response();
    };
    let cache = upstream
        .headers()
        .get(header::CACHE_CONTROL)
        .cloned()
        .unwrap_or_else(|| header::HeaderValue::from_static("no-store"));
    let mut response = Response::builder()
        .status(upstream.status())
        .header(header::CACHE_CONTROL, cache);
    for key in [
        header::CONTENT_TYPE,
        header::CONTENT_RANGE,
        header::CONTENT_LENGTH,
        header::ACCEPT_RANGES,
        header::X_CONTENT_TYPE_OPTIONS,
        header::HeaderName::from_static("contentfeatures.dlna.org"),
        header::HeaderName::from_static("transfermode.dlna.org"),
    ] {
        if let Some(value) = upstream.headers().get(&key) {
            response = response.header(key, value);
        }
    }
    response
        .body(Body::from_stream(upstream.bytes_stream()))
        .unwrap()
}
