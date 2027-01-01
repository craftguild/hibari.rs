use nix::net::if_::{if_indextoname, if_nametoindex};
#[cfg(not(target_os = "linux"))]
use nix::{ifaddrs::getifaddrs, net::if_::InterfaceFlags};
#[cfg(not(target_os = "linux"))]
use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};

#[cfg(target_os = "macos")]
mod carrier;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub(crate) use linux::interface_addresses;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct InterfaceAddress {
    pub name: String,
    pub index: u32,
    pub addr: SocketAddr,
    pub multicast: bool,
    pub netmask_v4: Option<Ipv4Addr>,
}

impl InterfaceAddress {
    pub fn ipv4_network(&self) -> Option<(u32, u32)> {
        let (std::net::IpAddr::V4(ip), Some(mask)) = (self.addr.ip(), self.netmask_v4) else {
            return None;
        };
        let mask = u32::from(mask);
        Some((u32::from(ip) & mask, mask))
    }
}

pub(crate) fn interface_index(name: &str) -> nix::Result<u32> {
    let index = if_nametoindex(name)?;
    if if_indextoname(index)?.to_bytes() == name.as_bytes() {
        Ok(index)
    } else {
        Err(nix::errno::Errno::ENODEV)
    }
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn interface_addresses(port: u16) -> std::io::Result<Vec<InterfaceAddress>> {
    let mut addresses = Vec::new();
    let mut links = HashMap::new();
    #[cfg(target_os = "macos")]
    let media = carrier::Probe::new();
    for interface in getifaddrs()? {
        if !interface.flags.contains(InterfaceFlags::IFF_UP) {
            continue;
        }
        let Some(raw) = interface.address else {
            continue;
        };
        let mut addr = match (raw.as_sockaddr_in(), raw.as_sockaddr_in6()) {
            (Some(v4), _) => SocketAddr::from(std::net::SocketAddrV4::from(*v4)),
            (_, Some(v6)) => SocketAddr::from(std::net::SocketAddrV6::from(*v6)),
            _ => continue,
        };
        let Ok(index) = if_nametoindex(interface.interface_name.as_str()) else {
            continue;
        };
        let (name, multicast) = links.entry(index).or_insert_with(|| {
            let name = if_indextoname(index)
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|_| interface.interface_name.clone());
            let multicast = interface
                .flags
                .contains(InterfaceFlags::IFF_MULTICAST | InterfaceFlags::IFF_RUNNING)
                && !interface.flags.contains(InterfaceFlags::IFF_LOOPBACK);
            #[cfg(target_os = "macos")]
            let multicast = multicast && media.active(&name);
            (name, multicast)
        });
        addr.set_port(port);
        let addr = with_scope(addr, index);
        if !addr.ip().is_unspecified() && !addr.ip().is_multicast() {
            addresses.push(InterfaceAddress {
                name: name.clone(),
                index,
                addr,
                multicast: *multicast,
                netmask_v4: interface
                    .netmask
                    .and_then(|mask| mask.as_sockaddr_in().map(|mask| mask.ip())),
            });
        }
    }
    addresses.sort_unstable();
    addresses.dedup();
    Ok(addresses)
}

pub(crate) fn with_scope(mut addr: SocketAddr, index: u32) -> SocketAddr {
    if let SocketAddr::V6(v6) = &mut addr
        && v6.ip().is_unicast_link_local()
    {
        v6.set_scope_id(index);
    }
    addr
}
