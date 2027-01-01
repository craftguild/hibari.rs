use super::*;
use netlink_packet_core::Emitable;
use netlink_packet_route::address::{AddressAttribute, AddressHeaderFlags};

fn read(bytes: &[u8]) -> Option<IpAddr> {
    local_ip(&AddressMessageBuffer::new_checked(bytes).unwrap()).unwrap()
}

#[test]
fn a_configured_name_must_identify_an_interface() {
    assert!(super::super::interface_index("lo").is_ok());
    assert!(super::super::interface_index("lo:absent").is_err());
}

#[test]
fn point_to_point_addresses_use_the_local_endpoint_and_full_width_flags() {
    let mut message = AddressMessage::default();
    message.header.family = AddressFamily::Inet6;
    message.header.flags = AddressHeaderFlags::Tentative;
    message.attributes = vec![
        AddressAttribute::Address("fe80::2".parse().unwrap()),
        AddressAttribute::Local("fe80::1".parse().unwrap()),
        AddressAttribute::Flags(AddressFlags::Permanent),
    ];
    let mut bytes = vec![0; message.buffer_len()];
    message.emit(&mut bytes);
    assert_eq!(read(&bytes), Some("fe80::1".parse().unwrap()));

    message.attributes.pop();
    let len = message.buffer_len();
    message.emit(&mut bytes[..len]);
    assert_eq!(read(&bytes[..len]), None);

    message.header.flags = AddressHeaderFlags::Permanent;
    message
        .attributes
        .push(AddressAttribute::Flags(AddressFlags::Dadfailed));
    message.emit(&mut bytes);
    assert_eq!(read(&bytes), None);
}
