use super::{Server, browse, logging::collect};
use serde_json::json;
use std::path::Path;

async fn set_start_immediately(server: &Server, enabled: bool) {
    let data = server
        .graphql(
            "mutation($enabled: Boolean!) { setStartImmediately(enabled: $enabled) }",
            json!({"enabled": enabled}),
        )
        .await;
    assert_eq!(data["setStartImmediately"], enabled);
}

async fn playlist(client: &reqwest::Client, origin: &str) -> String {
    client
        .get(format!("{origin}/library.m3u"))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .text()
        .await
        .unwrap()
}

#[tokio::test]
async fn playlist_delivery_switches_on_both_listeners_and_survives_restart() {
    let binary = Path::new(env!("CARGO_BIN_EXE_hibari"));
    let mut server = Server::start(binary).await;
    let library = server.wait_for(1).await;
    let id = library["items"][0]["id"].as_str().unwrap();
    let status = "{ status { startImmediately } }";
    assert_eq!(
        server.graphql(status, json!({})).await["status"]["startImmediately"],
        false
    );

    let client = reqwest::Client::new();
    let list = playlist(&client, &server.dlna).await;
    let path = list.lines().last().unwrap();
    assert!(path.starts_with("media/"));
    let url = format!("{}/{path}", server.dlna);
    let full = client
        .get(&url)
        .header("Range", "bytes=0-")
        .send()
        .await
        .unwrap();
    assert_eq!(full.status(), 206);
    assert_eq!(full.headers()["accept-ranges"], "bytes");
    let bytes = full.bytes().await.unwrap();
    let measure = collect(&server, 1, |row| {
        row["kind"] == "transcode" && row["event"] == "started"
    })
    .await;
    assert_eq!(measure[0]["trigger"], "measure");
    assert!(
        browse(&server, id, "BrowseMetadata", 0, 0)
            .await
            .contains("DLNA.ORG_OP=01")
    );

    set_start_immediately(&server, true).await;
    for (origin, range) in [(&server.dlna, "bytes=0-"), (&server.ui, "bytes=1024-2047")] {
        assert_eq!(playlist(&client, origin).await, list);
        let url = format!("{origin}/{path}");
        let response = client
            .get(&url)
            .header("Range", range)
            .send()
            .await
            .unwrap();
        assert_immediate(&response);
        assert_eq!(response.bytes().await.unwrap(), bytes);
        let head = client.head(url).send().await.unwrap();
        assert_immediate(&head);
        assert!(head.bytes().await.unwrap().is_empty());
        let original = path.strip_suffix("mp3").unwrap();
        let response = client
            .get(format!("{origin}/{original}original"))
            .header("Range", "bytes=0-3")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 206);
        assert_eq!(response.headers()["accept-ranges"], "bytes");
        assert_eq!(&response.bytes().await.unwrap()[..], b"fLaC");
    }
    assert!(
        browse(&server, id, "BrowseMetadata", 0, 0)
            .await
            .contains("DLNA.ORG_OP=00")
    );

    server.restart(binary);
    assert_eq!(
        server.graphql(status, json!({})).await["status"]["startImmediately"],
        true
    );
    server.logs.lock().unwrap().clear();
    let url = format!("{}/{path}", server.dlna);
    let response = client
        .get(&url)
        .header("Range", "bytes=0-")
        .send()
        .await
        .unwrap();
    assert_immediate(&response);
    assert_eq!(response.bytes().await.unwrap(), bytes);
    let logs = collect(&server, 1, |row| {
        row["kind"] == "transcode" && row["event"] == "started"
    })
    .await;
    assert_eq!(logs[0]["trigger"], "stream");

    set_start_immediately(&server, false).await;
    let response = client
        .get(url)
        .header("Range", "bytes=0-127")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 206);
    assert_eq!(&response.bytes().await.unwrap()[..], &bytes[..128]);
}

fn assert_immediate(response: &reqwest::Response) {
    let headers = response.headers();
    assert_eq!(response.status(), 200);
    assert_eq!(headers["accept-ranges"], "none");
    assert!(!headers.contains_key("content-range"));
    assert!(
        headers["contentfeatures.dlna.org"]
            .to_str()
            .unwrap()
            .contains("DLNA.ORG_OP=00")
    );
}
