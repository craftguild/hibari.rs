use super::{InterfaceAddress, with_scope};
use netlink_packet_core::{
    NLM_F_DUMP, NLM_F_DUMP_INTR, NLM_F_REQUEST, NLMSG_DONE, NLMSG_ERROR, NLMSG_OVERRUN,
    NetlinkBuffer, NetlinkMessage, NetlinkPayload,
};
use netlink_packet_route::{
    AddressFamily, RouteNetlinkMessage,
    address::{AddressFlags, AddressMessage, AddressMessageBuffer},
    link::{LinkMessage, LinkMessageBuffer},
};
use nix::{
    libc,
    net::if_::InterfaceFlags,
    sys::{
        socket::{
            self, AddressFamily as SocketFamily, MsgFlags, NetlinkAddr, SockFlag, SockProtocol,
            SockType,
        },
        time::TimeVal,
    },
};
use std::{
    collections::HashMap,
    io::{self, IoSliceMut},
    net::{IpAddr, Ipv4Addr, SocketAddr},
    os::fd::AsRawFd,
};

const IFLA_IFNAME: u16 = 3;
const IFA_ADDRESS: u16 = 1;
const IFA_LOCAL: u16 = 2;
const IFA_FLAGS: u16 = 8;

pub(crate) fn interface_addresses(port: u16) -> io::Result<Vec<InterfaceAddress>> {
    let mut links = HashMap::new();
    dump(
        RouteNetlinkMessage::GetLink(LinkMessage::default()),
        libc::RTM_NEWLINK,
        |payload| {
            let link = LinkMessageBuffer::new_checked(payload).map_err(invalid_data)?;
            let flags = InterfaceFlags::from_bits_truncate(link.flags() as _);
            if flags.contains(InterfaceFlags::IFF_UP) {
                for attr in link.attributes() {
                    let attr = attr.map_err(invalid_data)?;
                    if attr.kind() == IFLA_IFNAME {
                        let value = attr.value();
                        let name =
                            String::from_utf8_lossy(value.strip_suffix(&[0]).unwrap_or(value));
                        let multicast = flags
                            .contains(InterfaceFlags::IFF_RUNNING | InterfaceFlags::IFF_MULTICAST)
                            && !flags.contains(InterfaceFlags::IFF_LOOPBACK);
                        links.insert(link.link_index(), (name.into_owned(), multicast));
                        break;
                    }
                }
            }
            Ok(())
        },
    )?;
    let mut addresses = Vec::new();
    dump(
        RouteNetlinkMessage::GetAddress(AddressMessage::default()),
        libc::RTM_NEWADDR,
        |payload| {
            let message = AddressMessageBuffer::new_checked(payload).map_err(invalid_data)?;
            if let Some((name, multicast)) = links.get(&message.index())
                && let Some(ip) = local_ip(&message)?
                && !ip.is_unspecified()
                && !ip.is_multicast()
            {
                let prefix = message.prefix_len();
                let netmask_v4 = match (ip, prefix) {
                    (IpAddr::V4(_), 0) => Some(Ipv4Addr::UNSPECIFIED),
                    (IpAddr::V4(_), 1..=32) => Some((u32::MAX << (32 - prefix)).into()),
                    _ => None,
                };
                addresses.push(InterfaceAddress {
                    name: name.clone(),
                    index: message.index(),
                    addr: with_scope(SocketAddr::new(ip, port), message.index()),
                    multicast: *multicast,
                    netmask_v4,
                });
            }
            Ok(())
        },
    )?;
    addresses.sort_unstable();
    addresses.dedup();
    Ok(addresses)
}

fn local_ip(message: &AddressMessageBuffer<&[u8]>) -> io::Result<Option<IpAddr>> {
    let family = AddressFamily::from(message.family());
    if !matches!(family, AddressFamily::Inet | AddressFamily::Inet6) {
        return Ok(None);
    }
    let mut address = None;
    let mut local = None;
    let mut flags = u32::from(message.flags());
    for attr in message.attributes() {
        let attr = attr.map_err(invalid_data)?;
        match attr.kind() {
            IFA_ADDRESS => address = Some(parse_address(family, attr.value())?),
            IFA_LOCAL => local = Some(parse_address(family, attr.value())?),
            IFA_FLAGS => flags = u32::from_ne_bytes(attr.value().try_into().map_err(invalid_data)?),
            _ => {}
        }
    }
    if family == AddressFamily::Inet6
        && AddressFlags::from_bits_retain(flags)
            .intersects(AddressFlags::Dadfailed | AddressFlags::Tentative)
    {
        return Ok(None);
    }
    Ok(local.or(address))
}

fn parse_address(family: AddressFamily, value: &[u8]) -> io::Result<IpAddr> {
    if family == AddressFamily::Inet {
        Ok(<[u8; 4]>::try_from(value).map_err(invalid_data)?.into())
    } else {
        Ok(<[u8; 16]>::try_from(value).map_err(invalid_data)?.into())
    }
}

fn dump(
    request: RouteNetlinkMessage,
    response: u16,
    mut record: impl FnMut(&[u8]) -> io::Result<()>,
) -> io::Result<()> {
    let socket = socket::socket(
        SocketFamily::Netlink,
        SockType::Raw,
        SockFlag::SOCK_CLOEXEC,
        SockProtocol::NetlinkRoute,
    )?;
    let fd = socket.as_raw_fd();
    let kernel = NetlinkAddr::new(0, 0);
    socket::bind(fd, &kernel)?;
    socket::setsockopt(
        &socket,
        socket::sockopt::ReceiveTimeout,
        &TimeVal::new(1, 0),
    )?;
    let mut packet = NetlinkMessage::from(request);
    packet.header.flags = NLM_F_REQUEST | NLM_F_DUMP;
    packet.header.sequence_number = 1;
    packet.finalize();
    let mut bytes = vec![0; packet.buffer_len()];
    packet.serialize(&mut bytes);
    socket::sendto(fd, &bytes, &kernel, MsgFlags::empty())?;

    let mut buffer = Vec::new();
    loop {
        // Linux reports the full datagram length with MSG_TRUNC, even for a short peek.
        let size = socket::recv(fd, &mut [0], MsgFlags::MSG_PEEK | MsgFlags::MSG_TRUNC)?;
        if size == 0 {
            return Err(invalid_data("empty routing socket reply"));
        }
        buffer.resize(size, 0);
        let (len, flags, sender) = {
            let mut iov = [IoSliceMut::new(&mut buffer)];
            let datagram = socket::recvmsg::<NetlinkAddr>(fd, &mut iov, None, MsgFlags::empty())?;
            (datagram.bytes, datagram.flags, datagram.address)
        };
        if !sender.is_some_and(|addr| addr.pid() == 0) {
            continue;
        }
        if flags.contains(MsgFlags::MSG_TRUNC) || len != size {
            return Err(invalid_data("incomplete routing socket reply"));
        }
        let mut remaining = &buffer[..len];
        while !remaining.is_empty() {
            let message = NetlinkBuffer::new_checked(remaining).map_err(invalid_data)?;
            let length = message.length() as usize;
            let bytes = &remaining[..length];
            remaining = remaining
                .get(length.next_multiple_of(4)..)
                .unwrap_or_default();
            if message.sequence_number() != packet.header.sequence_number {
                continue;
            }
            if message.flags() & NLM_F_DUMP_INTR != 0 || message.message_type() == NLMSG_OVERRUN {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "routing socket inventory changed",
                ));
            }
            match message.message_type() {
                kind if kind == response => record(message.payload())?,
                NLMSG_DONE | NLMSG_ERROR => {
                    match NetlinkMessage::<RouteNetlinkMessage>::deserialize(bytes)
                        .map_err(invalid_data)?
                        .payload
                    {
                        NetlinkPayload::Done(done) if done.code == 0 => return Ok(()),
                        NetlinkPayload::Done(done) => {
                            return Err(io::Error::from_raw_os_error(done.code.saturating_abs()));
                        }
                        NetlinkPayload::Error(error) if error.code.is_some() => {
                            return Err(error.to_io());
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }
}

fn invalid_data(reason: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason.to_string())
}

#[cfg(test)]
mod tests;
