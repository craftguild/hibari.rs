use super::{Server, browse_at};
use serde_json::json;
use std::{net::Ipv4Addr, path::Path};
use tokio::net::TcpStream;

const BINARY: &str = env!("CARGO_BIN_EXE_hibari");

#[tokio::test]
async fn default_listeners_use_only_available_loopbacks() {
    let hosts: Vec<_> = ["127.0.0.1", "[::1]"]
        .into_iter()
        .filter(|host| std::net::TcpListener::bind(format!("{host}:0")).is_ok())
        .collect();
    let server = Server::start_with_network(Path::new(BINARY), "", |_| String::new()).await;
    let status = server
        .graphql("{ status { dlnaEndpoints { address device } } }", json!({}))
        .await;
    let endpoints = status["status"]["dlnaEndpoints"].as_array().unwrap();
    let port = reqwest::Url::parse(&server.dlna).unwrap().port().unwrap();
    let ui_port = reqwest::Url::parse(&server.ui).unwrap().port().unwrap();
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    for host in &hosts {
        let base = format!("http://{host}:{port}");
        let url = format!("{base}/device.xml");
        assert!(endpoints.iter().any(|endpoint| endpoint["device"] == url));
        let xml = client
            .get(&url)
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .text()
            .await
            .unwrap();
        assert!(xml.contains(&format!("<URLBase>{base}/</URLBase>")));

        let ui_status: serde_json::Value = client
            .post(format!("http://{host}:{ui_port}/graphql"))
            .header("Origin", format!("http://{host}:{ui_port}"))
            .json(&json!({"query": "{ status { dlnaEndpoints { address device } } }"}))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(ui_status["data"], status);
    }
    assert_eq!(endpoints.len(), hosts.len());
    let logs = server.logs.lock().unwrap();
    assert!(
        logs.iter()
            .filter(|log| log["event"] == "listening")
            .all(|log| {
                log["address"]
                    .as_str()
                    .or_else(|| log["url"].as_str())
                    .is_some_and(|address| {
                        address.contains("127.0.0.1") || address.contains("[::1]")
                    })
            })
    );
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn explicit_ipv4_loopback_alias_is_listed_in_admin() {
    let server =
        Server::start_with_network(Path::new(BINARY), r#"dlna.bind = ["127.0.0.2"]"#, |_| {
            String::new()
        })
        .await;
    let status = server
        .graphql("{ status { dlnaEndpoints { address device } } }", json!({}))
        .await;
    assert_eq!(
        status["status"]["dlnaEndpoints"],
        json!([{"address": "127.0.0.2", "device": format!("{}/device.xml", server.dlna)}])
    );
}

#[tokio::test]
async fn graphql_uses_the_public_https_origin_behind_a_reverse_proxy() {
    use tokio_tungstenite::{
        connect_async,
        tungstenite::{Error, client::IntoClientRequest},
    };

    let server = Server::start(Path::new(BINARY)).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let host = "media.example.test";
    for (origin, forwarded_host, status) in [
        ("https://media.example.test", host, 200),
        ("http://media.example.test", host, 403),
        ("https://media.example.test", "other.example.test", 403),
    ] {
        let response = client
            .post(format!("{}/graphql", server.ui))
            .header("Host", host)
            .header("Origin", origin)
            .header("X-Forwarded-Host", forwarded_host)
            .header("X-Forwarded-Proto", "https")
            .json(&json!({"query": "{ status { count } }"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), status);

        let mut request = format!("{}/graphql", server.ui.replacen("http:", "ws:", 1))
            .into_client_request()
            .unwrap();
        for (key, value) in [
            ("host", host),
            ("origin", origin),
            ("x-forwarded-host", forwarded_host),
            ("x-forwarded-proto", "https"),
            ("sec-websocket-protocol", "graphql-transport-ws"),
        ] {
            request.headers_mut().insert(key, value.parse().unwrap());
        }
        match (status, connect_async(request).await) {
            (200, Ok((_, response))) => assert_eq!(response.status(), 101),
            (403, Err(Error::Http(response))) => assert_eq!(response.status(), 403),
            (_, result) => panic!("unexpected WebSocket handshake: {result:?}"),
        }
    }
}

#[tokio::test]
async fn ipv6_only_dlna_browses_and_serves_ranges_on_its_own_origin() {
    let server = Server::start_with_network(
        Path::new(BINARY),
        "dlna.bind = [\"::1\"]\nui.bind = [\"::1\"]",
        |_| String::new(),
    )
    .await;
    let port = reqwest::Url::parse(&server.dlna).unwrap().port().unwrap();
    assert!(
        TcpStream::connect((Ipv4Addr::LOCALHOST, port))
            .await
            .is_err()
    );
    assert!(server.ui.starts_with("http://[::1]:"));
    server.wait_for(1).await;

    let root = browse_at(&server.dlna, "0", "BrowseDirectChildren", 0, 0, "").await;
    let root = roxmltree::Document::parse(&root).unwrap();
    let folder = root
        .root_element()
        .first_element_child()
        .unwrap()
        .attribute("id")
        .unwrap();
    let tracks = browse_at(&server.dlna, folder, "BrowseDirectChildren", 0, 0, "").await;
    let tracks = roxmltree::Document::parse(&tracks).unwrap();
    let url = tracks
        .descendants()
        .find(|node| node.has_tag_name("res"))
        .unwrap()
        .text()
        .unwrap();
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let playlist_url = reqwest::Url::parse(&format!("{}/library.m3u", server.dlna)).unwrap();
    let playlist = client
        .get(playlist_url.clone())
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .text()
        .await
        .unwrap();
    assert_eq!(
        playlist_url
            .join(playlist.lines().last().unwrap())
            .unwrap()
            .as_str(),
        url
    );
    let response = client
        .get(url)
        .header("range", "bytes=0-63")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 206);
    assert_eq!(response.bytes().await.unwrap().len(), 64);
}

#[test]
fn ui_bind_requires_loopback_before_starting_the_server() {
    let home = tempfile::tempdir().unwrap();
    let config = home.path().join(".config/hibari");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("config.toml"), "[ui]\nbind = [\"0.0.0.0\"]").unwrap();
    let output = std::process::Command::new(BINARY)
        .arg("server")
        .env_clear()
        .env("HOME", home.path())
        .output()
        .unwrap();
    assert!(!output.status.success());
    let log: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(log["event"], "failed");
    assert_eq!(
        log["reason"],
        "ui.bind must contain only loopback IP addresses"
    );
}

#[cfg(target_os = "linux")]
#[tokio::test]
#[ignore = "requires an isolated LAN containing a DLNA server and a synthetic track"]
async fn isolated_lan_discovers_and_streams_through_the_receiving_interface() {
    use nix::{ifaddrs::getifaddrs, net::if_::if_nametoindex};
    use socket2::{Domain, Protocol, Socket, Type};
    use std::{
        net::{IpAddr, SocketAddr, SocketAddrV6},
        time::Duration,
    };
    use tokio::{net::UdpSocket, time::timeout};

    let interface = std::env::var("HIBARI_TEST_INTERFACE").unwrap();
    let use_v6 = std::env::var("HIBARI_TEST_FAMILY").unwrap() == "ipv6";
    let index = if_nametoindex(interface.as_str()).unwrap();
    let selected = std::env::var("HIBARI_TEST_CLIENT_ADDRESS")
        .ok()
        .filter(|addr| !addr.is_empty())
        .map(|addr| addr.parse::<Ipv4Addr>().unwrap());
    let local = getifaddrs()
        .unwrap()
        .filter(|entry| entry.interface_name == interface)
        .filter_map(|entry| entry.address)
        .find_map(
            |addr| match (use_v6, addr.as_sockaddr_in(), addr.as_sockaddr_in6()) {
                (false, Some(addr), _) if selected.is_none_or(|ip| addr.ip() == ip) => {
                    Some(SocketAddr::from((addr.ip(), 0)))
                }
                (true, _, Some(addr)) if addr.ip().is_unicast_link_local() => {
                    Some(SocketAddrV6::new(addr.ip(), 0, 0, index).into())
                }
                _ => None,
            },
        )
        .unwrap();
    let socket = Socket::new(Domain::for_address(local), Type::DGRAM, Some(Protocol::UDP)).unwrap();
    let group = match local.ip() {
        IpAddr::V4(ip) => {
            socket.set_multicast_if_v4(&ip).unwrap();
            "239.255.255.250:1900".parse::<SocketAddr>().unwrap()
        }
        IpAddr::V6(_) => SocketAddrV6::new("ff02::c".parse().unwrap(), 1900, 0, index).into(),
    };
    socket.bind(&local.into()).unwrap();
    socket.set_nonblocking(true).unwrap();
    let socket = UdpSocket::from_std(socket.into()).unwrap();
    let search_address = std::env::var("HIBARI_TEST_SEARCH_ADDRESS")
        .ok()
        .filter(|address| !address.is_empty())
        .map_or(group, |address| match address.parse::<IpAddr>().unwrap() {
            IpAddr::V6(ip) if ip.is_unicast_link_local() => {
                SocketAddrV6::new(ip, group.port(), 0, index).into()
            }
            ip => (ip, group.port()).into(),
        });
    let host = SocketAddr::new(search_address.ip(), search_address.port());
    let search = format!(
        "M-SEARCH * HTTP/1.1\r\nHOST: {host}\r\nMAN: \"ssdp:discover\"\r\nMX: 1\r\nST: upnp:rootdevice\r\n\r\n"
    );
    let (location, peer) = timeout(Duration::from_secs(15), async {
        let mut bytes = [0; 4096];
        let mut retry = tokio::time::interval(Duration::from_secs(1));
        loop {
            tokio::select! {
                _ = retry.tick() => {
                    socket.send_to(search.as_bytes(), search_address).await.unwrap();
                }
                result = socket.recv_from(&mut bytes) => {
                    let (len, peer) = result.unwrap();
                    let text = std::str::from_utf8(&bytes[..len]).unwrap();
                    if text.starts_with("HTTP/1.1 200 OK")
                        && let Some(url) = text.lines().find_map(|line| line.strip_prefix("LOCATION: "))
                    {
                        break (reqwest::Url::parse(url).unwrap(), peer);
                    }
                }
            }
        }
    }).await.expect("SSDP search reply");
    let mut target = peer;
    target.set_port(location.port().unwrap());
    if search_address != group {
        assert_eq!(target.ip(), search_address.ip());
    }
    if let Ok(address) = std::env::var("HIBARI_TEST_EXPECTED_REPLY")
        && !address.is_empty()
    {
        assert_eq!(target.ip(), address.parse::<IpAddr>().unwrap());
    }
    assert_eq!(
        location.host_str().unwrap(),
        SocketAddr::new(peer.ip(), 0)
            .to_string()
            .trim_end_matches(":0")
    );
    assert_eq!(location.path(), "/device.xml");
    let origin = location.origin().ascii_serialization();
    let (_, device) = lan_http(target, "GET", "/device.xml", "", "").await;
    let document = roxmltree::Document::parse(std::str::from_utf8(&device).unwrap()).unwrap();
    assert!(
        document
            .descendants()
            .any(|node| node.has_tag_name("URLBase") && node.text() == Some(&format!("{origin}/")))
    );
    let root = lan_browse(target, "0").await;
    let root = roxmltree::Document::parse(&root).unwrap();
    let folder = root
        .root_element()
        .first_element_child()
        .unwrap()
        .attribute("id")
        .unwrap();
    let tracks = timeout(Duration::from_secs(10), async {
        loop {
            let tracks = lan_browse(target, folder).await;
            if tracks.contains("<res ") {
                break tracks;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .unwrap();
    let tracks = roxmltree::Document::parse(&tracks).unwrap();
    let resource = tracks
        .descendants()
        .find(|node| node.has_tag_name("res"))
        .unwrap()
        .text()
        .unwrap();
    let resource = reqwest::Url::parse(resource).unwrap();
    assert_eq!(resource.origin(), location.origin());
    let (status, body) =
        lan_http(target, "GET", resource.path(), "Range: bytes=0-63\r\n", "").await;
    assert_eq!(status, 206);
    assert_eq!(body.len(), 64);
    check_lan_event(target, local).await;
}

#[cfg(target_os = "linux")]
async fn check_lan_event(target: std::net::SocketAddr, local: std::net::SocketAddr) {
    use std::{net::SocketAddr, time::Duration};
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

    let listener = tokio::net::TcpListener::bind(local).await.unwrap();
    let callback = listener.local_addr().unwrap();
    let callback = SocketAddr::new(callback.ip(), callback.port());
    let headers = format!("NT: upnp:event\r\nCALLBACK: <http://{callback}/notify>\r\n");
    let (status, _) = lan_http(target, "SUBSCRIBE", "/event/ContentDirectory", &headers, "").await;
    assert_eq!(status, 200);
    tokio::time::timeout(Duration::from_secs(6), async {
        let (stream, peer) = listener.accept().await.unwrap();
        assert_eq!(peer.ip(), target.ip());
        let mut stream = BufReader::new(stream);
        let mut line = String::new();
        stream.read_line(&mut line).await.unwrap();
        assert!(line.starts_with("NOTIFY /notify HTTP/1.1"));
        let mut length = 0;
        loop {
            line.clear();
            assert!(stream.read_line(&mut line).await.unwrap() > 0);
            if line == "\r\n" {
                break;
            }
            if let Some((name, value)) = line.split_once(':')
                && name.eq_ignore_ascii_case("content-length")
            {
                length = value.trim().parse().unwrap();
            }
        }
        let mut body = vec![0; length];
        stream.read_exact(&mut body).await.unwrap();
        assert!(
            std::str::from_utf8(&body)
                .unwrap()
                .contains("SystemUpdateID")
        );
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 0\r\n\r\n")
            .await
            .unwrap();
    })
    .await
    .expect("GENA callback");
}

#[cfg(target_os = "linux")]
async fn lan_http(
    target: std::net::SocketAddr,
    method: &str,
    path: &str,
    headers: &str,
    body: &str,
) -> (u16, Vec<u8>) {
    use std::{net::SocketAddr, time::Duration};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    tokio::time::timeout(Duration::from_secs(10), async {
        let mut socket = TcpStream::connect(target).await.unwrap();
        let host = SocketAddr::new(target.ip(), target.port());
        let message = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nContent-Length: {}\r\n{headers}\r\n{body}", body.len());
        socket.write_all(message.as_bytes()).await.unwrap();
        let mut response = Vec::new();
        socket.read_to_end(&mut response).await.unwrap();
        let end = response.windows(4).position(|bytes| bytes == b"\r\n\r\n").unwrap();
        let head = std::str::from_utf8(&response[..end]).unwrap();
        let status = head.split_whitespace().nth(1).unwrap().parse().unwrap();
        (status, response[end + 4..].to_vec())
    }).await.unwrap()
}

#[cfg(target_os = "linux")]
async fn lan_browse(target: std::net::SocketAddr, id: &str) -> String {
    let action = "urn:schemas-upnp-org:service:ContentDirectory:1";
    let body = format!(
        r#"<s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/"><s:Body><u:Browse xmlns:u="{action}"><ObjectID>{id}</ObjectID><BrowseFlag>BrowseDirectChildren</BrowseFlag><Filter>*</Filter><StartingIndex>0</StartingIndex><RequestedCount>0</RequestedCount><SortCriteria/></u:Browse></s:Body></s:Envelope>"#
    );
    let (status, xml) = lan_http(target, "POST", "/control/ContentDirectory", "", &body).await;
    let xml = std::str::from_utf8(&xml).unwrap();
    assert_eq!(status, 200, "{xml}");
    let document = roxmltree::Document::parse(xml).unwrap();
    document
        .descendants()
        .find(|node| node.has_tag_name("Result"))
        .unwrap()
        .text()
        .unwrap()
        .into()
}
