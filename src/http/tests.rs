use super::*;

#[test]
fn link_local_clients_on_different_interfaces_keep_separate_entries() {
    let peers = Peers::default();
    let headers = HeaderMap::new();
    let first = peers.client("[fe80::1234%7]:4000".parse().unwrap(), &headers, true);
    let second = peers.client("[fe80::1234%9]:4000".parse().unwrap(), &headers, true);
    assert_ne!(first, second);
    assert_eq!(
        peers.client("[fe80::1234%7]:5432".parse().unwrap(), &headers, false),
        first
    );
    let mut clients = peers.list();
    clients.sort_by(|a, b| a.address.cmp(&b.address));
    assert_eq!(clients.len(), 2);
    assert_eq!(clients[0].address, "fe80::1234%7");
    assert_eq!(clients[1].address, "fe80::1234%9");
    assert!(clients.iter().all(|client| client.active == 1));
}
