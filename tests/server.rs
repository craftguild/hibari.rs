mod common;
#[path = "common/delivery.rs"]
mod delivery;
#[path = "common/directory.rs"]
mod directory;
#[path = "common/logging.rs"]
mod logging;
#[path = "common/network.rs"]
mod network;
#[path = "common/queue.rs"]
mod queue;
#[path = "common/server.rs"]
mod server;
use serde_json::{Value, json};
use server::Server;
use std::{fs, path::Path};

impl Server {
    pub async fn status(&self) -> Value {
        self.graphql("{ status { sessions { session index buffered prepared stalls stallMs skipMs } traffic { read delivered } } }", json!({})).await["status"].clone()
    }

    pub async fn open(
        &self,
        library: &Value,
        session: uuid::Uuid,
        selected: &Value,
        shuffle: bool,
    ) -> Value {
        self.graphql("mutation($input: OpenQueueInput!) { openQueue(input:$input) { id count current { profile url occurrence } } }", json!({
            "input": {
                "session":session,"selected":selected,"revision":library["revision"],"shuffle":shuffle,
                "selection":{"page":0,"search":"","musicOnly":false},
                "audio":{"format":"MP3","mode":"FIXED","value":192}
            }
        })).await["openQueue"].clone()
    }

    pub async fn update(&self, input: Value) -> Value {
        self.graphql("mutation($input: PlaybackUpdate!) { updatePlayback(input:$input) { prefixes { index bytes } } }",
            json!({"input":input})).await["updatePlayback"].clone()
    }
}

#[tokio::test]
async fn sorted_library_and_queue_share_the_order_across_pages() {
    let server = Server::start(Path::new(env!("CARGO_BIN_EXE_hibari"))).await;
    let music = server.root.path().join("Music");
    let data = common::flac(1);
    for i in 1..=51 {
        fs::write(music.join(format!("Track {i}.flac")), &data).unwrap();
    }
    let library = server.wait_for(52).await;
    let mut filter = json!({
        "search":"Track","page":0,"musicOnly":true,"sort":{"key":"TITLE","direction":"DESC"}
    });
    let query =
        "query($input:LibraryInput!) { library(input:$input) { total items { id title } } }";
    let first = server.graphql(query, json!({"input":filter})).await;
    let items = &first["library"]["items"];
    assert_eq!(first["library"]["total"], 51);
    assert_eq!(items[0]["title"], "Track 51");
    assert_eq!(items[49]["title"], "Track 2");
    let queue = server.graphql(
        "mutation($input: OpenQueueInput!) { openQueue(input:$input) { count index previous {item {title}} next {item {id title}} } }",
        json!({"input":{
            "session":uuid::Uuid::new_v4(), "revision":library["revision"],
            "selection":filter, "selected":items[49]["id"], "shuffle":false, "audio":{"format":"ORIGINAL"}
        }}),
    ).await;
    filter["page"] = json!(1);
    let second = server.graphql(query, json!({"input":filter})).await;
    let queue = &queue["openQueue"];
    assert_eq!(queue["count"], 51);
    assert_eq!(queue["index"], 49);
    assert_eq!(queue["previous"]["item"]["title"], "Track 3");
    assert_eq!(queue["next"]["item"], second["library"]["items"][0]);
    assert_eq!(queue["next"]["item"]["title"], "Track 1");
}

#[tokio::test]
async fn playlist_uses_the_requested_origin_and_the_dlna_profiles() {
    let server = Server::start(Path::new(env!("CARGO_BIN_EXE_hibari"))).await;
    let folder = server.root.path().join("Music");
    fs::write(
        folder.join("音楽\n#EXTVLCOPT:example.flac"),
        common::flac(1),
    )
    .unwrap();
    fs::copy("tests/fixtures/silent.mp4", folder.join("Clip.mp4")).unwrap();
    let library = server.wait_for(3).await;
    let mut playlist_items = library["items"].as_array().unwrap().clone();
    playlist_items.sort_by(|left, right| left["title"].as_str().cmp(&right["title"].as_str()));
    let folders = server
        .graphql("{ folders(page:0) { nodes { id } } }", json!({}))
        .await;
    assert_eq!(
        folders["folders"]["nodes"][0]["id"],
        folder.to_str().unwrap()
    );
    let client = reqwest::Client::new();
    for origin in [&server.dlna, &server.ui] {
        let url = reqwest::Url::parse(&format!("{origin}/library.m3u")).unwrap();
        let response = client.get(url.clone()).send().await.unwrap();
        assert_eq!(
            response.headers()["content-type"],
            "audio/x-mpegurl; charset=utf-8"
        );
        assert_eq!(response.headers()["cache-control"], "no-store");
        let list = response.text().await.unwrap();
        assert!(list.starts_with("#EXTM3U\n"));
        assert!(list.contains("音楽 #EXTVLCOPT:example"));
        assert_eq!(list.lines().count(), 7);
        for (i, path) in list.lines().skip(2).step_by(2).enumerate() {
            let item = &playlist_items[i];
            let video = !item["video"].as_str().unwrap().is_empty();
            let profile = if video { "original" } else { "mp3" };
            assert_eq!(
                path,
                format!(
                    "media/{}/{}/{profile}",
                    item["id"].as_str().unwrap(),
                    item["version"].as_str().unwrap()
                )
            );
            let response = client
                .get(url.join(path).unwrap())
                .send()
                .await
                .unwrap()
                .error_for_status()
                .unwrap();
            assert_eq!(
                response.headers()["content-type"],
                if video { "video/mp4" } else { "audio/mpeg" }
            );
            assert!(!response.bytes().await.unwrap().is_empty());
        }
        assert_eq!(client.post(url).send().await.unwrap().status(), 405);
    }
    assert_eq!(
        reqwest::Client::new()
            .post(format!("{}/graphql", server.dlna))
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
}

#[tokio::test]
async fn covers_are_versioned_and_private_to_the_browser() {
    let server = Server::start(Path::new(env!("CARGO_BIN_EXE_hibari"))).await;
    let file = server.root.path().join("Music/Cover.flac");
    fs::copy("tests/fixtures/cover.flac", &file).unwrap();
    let library = server.wait_for(2).await;
    let items = library["items"].as_array().unwrap();
    let item = items.iter().find(|item| item["title"] == "Cover").unwrap();
    assert_eq!(item["hasCover"], true);
    assert_eq!(items[0]["hasCover"], false);
    let id = item["id"].as_str().unwrap();
    let version = item["version"].as_str().unwrap();
    let path = format!("/cover/{id}/{version}");
    let response = reqwest::get(format!("{}{path}", server.ui)).await.unwrap();
    assert_eq!(response.headers()["content-type"], "image/png");
    assert_eq!(
        response.headers()["cache-control"],
        "private, max-age=86400"
    );
    assert!(
        response
            .bytes()
            .await
            .unwrap()
            .starts_with(b"\x89PNG\r\n\x1a\n")
    );
    for url in [
        format!("{}{path}", server.dlna),
        format!("{}/cover/{id}/old", server.ui),
    ] {
        assert_eq!(reqwest::get(url).await.unwrap().status(), 404);
    }
    fs::write(file, common::flac(1)).unwrap();
    assert_eq!(
        reqwest::get(format!("{}{path}", server.ui))
            .await
            .unwrap()
            .status(),
        404
    );
}

#[tokio::test]
async fn subscribes_to_catalog_updates_and_rejects_unrelated_callbacks() {
    check_event_subscription(
        r#"dlna.bind = ["127.0.0.1"]"#,
        "127.0.0.1:0",
        "<http://192.0.2.30/notify>",
    )
    .await;
}

#[tokio::test]
async fn subscribes_to_ipv6_catalog_updates_and_rejects_unrelated_callbacks() {
    check_event_subscription(
        r#"dlna.bind = ["::1"]"#,
        "[::1]:0",
        "<http://[2001:db8::30]/notify>",
    )
    .await;
}

async fn check_event_subscription(network: &str, listener: &str, unrelated: &str) {
    let server =
        Server::start_with_network(Path::new(env!("CARGO_BIN_EXE_hibari")), network, |_| {
            String::new()
        })
        .await;
    server.wait_for(1).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let endpoint = format!("{}/event/ContentDirectory", server.dlna);
    let listen = tokio::net::TcpListener::bind(listener).await.unwrap();
    let callback = format!("<http://{}/notify>", listen.local_addr().unwrap());
    let (tx, mut rx) = tokio::sync::mpsc::channel(4);
    let receiver = axum::Router::new().route(
        "/notify",
        axum::routing::any(move |headers: axum::http::HeaderMap, body: String| {
            let tx = tx.clone();
            async move {
                tx.send((headers, body)).await.unwrap();
                axum::http::StatusCode::OK
            }
        }),
    );
    let task = tokio::spawn(async move {
        axum::serve(listen, receiver).await.unwrap();
    });
    let subscribe = |url: &str| {
        client
            .request(
                reqwest::Method::from_bytes(b"SUBSCRIBE").unwrap(),
                &endpoint,
            )
            .header("NT", "upnp:event")
            .header("CALLBACK", url)
            .send()
    };
    assert_eq!(subscribe(unrelated).await.unwrap().status(), 412);
    let response = subscribe(&callback)
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    let sid = response.headers()["sid"].clone();
    let (headers, body) = tokio::time::timeout(std::time::Duration::from_secs(4), rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(headers["sid"], sid);
    assert_eq!(headers["seq"], "0");
    assert!(body.contains("<SystemUpdateID>1</SystemUpdateID>"));
    fs::remove_file(server.root.path().join("Music/A & B.flac")).unwrap();
    server.wait_for(0).await;
    let (headers, body) = tokio::time::timeout(std::time::Duration::from_secs(4), rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(headers["seq"], "1");
    assert!(body.contains("<SystemUpdateID>2</SystemUpdateID>"));
    client
        .request(
            reqwest::Method::from_bytes(b"UNSUBSCRIBE").unwrap(),
            endpoint,
        )
        .header("sid", sid)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    task.abort();
}

async fn browse(server: &Server, id: &str, flag: &str, start: usize, count: usize) -> String {
    browse_sorted(server, id, flag, start, count, "").await
}

async fn browse_sorted(
    server: &Server,
    id: &str,
    flag: &str,
    start: usize,
    count: usize,
    sort: &str,
) -> String {
    browse_at(&server.dlna, id, flag, start, count, sort).await
}

async fn browse_at(
    base: &str,
    id: &str,
    flag: &str,
    start: usize,
    count: usize,
    sort: &str,
) -> String {
    let action = "urn:schemas-upnp-org:service:ContentDirectory:1";
    let body = format!(
        r#"<s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/"><s:Body><u:Browse xmlns:u="{action}"><ObjectID>{id}</ObjectID><BrowseFlag>{flag}</BrowseFlag><Filter>*</Filter><StartingIndex>{start}</StartingIndex><RequestedCount>{count}</RequestedCount><SortCriteria>{sort}</SortCriteria></u:Browse></s:Body></s:Envelope>"#
    );
    let text = reqwest::Client::builder()
        .no_proxy()
        .build()
        .unwrap()
        .post(format!("{base}/control/ContentDirectory"))
        .body(body)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .text()
        .await
        .unwrap();
    let document = roxmltree::Document::parse(&text).unwrap();
    document
        .descendants()
        .find(|n| n.has_tag_name("Result"))
        .unwrap()
        .text()
        .unwrap()
        .into()
}

#[tokio::test]
async fn dlna_name_round_trips_in_the_device_and_root_descriptions() {
    let name = "リビング & <Music> \"A\" 'B'";
    let settings = format!("dlna.name = {}", toml::Value::String(name.into()));
    let server =
        Server::start_with_config(Path::new(env!("CARGO_BIN_EXE_hibari")), &settings).await;
    let device = reqwest::get(format!("{}/device.xml", server.dlna))
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let root = browse(&server, "0", "BrowseMetadata", 0, 1).await;
    for (xml, tag) in [(&device, "friendlyName"), (&root, "title")] {
        let doc = roxmltree::Document::parse(xml).unwrap();
        let element = doc
            .descendants()
            .find(|node| node.has_tag_name(tag))
            .unwrap();
        assert_eq!(element.text(), Some(name));
    }
}

#[tokio::test]
async fn discovers_and_streams_a_library_over_dlna_and_the_ui() {
    let server = Server::start(Path::new(env!("CARGO_BIN_EXE_hibari"))).await;
    let client = reqwest::Client::new();
    let device = client
        .get(format!("{}/device.xml", server.dlna))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(device.contains("MediaServer:1"));
    assert!(device.contains("<friendlyName>hibari</friendlyName>"));
    assert!(device.contains("<modelName>hibari.rs</modelName>"));
    let root = browse(&server, "0", "BrowseMetadata", 0, 1).await;
    assert!(root.contains("<dc:title>hibari</dc:title>"));
    assert!(device.contains("ConnectionManager:1"));
    assert!(device.contains("ContentDirectory:1"));
    assert_eq!(
        client
            .post(format!("{}/graphql", server.dlna))
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
    let folders = browse(&server, "0", "BrowseDirectChildren", 0, 0).await;
    let doc = roxmltree::Document::parse(&folders).unwrap();
    let folder = doc
        .descendants()
        .find(|n| n.has_tag_name("container"))
        .unwrap()
        .attribute("id")
        .unwrap();
    let tracks = browse(&server, folder, "BrowseDirectChildren", 0, 1).await;
    let doc = roxmltree::Document::parse(&tracks).unwrap();
    assert!(tracks.contains("A &amp; B"));
    assert!(tracks.contains("DLNA.ORG_OP=01"));
    let uri = doc
        .descendants()
        .find(|n| n.has_tag_name("res"))
        .unwrap()
        .text()
        .unwrap();
    let mp3 = client.get(uri).send().await.unwrap();
    assert_eq!(mp3.headers()["content-type"], "audio/mpeg");
    assert_eq!(mp3.headers()["accept-ranges"], "bytes");
    assert!(!mp3.headers().contains_key("content-length"));
    let bytes = mp3.bytes().await.unwrap();
    assert!(bytes.len() > 48000);
    let original = uri.replace("/mp3", "/original");
    let response = client
        .get(&original)
        .header("Range", "bytes=0-3")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 206);
    assert_eq!(&response.bytes().await.unwrap()[..], b"fLaC");
    assert_eq!(
        client
            .get(&original)
            .header("Range", "bytes=9999999-")
            .send()
            .await
            .unwrap()
            .status(),
        416
    );
    let file = server.root.path().join("Music/Second.flac");
    fs::write(&file, common::flac(1)).unwrap();
    let library = server.wait_for(2).await;
    assert!(
        browse(&server, folder, "BrowseDirectChildren", 1, 1)
            .await
            .contains("Second")
    );
    let id = library["items"][0]["id"].as_str().unwrap();
    assert!(
        browse(&server, id, "BrowseMetadata", 0, 0)
            .await
            .contains("A &amp; B")
    );
    let session = uuid::Uuid::new_v4();
    let queue = server.open(&library, session, &json!(id), false).await;
    assert_eq!(queue["current"]["profile"], "mp3");
    let status = server.status().await;
    assert_eq!(status["sessions"][0]["session"], session.to_string());

    assert!(
        !server.graphql("{status{peers{name}}}", json!({})).await["status"]["peers"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    fs::remove_file(file).unwrap();
    server.wait_for(1).await;
}

#[tokio::test]
async fn slow_skips_adjust_the_shared_plan_and_a_stall_cancels_pending_work() {
    let server = Server::start(Path::new(env!("CARGO_BIN_EXE_hibari"))).await;
    for n in 1..=6 {
        fs::write(
            server.root.path().join(format!("Music/Track {n}.flac")),
            common::flac(2),
        )
        .unwrap();
    }
    let library = server.wait_for(7).await;
    let item = &library["items"][0]["id"];
    let first = uuid::Uuid::new_v4();
    let second = uuid::Uuid::new_v4();
    let a = server.open(&library, first, item, false).await["id"].clone();
    let b = server.open(&library, second, item, false).await["id"].clone();
    let update = |session, queue: &serde_json::Value, sequence: usize, attempt, waiting| {
        server.update(json!({
            "session":session, "queue":queue, "sequence":sequence.to_string(), "state":"PLAYING", "index":0, "occurrence":"0",
            "durationMs":"30000","aheadMs":"6000","positionMs":"0","attempt":attempt,"waiting":waiting,
            "repeatAll":false,"repeatOne":false,"seeking":false
        }))
    };
    assert_eq!(
        update(first, &a, 1, None, false).await["prefixes"],
        json!([])
    );
    assert_eq!(
        update(second, &b, 1, None, false).await["prefixes"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    let sample = |id: usize, stalls: usize, ms: usize| {
        json!({
            "id":id.to_string(),"reason":"SKIP","startMs":"650","stalls":stalls.to_string(),"stallMs":ms.to_string()
        })
    };
    for sequence in 2..=4 {
        update(first, &a, sequence, Some(sample(sequence, 0, 0)), false).await;
    }
    let plan = update(second, &b, 2, None, false).await;
    assert_eq!(plan["prefixes"].as_array().unwrap().len(), 4);
    assert_eq!(plan["prefixes"][0]["bytes"], "144000");
    update(first, &a, 5, Some(sample(4, 1, 0)), true).await;
    assert_eq!(
        update(second, &b, 3, None, false).await["prefixes"],
        json!([])
    );
    update(first, &a, 6, Some(sample(4, 1, 130)), false).await;
    let plan = update(second, &b, 4, None, false).await;
    assert_eq!(plan["prefixes"].as_array().unwrap().len(), 2);
    assert_eq!(plan["prefixes"][0]["bytes"], "72000");
    let status = server.status().await;
    let row = status["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["session"] == first.to_string())
        .unwrap();
    assert_eq!(row["stalls"], "1");
    assert_eq!(row["stallMs"], "130");
    assert_eq!(row["skipMs"], "650");
}

#[tokio::test]
async fn independent_renderer_windows_advance_and_release_on_close() {
    let server = Server::start(Path::new(env!("CARGO_BIN_EXE_hibari"))).await;
    server
        .graphql("mutation { setStartImmediately(enabled: true) }", json!({}))
        .await;
    let client = reqwest::Client::new();
    let path = server.root.path().join("Music/0Long.avi");
    fs::copy("tests/fixtures/silent.avi", &path).unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(2 * 1048576)
        .unwrap();
    let library = server.wait_for(2).await;
    let items = library["items"].as_array().unwrap();
    let video = items.iter().find(|item| item["title"] == "0Long").unwrap();
    let mut sessions = vec![];
    for shuffle in [false, true] {
        let id = uuid::Uuid::new_v4();
        let queue = server.open(&library, id, &video["id"], shuffle).await;
        assert_eq!(queue["current"]["profile"], "original");
        sessions.push((id, queue["id"].as_str().unwrap().to_string()));
    }
    let status = || async {
        server.status().await["sessions"]
            .as_array()
            .unwrap()
            .clone()
    };
    let report = |n: usize, sequence: usize, index: usize, seeking: bool| {
        let (id, queue) = &sessions[n];
        server.update(json!({
            "session":id,"queue":queue,"index":index,"occurrence":index.to_string(),"state":"PLAYING","sequence":sequence.to_string(),
            "aheadMs":"12000","positionMs":"0","durationMs":"20000","repeatAll":true,"seeking":seeking,
            "repeatOne":false,"waiting":false
        }))
    };
    for n in 0..2 {
        let plan = report(n, 1, 1, false).await;
        if n == 1 {
            assert_eq!(plan["prefixes"][0]["index"], 0);
            assert_eq!(plan["prefixes"][0]["bytes"], "512000");
        }
    }
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let rows = status().await;
            if rows
                .iter()
                .all(|s| s["buffered"] == "512000" && s["prepared"] == 1)
            {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    let traffic = server.status().await;
    let read = traffic["traffic"]["read"]
        .as_str()
        .unwrap()
        .parse::<u64>()
        .unwrap();
    assert!((512000..=512000 + 32768).contains(&read));
    assert_eq!(traffic["traffic"]["delivered"], "0");
    let (id, queue) = &sessions[0];
    let prefix = format!(
        "{}/player/media/{}/{}/original?session={id}&queue={queue}&index=0",
        server.ui,
        video["id"].as_str().unwrap(),
        video["version"].as_str().unwrap()
    );
    let get = |limit: usize| {
        client
            .get(&prefix)
            .header("Range", format!("bytes=0-{limit}"))
            .send()
    };
    assert_eq!(get(1048576).await.unwrap().status(), 409);
    let response = get(1023).await.unwrap();
    assert_eq!(response.status(), 206);
    assert_eq!(response.bytes().await.unwrap().len(), 1024);
    let extension = client
        .get(&prefix)
        .header("Range", "bytes=1024-2047")
        .send()
        .await
        .unwrap();
    assert_eq!(extension.status(), 206);
    assert_eq!(
        extension.headers()["content-range"],
        "bytes 1024-2047/2097152"
    );
    assert_eq!(
        &extension.bytes().await.unwrap()[..],
        &fs::read(&path).unwrap()[1024..2048]
    );
    report(0, 2, 0, true).await;
    report(0, 1, 1, false).await;
    let rows = status().await;
    assert!(rows.iter().all(|s| s["buffered"] == "0"));
    assert_eq!(
        rows.iter()
            .find(|s| s["session"] == id.to_string())
            .unwrap()["index"],
        0
    );
    assert_eq!(get(1023).await.unwrap().status(), 409);
    report(0, 3, 0, false).await;
    let rows = status().await;
    assert!(
        rows.iter()
            .all(|s| s["buffered"].as_str().unwrap().parse::<u64>().unwrap() <= 1048576)
    );
    let traffic = server.status().await;
    assert_eq!(traffic["traffic"]["delivered"], "2048");
    for (id, queue) in sessions {
        let data = server.graphql("mutation($session:ID!, $queue:ID!) { closeSession(session:$session,queue:$queue) }", json!({"session":id, "queue":queue})).await;
        assert_eq!(data["closeSession"], true);
    }
    assert!(status().await.is_empty());
}

#[tokio::test]
async fn dlna_reuses_a_measured_conversion_for_a_later_tail_request() {
    let server = Server::start_with_audio(Path::new(env!("CARGO_BIN_EXE_hibari")), "opus").await;
    let item = &server.wait_for(1).await["items"][0];
    let url = format!(
        "{}/media/{}/{}/opus",
        server.dlna,
        item["id"].as_str().unwrap(),
        item["version"].as_str().unwrap()
    );
    let client = reqwest::Client::new();
    let traffic = || async {
        let status = server.status().await;
        status["traffic"]["read"]
            .as_str()
            .unwrap()
            .parse::<u64>()
            .unwrap()
    };
    let response = client
        .get(&url)
        .header("Range", "bytes=0-")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 206);
    let full = response.bytes().await.unwrap();
    let read = traffic().await;
    assert!(read > 0);
    let prefix = client
        .get(&url)
        .header("Range", "bytes=0-1")
        .send()
        .await
        .unwrap();
    assert_eq!(prefix.status(), 206);
    assert_eq!(
        prefix.headers()["content-range"],
        format!("bytes 0-1/{}", full.len())
    );
    assert_eq!(&prefix.bytes().await.unwrap()[..], &full[..2]);
    let start = full.len() - 128;
    let tail = client
        .get(&url)
        .header("Range", format!("bytes={start}-"))
        .send()
        .await
        .unwrap();
    assert_eq!(tail.status(), 206);
    assert_eq!(
        tail.headers()["content-range"],
        format!("bytes {start}-{}/{}", full.len() - 1, full.len())
    );
    assert_eq!(&tail.bytes().await.unwrap()[..], &full[start..]);
    assert_eq!(traffic().await, read);
}

#[tokio::test]
async fn converted_ranges_can_cross_the_buffer_limit() {
    let server = Server::start_with_audio(Path::new(env!("CARGO_BIN_EXE_hibari")), "opus").await;
    let path = server.root.path().join("Music/Long.flac");
    fs::write(&path, common::flac(85)).unwrap();
    let library = server.wait_for(2).await;
    let item = library["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["title"] == "Long")
        .unwrap();
    let url = format!(
        "{}/media/{}/{}/opus",
        server.dlna,
        item["id"].as_str().unwrap(),
        item["version"].as_str().unwrap()
    );
    let client = reqwest::Client::new();
    let full = client
        .get(&url)
        .send()
        .await
        .unwrap()
        .bytes()
        .await
        .unwrap();
    let size = full.len();
    let capacity = 1024 * 1024;
    assert!(size > capacity + 256);
    for (range, start, end) in [
        ("bytes=-128".to_owned(), size - 128, size),
        ("bytes=1024-".to_owned(), 1024, size),
        (
            format!("bytes={}-{}", capacity - 64, capacity + 63),
            capacity - 64,
            capacity + 64,
        ),
        (
            format!("bytes={}-{}", capacity + 1, capacity + 128),
            capacity + 1,
            capacity + 129,
        ),
    ] {
        let response = client
            .get(&url)
            .header("Range", &range)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 206, "{range}");
        assert_eq!(
            response.headers()["content-length"],
            (end - start).to_string()
        );
        let total = if range.ends_with('-') || range.starts_with("bytes=-") {
            size.to_string()
        } else {
            "*".to_string()
        };
        assert_eq!(
            response.headers()["content-range"],
            format!("bytes {start}-{}/{total}", end - 1)
        );
        assert_eq!(&response.bytes().await.unwrap()[..], &full[start..end]);
    }
}

#[tokio::test]
async fn media_ranges_match_the_full_stream_on_both_listeners() {
    let client = reqwest::Client::new();
    for profile in ["mp3", "opus"] {
        let server =
            Server::start_with_audio(Path::new(env!("CARGO_BIN_EXE_hibari")), profile).await;
        let folder = server.root.path().join("Music");
        fs::copy("tests/fixtures/silent.wav", folder.join("Sample.wav")).unwrap();
        fs::copy("tests/fixtures/silent.mp4", folder.join("Clip.mp4")).unwrap();
        let library = server.wait_for(3).await;
        for item in library["items"].as_array().unwrap() {
            for output in [profile, "original"] {
                let path = format!(
                    "/media/{}/{}/{output}",
                    item["id"].as_str().unwrap(),
                    item["version"].as_str().unwrap()
                );
                // Exercise the UI before another request can establish the converted length.
                let direct = output == "original";
                let initial = client
                    .get(format!("{}/player{path}", server.ui))
                    .header("Range", "bytes=0-")
                    .send()
                    .await
                    .unwrap();
                if !direct {
                    assert_eq!(initial.status(), 200);
                    assert!(!initial.headers().contains_key("content-length"));
                }
                let initial = initial.bytes().await.unwrap();
                let full = client
                    .get(format!("{}{path}", server.dlna))
                    .send()
                    .await
                    .unwrap()
                    .error_for_status()
                    .unwrap()
                    .bytes()
                    .await
                    .unwrap();
                assert_eq!(initial, full);
                let size = full.len();
                for (origin, route) in [(&server.ui, "/player"), (&server.dlna, "")] {
                    let url = format!("{origin}{route}{path}");
                    let stream = client
                        .get(&url)
                        .header("Range", "bytes=0-")
                        .send()
                        .await
                        .unwrap();
                    let seekable = direct || origin == &server.dlna;
                    // A live conversion can supply the exact size even to an ordinary UI request.
                    if seekable || stream.status() == 206 {
                        assert_eq!(stream.status(), 206);
                        assert_eq!(stream.headers()["accept-ranges"], "bytes");
                        assert_eq!(stream.headers()["content-length"], size.to_string());
                        assert_eq!(
                            stream.headers()["content-range"],
                            format!("bytes 0-{}/{size}", size - 1)
                        );
                    } else {
                        assert_eq!(stream.status(), 200);
                        assert!(!stream.headers().contains_key("content-length"));
                    }
                    if origin == &server.dlna {
                        assert!(
                            stream.headers()["contentfeatures.dlna.org"]
                                .to_str()
                                .unwrap()
                                .contains("DLNA.ORG_OP=01")
                        );
                    }
                    assert_eq!(stream.bytes().await.unwrap(), full);
                    for (range, start, end) in [
                        ("bytes=0-1", 0, 2),
                        ("bytes=0-0", 0, 1),
                        ("bytes=100-127", 100, 128),
                        ("bytes=-128", size - 128, size),
                        ("bytes=-999999", 0, size),
                        ("bytes=0-999999", 0, size),
                    ] {
                        let response = client
                            .get(&url)
                            .header("Range", range)
                            .send()
                            .await
                            .unwrap();
                        assert_eq!(response.status(), 206, "{url} {range}");
                        assert_eq!(response.headers()["accept-ranges"], "bytes");
                        assert_eq!(
                            response.headers()["content-length"],
                            (end - start).to_string()
                        );
                        let reported = &response.headers()["content-range"];
                        // A bounded probe can arrive without a retained length on either listener.
                        // Only an original file or a range reaching EOF always has a known total.
                        let total = if !direct && end < size && reported.as_bytes().ends_with(b"/*")
                        {
                            "*".to_owned()
                        } else {
                            size.to_string()
                        };
                        assert_eq!(reported, &format!("bytes {start}-{}/{total}", end - 1));
                        assert_eq!(&response.bytes().await.unwrap()[..], &full[start..end]);
                    }
                    let response = client
                        .get(&url)
                        .header("Range", format!("bytes={size}-"))
                        .send()
                        .await
                        .unwrap();
                    assert_eq!(response.status(), 416);
                    assert_eq!(
                        response.headers()["content-range"],
                        format!("bytes */{size}")
                    );
                    if !direct && origin == &server.ui {
                        let response = client
                            .get(format!("{url}?seekable=true"))
                            .header("Range", "bytes=0-")
                            .send()
                            .await
                            .unwrap();
                        assert_eq!(response.status(), 206);
                        assert_eq!(response.headers()["accept-ranges"], "bytes");
                        assert_eq!(response.headers()["content-length"], size.to_string());
                        assert_eq!(
                            response.headers()["content-range"],
                            format!("bytes 0-{}/{size}", size - 1)
                        );
                        assert_eq!(response.bytes().await.unwrap(), full);
                    }
                }
            }
        }
    }
}

#[tokio::test]
async fn a_prefix_probe_does_not_decode_the_rest_of_the_track() {
    let server = Server::start(Path::new(env!("CARGO_BIN_EXE_hibari"))).await;
    let path = server.root.path().join("Music/Truncated.flac");
    let mut input = common::flac(4);
    input.truncate(input.len() / 2);
    fs::write(&path, input).unwrap();
    let mut output = Vec::new();
    assert!(
        hibari::codec::transcode(
            fs::File::open(&path).unwrap(),
            &path,
            hibari::config::Profile::Mp3,
            &mut output,
        )
        .is_err()
    );
    let library = server.wait_for(2).await;
    let item = library["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["title"] == "Truncated")
        .unwrap();
    let url = format!(
        "{}/media/{}/{}/mp3",
        server.dlna,
        item["id"].as_str().unwrap(),
        item["version"].as_str().unwrap()
    );
    let client = reqwest::Client::new();
    let response = client
        .get(&url)
        .header("Range", "bytes=0-1")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 206);
    assert_eq!(response.headers()["content-range"], "bytes 0-1/*");
    assert_eq!(&response.bytes().await.unwrap()[..], &output[..2]);
    let head = client
        .head(&url)
        .header("Range", "bytes=0-1")
        .send()
        .await
        .unwrap();
    assert_eq!(head.status(), 200);
    assert_eq!(head.headers()["accept-ranges"], "bytes");
    assert!(!head.headers().contains_key("content-length"));
}

#[tokio::test]
async fn converted_ranges_and_audio_extraction_work_through_the_ui() {
    let server = Server::start(Path::new(env!("CARGO_BIN_EXE_hibari"))).await;
    let client = reqwest::Client::new();
    fs::copy(
        "tests/fixtures/silent.mp4",
        server.root.path().join("Music/Clip.mp4"),
    )
    .unwrap();
    let library = server.wait_for(2).await;
    let video = library["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["video"] == "H.264")
        .unwrap();
    let path = format!(
        "{}/player/media/{}/{}",
        server.ui,
        video["id"].as_str().unwrap(),
        video["version"].as_str().unwrap()
    );
    let response = client
        .get(format!("{path}/mp3"))
        .header("Range", "bytes=0-1")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 206);
    assert_eq!(response.headers()["content-type"], "audio/mpeg");
    assert_eq!(response.headers()["content-range"], "bytes 0-1/*");
    assert_eq!(response.bytes().await.unwrap().len(), 2);
    let response = client.get(format!("{path}/original")).send().await.unwrap();
    assert_eq!(response.headers()["content-type"], "video/mp4");
    assert_eq!(
        response.bytes().await.unwrap().as_ref(),
        include_bytes!("fixtures/silent.mp4")
    );
}

#[tokio::test]
async fn graphql_is_private_and_publishes_changes_across_the_unix_socket() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::{
        connect_async,
        tungstenite::{Message, client::IntoClientRequest},
    };
    let server = Server::start(Path::new(env!("CARGO_BIN_EXE_hibari"))).await;
    let client = reqwest::Client::new();
    for path in [
        "/api/library",
        "/api/status",
        "/api/queue",
        "/api/session/example",
    ] {
        assert_eq!(
            client
                .get(format!("{}{path}", server.ui))
                .send()
                .await
                .unwrap()
                .status(),
            404
        );
    }
    let endpoint = format!("{}/graphql", server.ui);
    let response = client
        .post(&endpoint)
        .header("Origin", "https://other.invalid")
        .json(&json!({"query":"{status{count}}"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 403);
    let request = |origin: &str| {
        let mut request = endpoint
            .replace("http:", "ws:")
            .into_client_request()
            .unwrap();
        request
            .headers_mut()
            .insert("origin", origin.parse().unwrap());
        request.headers_mut().insert(
            "sec-websocket-protocol",
            "graphql-transport-ws".parse().unwrap(),
        );
        request
    };
    assert!(
        connect_async(request("https://other.invalid"))
            .await
            .is_err()
    );
    let (mut socket, response) = connect_async(request(&server.ui)).await.unwrap();
    assert_eq!(
        response.headers()["sec-websocket-protocol"],
        "graphql-transport-ws"
    );
    socket
        .send(Message::text(r#"{"type":"connection_init"}"#))
        .await
        .unwrap();
    async fn read(
        socket: &mut tokio_tungstenite::WebSocketStream<
            tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
        >,
    ) -> Value {
        let message = tokio::time::timeout(std::time::Duration::from_secs(5), socket.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        serde_json::from_str(message.to_text().unwrap()).unwrap()
    }
    assert_eq!(read(&mut socket).await["type"], "connection_ack");
    let subscribe = json!({"type":"subscribe","id":"changes","payload":{"query":"subscription { updates { revision statusRevision } }"}});
    socket
        .send(Message::text(subscribe.to_string()))
        .await
        .unwrap();
    let initial = read(&mut socket).await["payload"]["data"]["updates"].clone();
    assert_eq!(initial["revision"], server.wait_for(1).await["revision"]);
    fs::write(server.root.path().join("Music/Added.flac"), common::flac(1)).unwrap();
    let current = server.wait_for(2).await;
    loop {
        let update = read(&mut socket).await;
        assert_eq!(update["id"], "changes");
        let changes = &update["payload"]["data"]["updates"];
        if changes["revision"] == current["revision"] {
            assert_ne!(changes["statusRevision"], initial["statusRevision"]);
            break;
        }
    }
    socket
        .send(Message::text(r#"{"id":"changes","type":"complete"}"#))
        .await
        .unwrap();
    socket.close(None).await.unwrap();
}

#[tokio::test]
async fn browser_profiles_are_validated_and_isolated_from_dlna() {
    let server = Server::start(Path::new(env!("CARGO_BIN_EXE_hibari"))).await;
    let library = server.wait_for(1).await;
    let item = &library["items"][0];
    let path = format!(
        "/media/{}/{}/",
        item["id"].as_str().unwrap(),
        item["version"].as_str().unwrap()
    );
    let client = reqwest::Client::new();
    let media = |profile: &str| {
        client
            .get(format!("{}/player{path}{profile}", server.ui))
            .send()
    };
    for profile in [
        "mp3-cbr-65",
        "mp3-vbr-7",
        "opus-cbr-31",
        "opus-vbr-255",
        "opus-vbr-272",
    ] {
        assert_eq!(media(profile).await.unwrap().status(), 404);
    }
    for (profile, mime) in [
        ("mp3-cbr-64", "audio/mpeg"),
        ("mp3-cbr-320", "audio/mpeg"),
        ("mp3-vbr-0", "audio/mpeg"),
        ("mp3-vbr-6", "audio/mpeg"),
        ("opus-cbr-32", "audio/ogg"),
        ("opus-cbr-256", "audio/ogg"),
        ("opus-vbr-64", "audio/ogg"),
    ] {
        let response = media(profile).await.unwrap().error_for_status().unwrap();
        assert_eq!(response.headers()["content-type"], mime);
        let bytes = response.bytes().await.unwrap();
        if mime == "audio/mpeg" {
            assert_eq!(bytes[0], 0xff);
            if profile == "mp3-cbr-64" {
                assert_eq!(bytes[2] >> 4, 8);
            }
            if profile == "mp3-cbr-320" {
                assert_eq!(bytes[2] >> 4, 14);
            }
        } else {
            assert!(bytes.starts_with(b"OggS"));
            assert!(bytes.windows(8).any(|window| window == b"OpusHead"));
        }
        assert_eq!(
            client
                .get(format!("{}{path}{profile}", server.dlna))
                .send()
                .await
                .unwrap()
                .status(),
            404
        );
    }
    let playlist = reqwest::get(format!("{}/library.m3u", server.dlna))
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(playlist.ends_with("/mp3\n"));
    let input = json!({"session":uuid::Uuid::new_v4(),"revision":library["revision"],"selection":{"search":"","page":0,"musicOnly":false},
        "selected":item["id"],"shuffle":false,"audio":{"format":"MP3","mode":"FIXED","value":65}});
    let response = client.post(format!("{}/graphql",server.ui)).json(&json!({
        "query":"mutation($input:OpenQueueInput!){openQueue(input:$input){id}}","variables":{"input":input}
    })).send().await.unwrap().json::<Value>().await.unwrap();
    assert_eq!(
        response["errors"][0]["extensions"]["code"],
        "BAD_USER_INPUT"
    );
    assert_eq!(server.status().await["sessions"], json!([]));
}

#[tokio::test]
async fn music_only_preserves_a_detached_video_and_restores_order() {
    let server = Server::start(Path::new(env!("CARGO_BIN_EXE_hibari"))).await;
    fs::copy(
        "tests/fixtures/silent.mp4",
        server.root.path().join("Music/Clip.mp4"),
    )
    .unwrap();
    let library = server.wait_for(2).await;
    let session = uuid::Uuid::new_v4();
    let video = &library["items"][0]["id"];
    let queue = server.open(&library, session, video, false).await;
    let configure = |id: &Value, index: Value, music_only: bool| {
        server.graphql("mutation($input:ConfigurePlaybackInput!){configurePlayback(input:$input){id count index current{url} previous{index} next{index}}}",
            json!({"input":{"session":session,"queue":id,"index":index,"occurrence":queue["current"]["occurrence"],"shuffle":false,"musicOnly":music_only,"audio":{"format":"ORIGINAL"}}}))
    };
    let result = configure(&queue["id"], json!(0), true).await;
    let filtered = &result["configurePlayback"];
    assert_eq!(filtered["count"], 1);
    assert_eq!(filtered["index"], Value::Null);
    assert_eq!(filtered["current"]["url"], queue["current"]["url"]);
    assert_eq!(filtered["previous"], Value::Null);
    assert_eq!(filtered["next"]["index"], 0);
    assert_ne!(filtered["id"], queue["id"]);
    let restored = configure(&filtered["id"], Value::Null, false).await;
    assert_eq!(restored["configurePlayback"]["count"], 2);
    assert_eq!(restored["configurePlayback"]["index"], 0);
    assert_eq!(
        restored["configurePlayback"]["current"]["url"],
        queue["current"]["url"]
    );
}

#[tokio::test]
async fn crossfade_prioritizes_the_next_song_and_respects_the_renderer_capacity() {
    let server = Server::start(Path::new(env!("CARGO_BIN_EXE_hibari"))).await;
    for index in 1..=4 {
        fs::write(
            server.root.path().join(format!("Music/Track {index}.flac")),
            common::flac(2),
        )
        .unwrap();
    }
    let library = server.wait_for(5).await;
    let session = uuid::Uuid::new_v4();
    let queue = server
        .open(&library, session, &library["items"][0]["id"], false)
        .await;
    let update = |sequence: usize, index: usize, seconds| {
        json!({
            "session":session,"queue":queue["id"],"index":index,"occurrence":index.to_string(),"state":"PLAYING","sequence":sequence.to_string(),
            "aheadMs":"6000","positionMs":"0","durationMs":"30000","repeatAll":false,"seeking":false,
            "repeatOne":false,"waiting":false,"crossfadeSeconds":seconds
        })
    };
    let plan = server.update(update(1, 0, 15)).await;
    assert_eq!(plan["prefixes"][0]["bytes"], "480000");
    assert_eq!(plan["prefixes"][1]["bytes"], "120000");
    let plan = server.update(update(2, 1, 15)).await;
    assert_eq!(plan["prefixes"][0]["index"], 2);
    assert_eq!(server.update(update(1, 0, 0)).await, plan);
    assert_eq!(server.status().await["sessions"][0]["index"], 1);
    let plan = server.update(update(3, 1, 0)).await;
    assert_eq!(plan["prefixes"][0]["bytes"], "120000");
    for seconds in [-1, 16] {
        let response = reqwest::Client::new().post(format!("{}/graphql", server.ui))
            .json(&json!({"query":"mutation($input:PlaybackUpdate!){updatePlayback(input:$input){index}}",
                "variables":{"input":update(4,0,seconds)}})).send().await.unwrap().json::<Value>().await.unwrap();
        assert_eq!(
            response["errors"][0]["extensions"]["code"],
            "BAD_USER_INPUT"
        );
    }
    assert_eq!(server.status().await["sessions"][0]["index"], 1);
}
