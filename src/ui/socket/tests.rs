use super::*;

#[test]
fn local_origins_follow_the_actual_listeners() {
    let addresses = ["127.0.0.2:8201".parse().unwrap()];
    let mut headers = HeaderMap::new();
    headers.insert(header::HOST, "127.0.0.2:8201".parse().unwrap());
    headers.insert(header::ORIGIN, "http://127.0.0.2:8201".parse().unwrap());
    assert!(allowed(&headers, &addresses, true));

    headers.insert(header::HOST, "127.0.0.1:8201".parse().unwrap());
    headers.insert(header::ORIGIN, "http://127.0.0.1:8201".parse().unwrap());
    assert!(!allowed(&headers, &addresses, false));

    headers.insert(header::HOST, "localhost:8201".parse().unwrap());
    headers.insert(header::ORIGIN, "http://localhost:8201".parse().unwrap());
    assert!(allowed(&headers, &addresses, true));
}

#[test]
fn browser_origins_omit_the_default_http_port() {
    let addresses = ["[::1]:80".parse().unwrap()];
    let mut headers = HeaderMap::new();
    for (host, origin) in [
        ("[::1]", "http://[::1]"),
        ("[::1]:80", "http://[::1]"),
        ("localhost", "http://localhost"),
    ] {
        headers.insert(header::HOST, host.parse().unwrap());
        headers.insert(header::ORIGIN, origin.parse().unwrap());
        assert!(allowed(&headers, &addresses, false));
        assert!(allowed(&headers, &addresses, true));
        assert!(!allowed(&headers, &["[::1]:8201".parse().unwrap()], true));
    }
}
