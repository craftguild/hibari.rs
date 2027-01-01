mod interfaces;
mod settings;

pub(crate) use interfaces::{InterfaceAddress, interface_addresses, interface_index, with_scope};
pub(crate) use settings::{Bindings, Family, dlna_bindings, ui_bindings, validate};

use anyhow::{Context, Result, ensure};
use axum::{Router, extract::connect_info::Connected, serve::IncomingStream};
use futures_util::{FutureExt, future::select_all};
use socket2::{Domain, Protocol, Socket, Type};
use std::future::IntoFuture;
use std::{
    io,
    net::{SocketAddr, TcpListener as StdListener},
};
use tokio::net::TcpListener;

pub(crate) fn base(addr: SocketAddr) -> String {
    format!("http://{}", SocketAddr::new(addr.ip(), addr.port()))
}

pub(crate) fn peer_address(addr: SocketAddr) -> String {
    match addr {
        SocketAddr::V6(addr) if addr.scope_id() != 0 => {
            format!("{}%{}", addr.ip(), addr.scope_id())
        }
        _ => addr.ip().to_string(),
    }
}

pub(crate) fn listen(bindings: Bindings<'_>, port: u16) -> Result<Vec<TcpListener>> {
    let addresses = bindings.addresses()?;
    if port == 0 {
        // The first socket chooses a port before the other addresses can reserve it.
        for _ in 0..4 {
            match listen_set(&addresses, port, bindings.optional) {
                Err(error)
                    if error
                        .downcast_ref::<io::Error>()
                        .is_some_and(|cause| cause.kind() == io::ErrorKind::AddrInUse) => {}
                result => return result,
            }
        }
    }
    listen_set(&addresses, port, bindings.optional)
}

fn listen_set(addresses: &[SocketAddr], mut port: u16, optional: bool) -> Result<Vec<TcpListener>> {
    let mut listeners = Vec::new();
    for mut addr in addresses.iter().copied() {
        addr.set_port(port);
        match bind(addr) {
            Ok(listener) => {
                port = listener.local_addr()?.port();
                listeners.push(listener);
            }
            Err(error) if optional && unavailable(&error) => {
                crate::logging::record!(WARN, Service, "listener_unavailable", address=%addr, reason=%error, "Loopback listener unavailable");
            }
            Err(error) => return Err(error).with_context(|| format!("cannot listen on {addr}")),
        }
    }
    ensure!(!listeners.is_empty(), "no loopback listener is available");
    Ok(listeners)
}

fn bind(addr: SocketAddr) -> io::Result<TcpListener> {
    let socket = Socket::new(Domain::for_address(addr), Type::STREAM, Some(Protocol::TCP))?;
    socket.set_reuse_address(true)?;
    if addr.is_ipv6() {
        socket.set_only_v6(true)?;
    }
    socket.bind(&addr.into())?;
    socket.listen(1024)?;
    socket.set_nonblocking(true)?;
    TcpListener::from_std(StdListener::from(socket))
}

fn unavailable(error: &io::Error) -> bool {
    use nix::libc::{EADDRNOTAVAIL, EAFNOSUPPORT, EPROTONOSUPPORT};
    matches!(
        error.raw_os_error(),
        Some(EADDRNOTAVAIL | EAFNOSUPPORT | EPROTONOSUPPORT)
    )
}

#[derive(Clone, Copy)]
pub(crate) struct TcpConnection {
    pub peer: SocketAddr,
    pub local: Option<SocketAddr>,
}

impl Connected<IncomingStream<'_, TcpListener>> for TcpConnection {
    fn connect_info(stream: IncomingStream<'_, TcpListener>) -> Self {
        Self {
            peer: *stream.remote_addr(),
            local: stream.io().local_addr().ok(),
        }
    }
}

pub(crate) async fn serve(listeners: Vec<TcpListener>, app: Router) -> Result<()> {
    let servers = listeners.into_iter().map(|listener| {
        axum::serve(
            listener,
            app.clone()
                .into_make_service_with_connect_info::<TcpConnection>(),
        )
        .into_future()
        .boxed()
    });
    select_all(servers).await.0.context("TCP server")
}
