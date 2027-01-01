use super::*;
use std::cell::Cell;
use tokio::time::{Instant, timeout};

fn config() -> Config {
    Config {
        directories: vec![],
        home: std::path::PathBuf::new(),
        bind: Ipv4Addr::UNSPECIFIED,
        advertise: None,
        dlna_name: "Test".into(),
        dlna_port: 0,
        ui_port: 0,
        discovery: true,
        scan_seconds: 300,
        audio: crate::config::Profile::Mp3,
        buffer_mib: 2,
    }
}

fn address(ip: Option<Ipv4Addr>) -> Address {
    Address {
        ip: Arc::new(RwLock::new(ip)),
        port: 8200,
        changes: Changes::default(),
    }
}

#[tokio::test(start_paused = true)]
async fn failed_discovery_reselects_the_address_and_limits_backoff() {
    let config = config();
    let address = address(Some(Ipv4Addr::LOCALHOST));
    let start = Instant::now();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let attempts = Cell::new(0);
    let retry = supervise(
        &config,
        &address,
        || Ok(Ipv4Addr::new(127, 0, 0, attempts.get() + 1)),
        async |ip: Ipv4Addr, delay: &mut Duration| {
            let n = attempts.get();
            attempts.set(n + 1);
            let base = address.base().unwrap();
            assert_eq!(base, format!("http://{ip}:8200"));
            tx.send((start.elapsed().as_secs(), base)).unwrap();
            if n == 8 {
                *delay = Duration::from_secs(1);
            }
            anyhow::bail!("simulated socket error")
        },
    );
    tokio::select! {
        _ = retry => panic!("discovery exited"),
        _ = async {
            for (index, elapsed) in [0, 1, 3, 7, 15, 31, 63, 123, 183, 184].into_iter().enumerate() {
                let (time, base) = rx.recv().await.unwrap();
                assert_eq!(time, elapsed);
                assert_eq!(base, format!("http://127.0.0.{}:8200", index + 1));
            }
        } => {}
    }
}

#[tokio::test(start_paused = true)]
async fn offline_startup_recovers_without_ssdp_when_discovery_is_disabled() {
    let config = Config {
        discovery: false,
        ..config()
    };
    let address = address(None);
    assert_eq!(address.base(), None);
    let calls = Cell::new(0);
    let retry = supervise(
        &config,
        &address,
        || {
            calls.set(calls.get() + 1);
            anyhow::ensure!(calls.get() > 1, "offline");
            Ok(Ipv4Addr::LOCALHOST)
        },
        async |_, _: &mut Duration| panic!("SSDP is disabled"),
    );
    assert!(timeout(Duration::from_secs(5), retry).await.is_err());
    assert_eq!(calls.get(), 2);
    assert_eq!(address.base().as_deref(), Some("http://127.0.0.1:8200"));
}

#[test]
fn configured_addresses_take_precedence_over_the_route() {
    let mut config = config();
    config.bind = Ipv4Addr::LOCALHOST;
    assert_eq!(select_ip(&config, || panic!()).unwrap(), config.bind);
    let ip = Ipv4Addr::new(127, 0, 0, 2);
    config.advertise = Some(ip);
    assert_eq!(select_ip(&config, || panic!()).unwrap(), ip);
}

#[tokio::test]
async fn recovery_announces_the_published_location_and_notifies_subscribers() {
    let root = tempfile::tempdir().unwrap();
    let catalog = crate::catalog::Catalog::open(&root.path().join("test.sqlite"))
        .await
        .unwrap();
    let address = address(None);
    let (sender, mut updates) = tokio::sync::watch::channel(0);
    let listener = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let destination = (Ipv4Addr::LOCALHOST, listener.local_addr().unwrap().port());
    let base = "http://127.0.0.2:8200";
    let publish = address.changes.publish(catalog, sender);
    let check = async {
        address.publish(Some(Ipv4Addr::new(127, 0, 0, 2)));
        updates.changed().await.unwrap();
        assert_eq!(address.base().as_deref(), Some(base));
        advertise(
            &socket,
            destination,
            &address.base().unwrap(),
            "uuid:test",
            &[DEVICE],
        )
        .await
        .unwrap();
        let mut bytes = [0; 1024];
        let (size, _) = listener.recv_from(&mut bytes).await.unwrap();
        let message = std::str::from_utf8(&bytes[..size]).unwrap();
        assert!(message.contains("NTS: ssdp:alive"));
        assert!(message.contains(&format!("LOCATION: {base}/device.xml\r\n")));
        assert!(
            announcement(base, "uuid:test", DEVICE, false)
                .contains(&format!("LOCATION: {base}/device.xml\r\n"))
        );
    };
    tokio::select! {
        _ = publish => panic!("status publisher exited"),
        result = timeout(Duration::from_secs(3), check) => result.unwrap(),
    }
}
