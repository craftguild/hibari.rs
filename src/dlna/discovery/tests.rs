use super::{
    Membership, incoming_link, messages,
    socket::{Packet, SsdpSocket},
};
use crate::net::{Family, InterfaceAddress, interface_addresses};
use crate::{dlna::addresses::Addresses, updates::Changes};
use std::{net::SocketAddr, time::Duration};
use tokio::net::UdpSocket;

#[tokio::test]
async fn receives_interface_metadata_and_replies_from_the_selected_address() {
    for family in Family::BOTH {
        let mut receiver = SsdpSocket::open(family, 0).unwrap();
        let client = UdpSocket::bind(family.loopback()).await.unwrap();
        let mut destination = family.loopback();
        destination.set_port(receiver.address().port());
        let loopback = interface_addresses(8200)
            .unwrap()
            .into_iter()
            .find(|entry| entry.addr.ip() == destination.ip())
            .unwrap();
        let mut bytes = [0; 1024];
        client.send_to(b"search", destination).await.unwrap();
        let packet = tokio::time::timeout(Duration::from_secs(2), receiver.receive(&mut bytes))
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(packet.interface, loopback.index);
        assert_eq!(packet.destination, destination.ip());
        assert_eq!(packet.peer, client.local_addr().unwrap());
        let reply = messages::answer(&loopback, "uuid:test", "upnp:rootdevice");
        receiver
            .send(reply.as_bytes(), packet.peer, &loopback)
            .await
            .unwrap();
        let (len, source) =
            tokio::time::timeout(Duration::from_secs(2), client.recv_from(&mut bytes))
                .await
                .unwrap()
                .unwrap();
        assert_eq!(source, destination);
        let reply = std::str::from_utf8(&bytes[..len]).unwrap();
        assert!(reply.contains(&format!(
            "LOCATION: http://{}/device.xml\r\n",
            loopback.addr
        )));
    }
}

#[tokio::test]
async fn ipv4_membership_uses_the_interface_index_after_readdressing() {
    let socket = SsdpSocket::open(Family::Ipv4, 0).unwrap();
    let loopback = interface_addresses(8200)
        .unwrap()
        .into_iter()
        .find(|entry| entry.addr.ip().is_loopback() && entry.addr.is_ipv4())
        .unwrap();
    socket.join(&loopback).unwrap();
    let mut retired = loopback.clone();
    retired.addr.set_ip("192.0.2.1".parse().unwrap());
    socket.leave(&retired).unwrap();
    socket.join(&loopback).unwrap();
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn ipv4_multicast_can_send_on_loopback_without_a_route_to_the_group() {
    let receiver = SsdpSocket::open(Family::Ipv4, 0).unwrap();
    let mut sender = SsdpSocket::open(Family::Ipv4, 0).unwrap();
    let loopback = interface_addresses(8200)
        .unwrap()
        .into_iter()
        .find(|entry| entry.addr.ip().is_loopback() && entry.addr.is_ipv4())
        .unwrap();
    receiver.join(&loopback).unwrap();
    let mut group = SsdpSocket::multicast(&loopback);
    group.set_port(receiver.address().port());
    sender.send(b"test", group, &loopback).await.unwrap();
    let mut bytes = [0; 4];
    let packet = tokio::time::timeout(Duration::from_secs(2), receiver.receive(&mut bytes))
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(packet.interface, loopback.index);
    assert_eq!(packet.peer.ip(), loopback.addr.ip());
    assert_eq!(packet.destination, group.ip());
    assert_eq!(&bytes, b"test");
}

#[test]
fn unicast_replies_use_the_listener_address_on_the_receiving_interface() {
    let listener = "127.0.0.1:8200".parse::<SocketAddr>().unwrap();
    let addresses = Addresses::new(vec![listener], Changes::default());
    addresses.refresh().unwrap();
    let local = interface_addresses(listener.port())
        .unwrap()
        .into_iter()
        .find(|entry| entry.addr == listener)
        .unwrap();
    let mut multicast_link = local.clone();
    multicast_link.addr.set_ip("192.0.2.1".parse().unwrap());
    let mut membership = Membership::new(super::DiscoveryLink {
        primary: multicast_link,
        additional: Vec::new(),
    });
    membership.joined = true;
    let memberships = [membership];
    let mut packet = Packet {
        peer: "192.0.2.2:12345".parse().unwrap(),
        interface: local.index,
        destination: listener.ip(),
        len: 0,
    };
    assert_eq!(
        incoming_link(&addresses, &memberships, &packet),
        Some(local)
    );
    packet.destination = "192.0.2.3".parse().unwrap();
    assert!(incoming_link(&addresses, &memberships, &packet).is_none());
    packet.destination = SsdpSocket::multicast(&memberships[0].link.primary).ip();
    assert_eq!(
        incoming_link(&addresses, &memberships, &packet),
        Some(memberships[0].link.primary.clone())
    );
}

#[tokio::test]
async fn reconciliation_reports_a_failed_leave_to_the_socket_supervisor() {
    let mut socket = SsdpSocket::open(Family::Ipv4, 0).unwrap();
    let addresses = Addresses::new(vec!["0.0.0.0:8200".parse().unwrap()], Changes::default());
    let mut membership = Membership::new(super::DiscoveryLink {
        primary: InterfaceAddress {
            name: "departed".into(),
            index: 0,
            addr: "192.0.2.1:8200".parse().unwrap(),
            multicast: true,
            netmask_v4: Some("255.255.255.0".parse().unwrap()),
        },
        additional: Vec::new(),
    });
    membership.joined = true;
    assert!(
        super::reconcile(
            &mut socket,
            &addresses,
            &mut vec![membership],
            Vec::new(),
            "uuid:test"
        )
        .await
        .is_err()
    );
}

#[tokio::test]
async fn adding_a_subnet_keeps_the_existing_interface_membership() {
    let mut socket = SsdpSocket::open(Family::Ipv4, 0).unwrap();
    let addresses = Addresses::new(vec!["0.0.0.0:8200".parse().unwrap()], Changes::default());
    let primary = InterfaceAddress {
        name: "test".into(),
        index: 0,
        addr: "192.0.2.1:8200".parse().unwrap(),
        multicast: true,
        netmask_v4: Some("255.255.255.0".parse().unwrap()),
    };
    let mut link = super::DiscoveryLink {
        primary: primary.clone(),
        additional: Vec::new(),
    };
    let mut membership = Membership::new(link.clone());
    membership.joined = true;
    let previous_deadline = tokio::time::Instant::now() + super::ANNOUNCE;
    membership.next = previous_deadline;
    let mut memberships = vec![membership];
    link.additional.push(InterfaceAddress {
        addr: "198.51.100.1:8200".parse().unwrap(),
        ..primary
    });
    super::reconcile(
        &mut socket,
        &addresses,
        &mut memberships,
        vec![link.clone()],
        "uuid:test",
    )
    .await
    .unwrap();
    assert!(memberships[0].joined);
    assert_eq!(memberships[0].link, link);
    assert!(memberships[0].next < previous_deadline);
}

#[test]
fn link_local_urls_keep_the_interface_out_of_upnp_messages() {
    let link = InterfaceAddress {
        name: "eth1".into(),
        index: 7,
        addr: "[fe80::1%7]:8200".parse::<SocketAddr>().unwrap(),
        multicast: true,
        netmask_v4: None,
    };
    assert_eq!(SsdpSocket::multicast(&link).to_string(), "[ff02::c%7]:1900");
    let message = messages::answer(&link, "uuid:test", "upnp:rootdevice");
    assert!(message.contains("LOCATION: http://[fe80::1]:8200/device.xml\r\n"));
}

#[cfg(target_os = "macos")]
#[test]
fn the_ipv6_link_local_address_of_loopback_is_not_a_discovery_link() {
    let interfaces = interface_addresses(8200).unwrap();
    let index = interfaces
        .iter()
        .find(|entry| entry.addr.ip().is_loopback() && entry.addr.is_ipv6())
        .unwrap()
        .index;
    assert!(
        interfaces
            .iter()
            .filter(|entry| entry.index == index)
            .all(|entry| !entry.multicast)
    );
}
