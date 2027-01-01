use crate::net::{Family, InterfaceAddress, with_scope};
use nix::{
    libc,
    sys::socket::{self, ControlMessage, ControlMessageOwned, MsgFlags, SockaddrStorage, sockopt},
};
use socket2::{Domain, Protocol, SockAddr, Socket, Type};
use std::{
    io::{self, IoSlice, IoSliceMut},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV6},
    os::fd::AsRawFd,
};
use tokio::{io::Interest, net::UdpSocket};

pub(super) const PORT: u16 = 1900;
const GROUP_V4: Ipv4Addr = Ipv4Addr::new(239, 255, 255, 250);
const GROUP_V6: Ipv6Addr = Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 0x000c);

pub(super) struct Packet {
    pub peer: SocketAddr,
    pub interface: u32,
    pub destination: IpAddr,
    pub len: usize,
}

pub(super) struct SsdpSocket(UdpSocket);

impl SsdpSocket {
    pub fn open(family: Family, port: u16) -> io::Result<Self> {
        let (domain, address) = match family {
            Family::Ipv4 => (
                Domain::IPV4,
                SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)),
            ),
            Family::Ipv6 => (
                Domain::IPV6,
                SocketAddr::from((Ipv6Addr::UNSPECIFIED, port)),
            ),
        };
        let socket = Socket::new(domain, Type::DGRAM, Some(Protocol::UDP))?;
        socket.set_reuse_address(true)?;
        socket.set_reuse_port(true)?;
        match family {
            Family::Ipv4 => {
                socket::setsockopt(&socket, sockopt::Ipv4PacketInfo, &true)?;
                socket.set_multicast_ttl_v4(2)?;
            }
            Family::Ipv6 => {
                socket.set_only_v6(true)?;
                socket::setsockopt(&socket, sockopt::Ipv6RecvPacketInfo, &true)?;
                socket.set_multicast_hops_v6(1)?;
            }
        }
        socket.bind(&address.into())?;
        socket.set_nonblocking(true)?;
        Ok(Self(UdpSocket::from_std(socket.into())?))
    }

    pub fn multicast(link: &InterfaceAddress) -> SocketAddr {
        match link.addr {
            SocketAddr::V4(_) => (GROUP_V4, PORT).into(),
            SocketAddr::V6(_) => SocketAddrV6::new(GROUP_V6, PORT, 0, link.index).into(),
        }
    }

    pub fn join(&self, link: &InterfaceAddress) -> io::Result<()> {
        match link.addr.ip() {
            IpAddr::V4(_) => self.ipv4_membership(link.index, libc::MCAST_JOIN_GROUP),
            IpAddr::V6(_) => self.0.join_multicast_v6(&GROUP_V6, link.index),
        }
    }

    pub fn leave(&self, link: &InterfaceAddress) -> io::Result<()> {
        match link.addr.ip() {
            IpAddr::V4(_) => self.ipv4_membership(link.index, libc::MCAST_LEAVE_GROUP),
            IpAddr::V6(_) => self.0.leave_multicast_v6(&GROUP_V6, link.index),
        }
    }

    fn ipv4_membership(&self, index: u32, option: libc::c_int) -> io::Result<()> {
        let mut group = SockAddr::from(SocketAddr::from((GROUP_V4, 0))).as_storage();
        // Both socket2 and group_req use the platform sockaddr_storage representation.
        let mut request: libc::group_req = unsafe { std::mem::zeroed() };
        request.gr_interface = index;
        request.gr_group = unsafe { *group.view_as::<libc::sockaddr_storage>() };
        self.ipv4_option(option, &request)
    }

    fn ipv4_option<T>(&self, option: libc::c_int, value: &T) -> io::Result<()> {
        let result = unsafe {
            libc::setsockopt(
                self.0.as_raw_fd(),
                libc::IPPROTO_IP,
                option,
                std::ptr::from_ref(value).cast(),
                std::mem::size_of_val(value) as libc::socklen_t,
            )
        };
        if result < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    pub async fn receive(&self, buf: &mut [u8]) -> io::Result<Option<Packet>> {
        self.0
            .async_io(Interest::READABLE, || {
                let mut control = nix::cmsg_space!(libc::in_pktinfo, libc::in6_pktinfo);
                let mut iov = [IoSliceMut::new(buf)];
                let message = socket::recvmsg::<SockaddrStorage>(
                    self.0.as_raw_fd(),
                    &mut iov,
                    Some(&mut control),
                    MsgFlags::empty(),
                )?;
                if message
                    .flags
                    .intersects(MsgFlags::MSG_CTRUNC | MsgFlags::MSG_TRUNC)
                {
                    return Ok(None);
                }
                let Some(address) = message.address else {
                    return Ok(None);
                };
                let peer = match (address.as_sockaddr_in(), address.as_sockaddr_in6()) {
                    (Some(addr), _) => SocketAddr::from(std::net::SocketAddrV4::from(*addr)),
                    (_, Some(addr)) => SocketAddr::from(std::net::SocketAddrV6::from(*addr)),
                    _ => return Ok(None),
                };
                let info = message.cmsgs()?.find_map(|item| match item {
                    ControlMessageOwned::Ipv4PacketInfo(info) => {
                        #[cfg(target_os = "macos")]
                        let index = info.ipi_ifindex;
                        #[cfg(not(target_os = "macos"))]
                        let index = u32::try_from(info.ipi_ifindex).ok()?;
                        Some((index, IpAddr::from(info.ipi_addr.s_addr.to_ne_bytes())))
                    }
                    ControlMessageOwned::Ipv6PacketInfo(info) => {
                        Some((info.ipi6_ifindex, IpAddr::from(info.ipi6_addr.s6_addr)))
                    }
                    _ => None,
                });
                Ok(info.map(|(interface, destination)| Packet {
                    peer: with_scope(peer, interface),
                    interface,
                    destination,
                    len: message.bytes,
                }))
            })
            .await
    }

    pub async fn send(
        &mut self,
        bytes: &[u8],
        destination: SocketAddr,
        link: &InterfaceAddress,
    ) -> io::Result<()> {
        let iov = [IoSlice::new(bytes)];
        self.0
            .async_io(Interest::WRITABLE, || {
                match (destination, link.addr.ip()) {
                    (SocketAddr::V4(addr), IpAddr::V4(source)) => {
                        self.send_ipv4(&iov, addr, source, link.index)?
                    }
                    (SocketAddr::V6(addr), IpAddr::V6(source)) => {
                        let destination = socket::SockaddrIn6::from(addr);
                        let info = libc::in6_pktinfo {
                            ipi6_ifindex: link.index,
                            ipi6_addr: libc::in6_addr {
                                s6_addr: source.octets(),
                            },
                        };
                        socket::sendmsg(
                            self.0.as_raw_fd(),
                            &iov,
                            &[ControlMessage::Ipv6PacketInfo(&info)],
                            MsgFlags::empty(),
                            Some(&destination),
                        )?;
                    }
                    _ => {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidInput,
                            "SSDP address family mismatch",
                        ));
                    }
                }
                Ok(())
            })
            .await
    }

    fn send_ipv4(
        &self,
        iov: &[IoSlice<'_>],
        destination: std::net::SocketAddrV4,
        source: Ipv4Addr,
        index: u32,
    ) -> io::Result<()> {
        let source = libc::in_addr {
            s_addr: u32::from_ne_bytes(source.octets()),
        };
        #[cfg(target_os = "macos")]
        let (index, socket) = {
            // XNU ignores ipi_spec_dst when the ancillary data also sets ipi_ifindex.
            let socket = socket2::SockRef::from(&self.0);
            let multicast = destination.ip().is_multicast();
            if multicast {
                // An explicit multicast interface does not require a route to the group.
                self.ipv4_option(
                    libc::IP_MULTICAST_IF,
                    &libc::ip_mreqn {
                        imr_multiaddr: libc::in_addr { s_addr: 0 },
                        imr_address: source,
                        imr_ifindex: index as _,
                    },
                )?;
            } else {
                socket.bind_device_by_index_v4(std::num::NonZeroU32::new(index))?;
            }
            (0, (!multicast).then_some(socket))
        };
        let info = libc::in_pktinfo {
            ipi_ifindex: index as _,
            ipi_spec_dst: source,
            ipi_addr: source,
        };
        let result = socket::sendmsg(
            self.0.as_raw_fd(),
            iov,
            &[ControlMessage::Ipv4PacketInfo(&info)],
            MsgFlags::empty(),
            Some(&socket::SockaddrIn::from(destination)),
        );
        #[cfg(target_os = "macos")]
        if let Some(socket) = socket {
            socket.bind_device_by_index_v4(None)?;
        }
        result?;
        Ok(())
    }

    #[cfg(test)]
    pub fn address(&self) -> SocketAddr {
        self.0.local_addr().unwrap()
    }
}
