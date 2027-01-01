use super::{
    super::{CONNECTION, DEVICE, DIRECTORY, peer_url::PeerUrl},
    socket::SsdpSocket,
};
use crate::{
    net::{self, InterfaceAddress},
    server::App,
};
use axum::http::{HeaderMap, Method};
use std::{io, net::SocketAddr, time::Duration};

const RENDERER: &str = "urn:schemas-upnp-org:device:MediaRenderer:";

fn targets(uuid: &str) -> [&str; 5] {
    ["upnp:rootdevice", uuid, DEVICE, DIRECTORY, CONNECTION]
}

fn location(link: &InterfaceAddress) -> String {
    format!("{}/device.xml", net::base(link.addr))
}

fn multicast_host(link: &InterfaceAddress) -> String {
    let addr = SsdpSocket::multicast(link);
    SocketAddr::new(addr.ip(), addr.port()).to_string()
}

pub(super) async fn advertise(
    socket: &mut SsdpSocket,
    link: &InterfaceAddress,
    uuid: &str,
    alive: bool,
) -> io::Result<()> {
    let destination = SsdpSocket::multicast(link);
    let host = multicast_host(link);
    let location = location(link);
    let nts = if alive { "ssdp:alive" } else { "ssdp:byebye" };
    for target in targets(uuid) {
        let start = format!("NOTIFY * HTTP/1.1\r\nHOST: {host}\r\nNT: {target}\r\nNTS: {nts}");
        let message = if alive {
            announcement(&start, &location, uuid, target)
        } else {
            format!("{start}\r\nUSN: {}\r\n\r\n", usn(uuid, target))
        };
        socket.send(message.as_bytes(), destination, link).await?;
    }
    if alive {
        let message = format!(
            "M-SEARCH * HTTP/1.1\r\nHOST: {host}\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\nST: {RENDERER}1\r\n\r\n"
        );
        socket.send(message.as_bytes(), destination, link).await?;
    }
    Ok(())
}

pub(super) async fn receive(
    app: &App,
    socket: &mut SsdpSocket,
    link: &InterfaceAddress,
    uuid: &str,
    peer: SocketAddr,
    bytes: &[u8],
) {
    let Ok(message) = std::str::from_utf8(bytes) else {
        return;
    };
    let header = |name: &str| {
        message
            .lines()
            .skip(1)
            .take_while(|line| !line.is_empty())
            .filter_map(|line| line.split_once(':'))
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map_or("", |(_, value)| value.trim())
    };
    let search = header("ST");
    if message.starts_with("M-SEARCH ") && header("MAN").eq_ignore_ascii_case("\"ssdp:discover\"") {
        for target in targets(uuid)
            .into_iter()
            .filter(|target| search == "ssdp:all" || search == *target)
        {
            let message = answer(link, uuid, target);
            if let Err(error) = socket.send(message.as_bytes(), peer, link).await {
                crate::logging::record!(DEBUG, Discovery, "reply_failed", interface=%link.name, reason=%error, "SSDP search reply failed");
            }
        }
    } else if search.starts_with(RENDERER) || header("NT").starts_with(RENDERER) {
        let id = header("USN");
        if id.is_empty() {
            return;
        }
        let mut address = peer;
        address.set_port(0);
        let key = format!("{id}\0{address}");
        if header("NTS") == "ssdp:byebye" {
            app.peers.remove(&key);
        } else if let Some(url) = PeerUrl::from_peer(header("LOCATION"), peer, link.addr) {
            let age = header("CACHE-CONTROL")
                .split_once('=')
                .and_then(|(_, value)| value.trim().parse().ok())
                .unwrap_or(1800u64)
                .clamp(1, 3600);
            let peers = app.peers.clone();
            tokio::spawn(async move {
                let name = renderer_name(url)
                    .await
                    .unwrap_or_else(|| "MediaRenderer".into());
                peers.discovered(key, name, peer, Duration::from_secs(age));
            });
        }
    }
}

pub(super) fn answer(link: &InterfaceAddress, uuid: &str, target: &str) -> String {
    let start = format!("HTTP/1.1 200 OK\r\nEXT:\r\nST: {target}");
    announcement(&start, &location(link), uuid, target)
}

fn usn(uuid: &str, target: &str) -> String {
    if uuid == target {
        uuid.into()
    } else {
        format!("{uuid}::{target}")
    }
}

fn announcement(start: &str, location: &str, uuid: &str, target: &str) -> String {
    format!(
        "{start}\r\nCACHE-CONTROL: max-age=1800\r\nLOCATION: {location}\r\nSERVER: {}/1.0 UPnP/1.0 hibari/{}\r\nUSN: {}\r\n\r\n",
        std::env::consts::OS,
        env!("CARGO_PKG_VERSION"),
        usn(uuid, target),
    )
}

async fn renderer_name(url: PeerUrl) -> Option<String> {
    let bytes = url
        .request(
            Method::GET,
            HeaderMap::new(),
            Default::default(),
            Duration::from_secs(3),
            Some(65536),
        )
        .await
        .ok()?;
    let document = roxmltree::Document::parse(std::str::from_utf8(&bytes).ok()?).ok()?;
    document
        .descendants()
        .find(|node| node.has_tag_name("friendlyName"))?
        .text()
        .map(str::to_string)
}
