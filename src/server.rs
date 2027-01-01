use crate::{
    catalog::{Catalog, scan},
    config::Config,
    dlna, graphql, http,
    playback::Playback,
    updates::Changes,
};
use anyhow::Result;
use axum::{Router, middleware, routing::get};
use std::{net::SocketAddr, sync::Arc, time::Duration};
use tokio::net::{TcpListener, UnixListener};

#[derive(Clone)]
pub struct App {
    pub catalog: Catalog,
    pub config: Arc<Config>,
    pub playback: Playback,
    pub status: scan::Status,
    pub peers: http::Peers,
    pub events: dlna::events::Events,
    pub(crate) address: dlna::discovery::Address,
    pub updates: tokio::sync::watch::Receiver<u64>,
}

impl App {
    pub fn base(&self) -> Option<String> {
        self.address.base()
    }
}

pub async fn serve(config: Config) -> Result<()> {
    let _lock = config.lock()?;
    let catalog = Catalog::open(&config.database()).await?;
    let lan = TcpListener::bind((config.bind, config.dlna_port)).await?;
    let port = lan.local_addr()?.port();
    let socket = config.socket();
    if socket.try_exists()? {
        use std::os::unix::fs::FileTypeExt;
        anyhow::ensure!(
            std::fs::symlink_metadata(&socket)?.file_type().is_socket(),
            "server.sock is not a socket"
        );
        std::fs::remove_file(&socket)?;
    }
    let internal = UnixListener::bind(&socket)?;
    let changes = Changes::default();
    let address = dlna::discovery::Address::new(&config, port, changes.clone());
    let (sender, updates) = tokio::sync::watch::channel(0);
    let state = App {
        updates,
        catalog,
        playback: Playback::new(config.buffer_bytes(), changes.clone()),
        status: scan::Status::new(changes.clone()),
        peers: http::Peers::new(changes.clone()),
        events: Default::default(),
        address,
        config: Arc::new(config),
    };
    let endpoint = graphql::endpoint(state.clone())?;
    let private = Router::new()
        .route_service("/graphql", chigiri_axum::service(endpoint.clone())?)
        .route("/library.m3u", get(dlna::playlist))
        .route("/cover/{id}/{version}", get(http::cover))
        .route("/media/{id}/{version}/{profile}", get(http::browser_media))
        .layer(middleware::from_fn(http::access::internal))
        .with_state(state.clone());
    let public = dlna::routes()
        .route("/media/{id}/{version}/{profile}", get(http::dlna_media))
        .layer(middleware::from_fn(http::access::external))
        .with_state(state.clone());
    if let Some(base) = state.base() {
        crate::logging::record!(INFO, Service, "listening", device_url=%format!("{base}/device.xml"), "server listening");
    } else {
        crate::logging::record!(
            INFO,
            Service,
            "listening",
            port,
            "server listening while waiting for a network address"
        );
    }
    let cleanup = async {
        let mut timer = tokio::time::interval(Duration::from_secs(15));
        let mut revisions = state.catalog.revisions();
        loop {
            tokio::select! {
                _ = timer.tick() => state.peers.expire(),
                _ = revisions.changed() => {}
            }
            state.playback.expire(&state.catalog);
        }
    };
    let result = tokio::select! {
        result = axum::serve(lan, public.into_make_service_with_connect_info::<SocketAddr>()) => result.map_err(Into::into),
        result = axum::serve(internal, private) => result.map_err(Into::into),
        result = scan::watch(state.catalog.clone(), (*state.config).clone(), state.status.clone()) => result,
        _ = changes.publish(state.catalog.clone(), sender) => Ok(()),
        _ = dlna::discovery::run(&state) => Ok(()),
        _ = dlna::events::publish(&state) => Ok(()),
        _ = cleanup => Ok(()),
        result = shutdown() => result,
    };
    std::fs::remove_file(socket)?;
    result
}

pub async fn shutdown() -> Result<()> {
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    tokio::select! {
        result = tokio::signal::ctrl_c() => result?,
        _ = terminate.recv() => (),
    }
    Ok(())
}
