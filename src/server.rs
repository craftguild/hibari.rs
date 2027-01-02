use crate::{
    catalog::{Catalog, scan},
    config::Config,
    dlna, graphql, http, net,
    playback::Playback,
    updates::Changes,
};
use anyhow::Result;
use axum::{Router, middleware, routing::get};
use std::{sync::Arc, time::Duration};
use tokio::net::UnixListener;

mod delivery;

#[derive(Clone)]
pub struct App {
    pub catalog: Catalog,
    pub config: Arc<Config>,
    pub playback: Playback,
    pub status: scan::Status,
    pub peers: http::Peers,
    pub events: dlna::events::Events,
    pub(crate) delivery: Arc<delivery::Settings>,
    pub(crate) addresses: dlna::addresses::Addresses,
    pub updates: tokio::sync::watch::Receiver<u64>,
}

pub async fn serve(config: Config) -> Result<()> {
    let _lock = config.lock()?;
    let lan = net::listen(net::dlna_bindings(&config.dlna)?, config.dlna.port)?;
    let listeners = lan
        .iter()
        .map(|listener| listener.local_addr())
        .collect::<std::io::Result<Vec<_>>>()?;
    let catalog = Catalog::open(&config.database()).await?;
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
    let addresses = dlna::addresses::Addresses::new(listeners.clone(), changes.clone());
    if let Err(error) = addresses.refresh() {
        crate::logging::record!(WARN, Discovery, "interfaces_unavailable", reason=%error, "Could not list DLNA addresses");
    }
    let (sender, updates) = tokio::sync::watch::channel(0);
    let state = App {
        updates,
        catalog,
        playback: Playback::new(config.buffer_bytes(), changes.clone()),
        status: scan::Status::new(changes.clone()),
        peers: http::Peers::new(changes.clone()),
        events: Default::default(),
        delivery: Arc::new(delivery::Settings::load(&config.home, changes.clone())),
        addresses,
        config: Arc::new(config),
    };
    let endpoint = graphql::endpoint(state.clone())?;
    let private = Router::new()
        .route_service("/graphql", chigiri_axum::service(endpoint.clone())?)
        .route("/library.m3u", get(dlna::playlist))
        .route("/cover/{id}/{version}", get(http::cover))
        .route("/media/{id}/{version}/{profile}", get(http::external_media))
        .route(
            "/player/media/{id}/{version}/{profile}",
            get(http::browser_media),
        )
        .layer(middleware::from_fn(http::access::internal))
        .with_state(state.clone());
    let public = dlna::routes()
        .route("/media/{id}/{version}/{profile}", get(http::external_media))
        .layer(middleware::from_fn(http::access::external))
        .with_state(state.clone());
    for addr in listeners {
        if addr.ip().is_unspecified()
            || matches!(addr.ip(), std::net::IpAddr::V6(ip) if ip.is_unicast_link_local())
        {
            crate::logging::record!(INFO, Service, "listening", address=%addr, "DLNA listener started");
        } else {
            crate::logging::record!(INFO, Service, "listening", address=%addr, device_url=%format!("{}/device.xml", net::base(addr)), "DLNA listener started");
        }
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
        result = net::serve(lan, public) => result,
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
