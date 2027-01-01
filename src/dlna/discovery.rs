use super::{CONNECTION, DEVICE, DIRECTORY};
use crate::{config::Config, server::App, updates::Changes};
use anyhow::Result;
use socket2::{Domain, Protocol, Socket, Type};
use std::{
    net::{Ipv4Addr, SocketAddrV4},
    sync::{Arc, RwLock},
    time::Duration,
};
use tokio::net::UdpSocket;

const GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 255, 250);
const PORT: u16 = 1900;
const RENDERER: &str = "urn:schemas-upnp-org:device:MediaRenderer:1";

#[cfg(test)]
mod tests;

#[derive(Clone)]
pub(crate) struct Address {
    ip: Arc<RwLock<Option<Ipv4Addr>>>,
    port: u16,
    changes: Changes,
}

impl Address {
    pub(crate) fn new(config: &Config, port: u16, changes: Changes) -> Self {
        let ip = select_ip(config, probe).inspect_err(|error| {
            crate::logging::record!(WARN, Discovery, "address_unavailable", reason=%error, "Waiting for a DLNA address");
        });
        Self {
            ip: Arc::new(RwLock::new(ip.ok())),
            port,
            changes,
        }
    }

    pub(crate) fn base(&self) -> Option<String> {
        self.ip
            .read()
            .unwrap()
            .map(|ip| format!("http://{ip}:{}", self.port))
    }

    fn publish(&self, ip: Option<Ipv4Addr>) {
        let mut current = self.ip.write().unwrap();
        if *current != ip {
            *current = ip;
            self.changes.mark();
            if let Some(ip) = ip {
                crate::logging::record!(INFO, Discovery, "address_available", device_url=%format!("http://{ip}:{}/device.xml", self.port), "DLNA address available");
            }
        }
    }
}

fn probe() -> Result<Ipv4Addr> {
    let socket = std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    socket.connect((GROUP, PORT))?;
    let std::net::SocketAddr::V4(addr) = socket.local_addr()? else {
        anyhow::bail!("IPv4 address required");
    };
    anyhow::ensure!(!addr.ip().is_unspecified(), "no advertising address");
    Ok(*addr.ip())
}

fn select_ip(config: &Config, auto: impl FnOnce() -> Result<Ipv4Addr>) -> Result<Ipv4Addr> {
    if let Some(ip) = config.advertise {
        Ok(ip)
    } else if !config.bind.is_unspecified() {
        Ok(config.bind)
    } else {
        auto()
    }
}

pub async fn run(app: &App) {
    supervise(&app.config, &app.address, probe, async |ip, delay| {
        listen(app, ip, delay).await
    })
    .await;
}

async fn supervise(
    config: &Config,
    address: &Address,
    mut auto: impl FnMut() -> Result<Ipv4Addr>,
    mut attempt: impl AsyncFnMut(Ipv4Addr, &mut Duration) -> Result<()>,
) {
    let mut initial = *address.ip.read().unwrap();
    let mut delay = Duration::from_secs(1);
    if initial.is_none() {
        tokio::time::sleep(delay).await;
        delay *= 2;
    }
    loop {
        let ip = initial
            .take()
            .map(Ok)
            .unwrap_or_else(|| select_ip(config, &mut auto));
        let result = match ip {
            Ok(ip) => {
                address.publish(Some(ip));
                if !config.discovery {
                    std::future::pending::<()>().await;
                    return;
                }
                attempt(ip, &mut delay).await
            }
            Err(error) => {
                address.publish(None);
                Err(error)
            }
        };
        if let Err(error) = result {
            crate::logging::record!(WARN, Discovery, "retrying", reason=%error, retry_seconds=delay.as_secs(), "SSDP unavailable; retrying");
        }
        tokio::time::sleep(delay).await;
        delay = (delay * 2).min(Duration::from_secs(60));
    }
}

async fn listen(app: &App, ip: Ipv4Addr, delay: &mut Duration) -> Result<()> {
    let raw = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    raw.set_reuse_address(true)?;
    raw.set_reuse_port(true)?;
    raw.bind(&SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, PORT).into())?;
    raw.join_multicast_v4(&GROUP, &ip)?;
    raw.set_multicast_if_v4(&ip)?;
    raw.set_multicast_ttl_v4(2)?;
    raw.set_nonblocking(true)?;
    let socket = UdpSocket::from_std(raw.into())?;
    let multicast = (GROUP, PORT);
    let base = app.base().expect("address published before discovery");
    let uuid = format!("uuid:{}", app.catalog.uuid);
    let targets = ["upnp:rootdevice", &uuid, DEVICE, DIRECTORY, CONNECTION];
    let mut timer = tokio::time::interval(Duration::from_secs(600));
    let mut bytes = [0; 8192];
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(3))
        .build()?;
    loop {
        tokio::select! {
            _ = timer.tick() => {
                advertise(&socket, multicast, &base, &uuid, &targets).await?;
                *delay = Duration::from_secs(1);
            }
            packet = socket.recv_from(&mut bytes) => {
                let (length,peer) = packet?;
                let Ok(message) = std::str::from_utf8(&bytes[..length]) else { continue };
                let header = |name: &str| message.lines().filter_map(|line| line.split_once(':')).find(|(k,_)| k.eq_ignore_ascii_case(name)).map_or("",|(_,v)| v.trim());
                if message.starts_with("M-SEARCH ") && header("MAN").eq_ignore_ascii_case("\"ssdp:discover\"") {
                    let st = header("ST");
                    for target in targets {
                        if st == "ssdp:all" || st == target {
                            let data = announcement(&base,&uuid,target,false);
                            socket.send_to(data.as_bytes(),peer).await?;
                        }
                    }
                } else if header("ST").starts_with("urn:schemas-upnp-org:device:MediaRenderer:") || header("NT").starts_with("urn:schemas-upnp-org:device:MediaRenderer:") {
                    let key = header("USN").to_owned();
                    if key.is_empty() { continue; }
                    if header("NTS") == "ssdp:byebye" { app.peers.remove(&key); continue; }
                    let Some(url) = reqwest::Url::parse(header("LOCATION")).ok().filter(|url| url.scheme() == "http" && url.host_str() == Some(&peer.ip().to_string())) else { continue };
                    let age = header("CACHE-CONTROL").split_once('=').and_then(|(_,s)| s.trim().parse().ok()).unwrap_or(1800u64).clamp(1,3600);
                    let client = client.clone();
                    let peers = app.peers.clone();
                    tokio::spawn(async move {
                        let name = renderer_name(client, url).await.unwrap_or_else(|| "MediaRenderer".into());
                        peers.discovered(key,name,peer.ip().to_string(),Duration::from_secs(age));
                    });
                }
            }
        }
    }
}

async fn advertise(
    socket: &UdpSocket,
    destination: (Ipv4Addr, u16),
    base: &str,
    uuid: &str,
    targets: &[&str],
) -> Result<()> {
    for target in targets {
        let message = announcement(base, uuid, target, true);
        socket.send_to(message.as_bytes(), destination).await?;
    }
    let search = format!(
        "M-SEARCH * HTTP/1.1\r\nHOST: {GROUP}:{PORT}\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\nST: {RENDERER}\r\n\r\n"
    );
    socket.send_to(search.as_bytes(), destination).await?;
    Ok(())
}

fn announcement(base: &str, uuid: &str, target: &str, notify: bool) -> String {
    let usn = if target == uuid {
        uuid.to_owned()
    } else {
        format!("{uuid}::{target}")
    };
    let first = if notify {
        format!("NOTIFY * HTTP/1.1\r\nHOST: {GROUP}:{PORT}\r\nNT: {target}\r\nNTS: ssdp:alive")
    } else {
        format!("HTTP/1.1 200 OK\r\nEXT:\r\nST: {target}")
    };
    format!(
        "{first}\r\nCACHE-CONTROL: max-age=1800\r\nLOCATION: {}/device.xml\r\nSERVER: {}/1.0 UPnP/1.0 hibari/{}\r\nUSN: {usn}\r\n\r\n",
        base,
        std::env::consts::OS,
        env!("CARGO_PKG_VERSION")
    )
}

async fn renderer_name(client: reqwest::Client, url: reqwest::Url) -> Option<String> {
    let mut response = client.get(url).send().await.ok()?.error_for_status().ok()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if bytes.len() + chunk.len() > 65536 {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    let document = roxmltree::Document::parse(std::str::from_utf8(&bytes).ok()?).ok()?;
    document
        .descendants()
        .find(|node| node.has_tag_name("friendlyName"))?
        .text()
        .map(str::to_string)
}
