use crate::{
    config::Config,
    net::{self, InterfaceAddress},
    updates::Changes,
};
use std::{
    net::{IpAddr, SocketAddr},
    sync::{Arc, RwLock},
};

#[derive(Clone)]
pub(crate) struct Addresses {
    listeners: Arc<[SocketAddr]>,
    current: Arc<RwLock<Vec<InterfaceAddress>>>,
    changes: Changes,
}

#[derive(Clone, Debug)]
pub(crate) struct Endpoint {
    pub interface: String,
    pub address: String,
    pub device: Option<String>,
    pub playlist: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DiscoveryLink {
    pub primary: InterfaceAddress,
    pub additional: Vec<InterfaceAddress>,
}

impl DiscoveryLink {
    pub fn advertisements(&self) -> impl Iterator<Item = &InterfaceAddress> {
        std::iter::once(&self.primary).chain(&self.additional)
    }
}

impl Addresses {
    pub fn new(listeners: Vec<SocketAddr>, changes: Changes) -> Self {
        Self {
            listeners: listeners.into(),
            current: Default::default(),
            changes,
        }
    }

    pub fn refresh(&self) -> std::io::Result<()> {
        let mut interfaces = net::interface_addresses(self.listeners[0].port())?;
        for &listener in self.listeners.iter().filter(|addr| addr.ip().is_loopback()) {
            if !interfaces.iter().any(|entry| entry.addr == listener)
                && let Some(interface) = interfaces.iter().find(|entry| {
                    entry.addr.ip().is_loopback() && entry.addr.is_ipv6() == listener.is_ipv6()
                })
            {
                interfaces.push(InterfaceAddress {
                    addr: listener,
                    ..interface.clone()
                });
            }
        }
        let next = interfaces
            .into_iter()
            .filter(|candidate| self.covers(candidate.addr))
            .collect::<Vec<_>>();
        let mut current = self.current.write().unwrap();
        if *current != next {
            *current = next;
            self.changes.mark();
        }
        Ok(())
    }

    fn covers(&self, addr: SocketAddr) -> bool {
        self.listeners.iter().any(|listener| {
            listener.is_ipv6() == addr.is_ipv6()
                && (listener.ip().is_unspecified() || *listener == addr)
        })
    }

    pub fn discovery_links(&self, config: &Config) -> Vec<DiscoveryLink> {
        if !config.dlna.discovery {
            return Vec::new();
        }
        let allowed = config.dlna.interfaces.as_ref().map(|names| {
            names
                .iter()
                .filter_map(|name| net::interface_index(name).ok())
                .collect::<Vec<_>>()
        });
        let mut links = self
            .current
            .read()
            .unwrap()
            .iter()
            .filter(|candidate| {
                candidate.multicast
                    && !candidate.addr.ip().is_loopback()
                    && match candidate.addr.ip() {
                        IpAddr::V4(_) => true,
                        IpAddr::V6(ip) => ip.is_unicast_link_local(),
                    }
                    && allowed
                        .as_ref()
                        .is_none_or(|indices| indices.contains(&candidate.index))
            })
            .cloned()
            .collect::<Vec<_>>();
        links.sort_unstable_by_key(|link| (link.index, link.addr.is_ipv6(), link.addr));
        let mut grouped = Vec::<DiscoveryLink>::new();
        for address in links {
            if let Some(link) = grouped.last_mut().filter(|link| {
                link.primary.index == address.index
                    && link.primary.addr.is_ipv6() == address.addr.is_ipv6()
            }) {
                if let Some(network) = address.ipv4_network()
                    && !link
                        .advertisements()
                        .any(|entry| entry.ipv4_network() == Some(network))
                {
                    link.additional.push(address);
                }
            } else {
                grouped.push(DiscoveryLink {
                    primary: address,
                    additional: Vec::new(),
                });
            }
        }
        grouped
    }

    pub fn unicast(&self, index: u32, address: IpAddr) -> Option<InterfaceAddress> {
        self.current
            .read()
            .unwrap()
            .iter()
            .find(|entry| entry.index == index && entry.addr.ip() == address)
            .cloned()
    }

    pub fn multicast_reply(&self, index: u32, peer: IpAddr) -> Option<InterfaceAddress> {
        let IpAddr::V4(peer) = peer else {
            return None;
        };
        let peer = u32::from(peer);
        self.current
            .read()
            .unwrap()
            .iter()
            .filter(|entry| entry.index == index)
            .filter_map(|entry| {
                let (network, mask) = entry.ipv4_network()?;
                (network == peer & mask).then_some((mask.count_ones(), entry))
            })
            .max_by_key(|(prefix, entry)| (*prefix, std::cmp::Reverse(entry.addr)))
            .map(|(_, entry)| entry.clone())
    }

    pub fn endpoints(&self) -> Vec<Endpoint> {
        self.current
            .read()
            .unwrap()
            .iter()
            .map(|entry| {
                let base = net::base(entry.addr);
                let usable_url =
                    !matches!(entry.addr.ip(), IpAddr::V6(ip) if ip.is_unicast_link_local());
                Endpoint {
                    interface: entry.name.clone(),
                    address: entry.addr.ip().to_string(),
                    device: usable_url.then(|| format!("{base}/device.xml")),
                    playlist: usable_url.then(|| format!("{base}/library.m3u")),
                }
            })
            .collect()
    }
}
