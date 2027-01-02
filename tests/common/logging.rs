use super::{Server, common};
use serde_json::{Value, json};
use std::{fs, path::Path, time::Duration};
use tokio_tungstenite::{connect_async, tungstenite::client::IntoClientRequest};
use uuid::Uuid;

pub(super) async fn collect(
    server: &Server,
    count: usize,
    matches: impl Fn(&Value) -> bool,
) -> Vec<Value> {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let rows: Vec<_> = server
                .logs
                .lock()
                .unwrap()
                .iter()
                .filter(|row| matches(row))
                .cloned()
                .collect();
            if rows.len() >= count {
                return rows;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("log events were not emitted")
}

async fn start() -> Server {
    Server::start(Path::new(env!("CARGO_BIN_EXE_hibari"))).await
}

#[tokio::test]
async fn an_encoder_failure_keeps_the_request_and_conversion_ids() {
    let server = Server::start_with_setup(Path::new(env!("CARGO_BIN_EXE_hibari")), |root| {
        // This PCM file is readable, but its sample rate is below the encoder's minimum.
        let mut wave = include_bytes!("../fixtures/silent.wav").to_vec();
        wave[24..28].copy_from_slice(&4000u32.to_le_bytes());
        wave[28..32].copy_from_slice(&16000u32.to_le_bytes());
        fs::remove_file(root.join("Music/A & B.flac")).unwrap();
        fs::write(root.join("Music/Low rate.wav"), wave).unwrap();
        "audio='mp3'".to_owned()
    })
    .await;
    let library = server.wait_for(1).await;
    let item = &library["items"][0];
    let url = format!(
        "{}/media/{}/{}/mp3",
        server.ui,
        item["id"].as_str().unwrap(),
        item["version"].as_str().unwrap()
    );
    let response = reqwest::get(url).await.unwrap();
    assert_eq!(response.status(), 503);
    let logs = collect(&server, 2, |row| row["kind"] == "transcode").await;
    assert_eq!(logs.len(), 2);
    assert_eq!(logs[0]["event"], "started");
    assert_eq!(logs[1]["event"], "finished");
    assert_eq!(logs[1]["outcome"], "failed");
    assert_eq!(logs[1]["transcode_id"], logs[0]["transcode_id"]);
    assert!(logs[1]["read_bytes"].as_u64().unwrap() > 0);
    assert_eq!(logs[1]["generated_bytes"], 0);
    let access = collect(&server, 1, |row| {
        row["kind"] == "access" && row["request_id"] == logs[0]["request_id"]
    })
    .await;
    assert_eq!(access[0]["status"], 503);
    let errors = collect(&server, 1, |row| row["event"] == "read_failed").await;
    assert_eq!(errors[0]["transcode_id"], logs[0]["transcode_id"]);
}

#[tokio::test]
async fn a_short_range_cancels_its_producer_but_completes_the_http_response() {
    let server = start().await;
    let library = server.wait_for(1).await;
    let item = &library["items"][0];
    let url = format!(
        "{}/media/{}/{}/mp3",
        server.ui,
        item["id"].as_str().unwrap(),
        item["version"].as_str().unwrap()
    );
    let response = reqwest::Client::new()
        .get(url)
        .header("Range", "bytes=0-1023")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 206);
    assert_eq!(response.bytes().await.unwrap().len(), 1024);
    let logs = collect(&server, 2, |row| row["kind"] == "transcode").await;
    assert_eq!(logs[0]["event"], "started");
    assert_eq!(logs[0]["trigger"], "range");
    assert_eq!(logs[1]["event"], "finished");
    assert_eq!(logs[1]["outcome"], "cancelled");
    assert_eq!(logs[1]["generated_bytes"], 1024);
    assert_eq!(logs[0]["transcode_id"], logs[1]["transcode_id"]);
    let access = collect(&server, 1, |row| {
        row["kind"] == "access" && row["request_id"] == logs[0]["request_id"]
    })
    .await;
    assert_eq!(access[0]["outcome"], "completed");
    assert_eq!(access[0]["body_bytes_sent"], 1024);
}

#[tokio::test]
async fn external_requests_use_combined_fields_and_ignore_untrusted_headers() {
    let server = start().await;
    let client = reqwest::Client::new();
    let supplied_id = Uuid::new_v4().to_string();
    let html = client
        .get(format!("{}/?name=A%20B&x=2", server.ui))
        .header("X-Forwarded-For", "192.0.2.1")
        .header("X-Hibari-Request-Id", &supplied_id)
        .header("Authorization", "Bearer secret-value")
        .header("Cookie", "private=secret-value")
        .header("Referer", "https://example.test/")
        .header("User-Agent", "Test \"agent\"")
        .send()
        .await
        .unwrap()
        .bytes()
        .await
        .unwrap();
    let head = client
        .head(format!("{}/device.xml", server.dlna))
        .send()
        .await
        .unwrap();
    assert_eq!(head.status(), 200);
    let missing = client
        .get(format!("{}/missing", server.ui))
        .send()
        .await
        .unwrap();
    assert_eq!(missing.status(), 404);
    let mut upgrade = format!("{}/graphql", server.ui.replace("http:", "ws:"))
        .into_client_request()
        .unwrap();
    upgrade
        .headers_mut()
        .insert("origin", server.ui.parse().unwrap());
    upgrade.headers_mut().insert(
        "sec-websocket-protocol",
        "graphql-transport-ws".parse().unwrap(),
    );
    let (socket, response) = connect_async(upgrade).await.unwrap();
    assert_eq!(response.status(), 101);
    let rows = collect(&server, 4, |row| {
        row["kind"] == "access" && row["request"] != "POST /graphql HTTP/1.1"
    })
    .await;
    assert_eq!(rows.len(), 4);
    for row in &rows {
        assert_eq!(row["remote_addr"], "127.0.0.1");
        assert_eq!(row["remote_user"], "-");
        assert_eq!(row["range"], "-");
        assert_eq!(row["outcome"], "completed");
        assert!(row["duration_ms"].is_u64());
        assert!(row["target"].is_string());
        assert!(row["message"].is_string());
        assert_eq!(row["level"], "INFO");
        assert_eq!(row["event"], "finished");
        chrono::DateTime::parse_from_rfc3339(row["timestamp"].as_str().unwrap()).unwrap();
        chrono::DateTime::parse_from_str(
            row["time_local"].as_str().unwrap(),
            "%d/%b/%Y:%H:%M:%S %z",
        )
        .unwrap();
        Uuid::parse_str(row["request_id"].as_str().unwrap()).unwrap();
        assert_ne!(row["request_id"], supplied_id);
        assert!(!row.to_string().contains("secret-value"));
    }
    let asset = rows
        .iter()
        .find(|row| row["request"] == "GET /?name=A%20B&x=2 HTTP/1.1")
        .unwrap();
    assert_eq!(asset["component"], "ui");
    assert_eq!(asset["body_bytes_sent"], html.len());
    assert_eq!(asset["http_referer"], "https://example.test/");
    assert_eq!(asset["http_user_agent"], "Test \"agent\"");
    let head = rows
        .iter()
        .find(|row| row["request"] == "HEAD /device.xml HTTP/1.1")
        .unwrap();
    assert_eq!(head["component"], "server");
    assert_eq!(head["body_bytes_sent"], 0);
    assert_eq!(head["http_referer"], "-");
    assert_eq!(rows.iter().filter(|row| row["status"] == 404).count(), 1);
    let ws = rows.iter().find(|row| row["status"] == 101).unwrap();
    assert_eq!(ws["body_bytes_sent"], 0);
    assert_eq!(ws["component"], "ui");
    drop(socket);
}

#[tokio::test]
async fn media_requests_share_a_conversion_and_restarts_receive_new_ids() {
    let server = start().await;
    let library = server.wait_for(1).await;
    let item = &library["items"][0];
    let path = format!(
        "/media/{}/{}",
        item["id"].as_str().unwrap(),
        item["version"].as_str().unwrap()
    );
    let client = reqwest::Client::new();
    let dlna = format!("{}{path}/mp3", server.dlna);
    let deliveries = |count| {
        collect(&server, count, |row| {
            row["kind"] == "media" && row["event"] == "response"
        })
    };
    let full = client
        .get(&dlna)
        .header("Range", "bytes=0-")
        .send()
        .await
        .unwrap()
        .bytes()
        .await
        .unwrap();
    deliveries(1).await;
    let tail = client
        .get(&dlna)
        .header("Range", "bytes=-1000")
        .send()
        .await
        .unwrap()
        .bytes()
        .await
        .unwrap();
    assert_eq!(tail, full.slice(full.len() - 1000..));
    let seek = format!("/player{path}/opus?seekable=true");
    let opus = format!("{}{seek}", server.ui);
    for attempt in 0..2 {
        let response = client
            .get(&opus)
            .header("Range", "bytes=0-")
            .header("X-Hibari-Request-Id", Uuid::nil().to_string())
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 206);
        assert!(!response.bytes().await.unwrap().is_empty());
        // Wait for each body to release its reader before issuing the next request.
        deliveries(3 + attempt).await;
    }
    let original = client
        .get(format!("{}{path}/original", server.ui))
        .send()
        .await
        .unwrap()
        .bytes()
        .await
        .unwrap();
    let access = collect(&server, 5, |row| {
        row["kind"] == "access" && row["request"].as_str().unwrap().contains("/media/")
    })
    .await;
    let responses = deliveries(5).await;
    assert_eq!(access.len(), 5);
    assert_eq!(responses.len(), 5);
    for row in &access {
        let response = responses
            .iter()
            .find(|value| value["request_id"] == row["request_id"])
            .unwrap();
        assert_eq!(row["outcome"], "completed");
        assert_eq!(response["delivered_bytes"], row["body_bytes_sent"]);
        assert_ne!(row["request_id"], Uuid::nil().to_string());
    }
    // Each process has its own writer, so correlate by request ID across streams.
    let tail = access
        .iter()
        .find(|row| row["range"] == "bytes=-1000")
        .unwrap();
    assert_eq!(tail["component"], "server");
    assert_eq!(tail["body_bytes_sent"], 1000);
    let opus = access
        .iter()
        .filter(|row| row["request"] == format!("GET {seek} HTTP/1.1"));
    assert_eq!(opus.filter(|row| row["component"] == "ui").count(), 2);
    let direct = access
        .iter()
        .find(|row| row["request"] == format!("GET {path}/original HTTP/1.1"))
        .unwrap();
    assert_eq!(direct["body_bytes_sent"], original.len());
    let [mp3, mp3_tail, first_opus, second_opus, direct] = responses.as_slice() else {
        unreachable!()
    };
    assert_eq!(mp3["transcode_id"], mp3_tail["transcode_id"]);
    assert_ne!(first_opus["transcode_id"], second_opus["transcode_id"]);
    assert!(direct.get("transcode_id").is_none());
    let conversions = collect(&server, 6, |row| row["kind"] == "transcode").await;
    assert_eq!(conversions.len(), 6);
    // A new run can start before the previous producer logs its completion.
    for response in [mp3, first_opus, second_opus] {
        let mut events = conversions
            .iter()
            .filter(|row| row["transcode_id"] == response["transcode_id"]);
        let started = events.next().unwrap();
        let finished = events.next().unwrap();
        assert!(events.next().is_none());
        assert_eq!(started["event"], "started");
        assert_eq!(finished["event"], "finished");
        assert_eq!(finished["outcome"], "completed");
        assert_eq!(started["input_codec"], "FLAC");
        assert_eq!(started["request_id"], response["request_id"]);
        // The second Opus request can reuse the previous run's length while its source is alive.
        // It still needs a new encoder to supply bytes from the beginning.
        if response["transcode_id"] == second_opus["transcode_id"] {
            assert!(matches!(
                started["trigger"].as_str(),
                Some("measure" | "stream")
            ));
        } else {
            assert_eq!(started["trigger"], "measure");
        }
        assert!(finished["read_bytes"].as_u64().unwrap() > 0);
        assert_eq!(response["delivered_bytes"], finished["generated_bytes"]);
    }
}

#[tokio::test]
async fn prefetch_links_the_queue_and_prefix_request_without_logging_cache_release_as_cancellation()
{
    let server = start().await;
    fs::write(server.root.path().join("Music/B.flac"), common::flac(2)).unwrap();
    let library = server.wait_for(2).await;
    let session = Uuid::new_v4();
    let queue = server
        .open(&library, session, &library["items"][0]["id"], false)
        .await["id"]
        .clone();
    let report = json!({"session":session,"queue":queue,"sequence":"1","state":"PLAYING","index":0,"occurrence":"0",
        "durationMs":"30000","aheadMs":"6000","positionMs":"0","waiting":false,
        "repeatAll":false,"repeatOne":false,"seeking":false});
    let view = server.update(report.clone()).await;
    assert_eq!(view["prefixes"][0]["index"], 1);
    server.update(report).await;
    let ready = collect(&server, 1, |row| {
        row["kind"] == "prefetch" && row["event"] == "ready"
    })
    .await;
    let ready = &ready[0];
    assert_eq!(ready["session"], session.to_string());
    assert_eq!(ready["queue"], queue);
    assert_eq!(ready["occurrence"], "1");
    assert!(ready["prepared_bytes"].as_u64().unwrap() > 1000);
    let item = &library["items"][1];
    let path = format!(
        "/player/media/{}/{}/mp3?session={session}&queue={}&index=1",
        item["id"].as_str().unwrap(),
        item["version"].as_str().unwrap(),
        queue.as_str().unwrap()
    );
    let response = reqwest::Client::new()
        .get(format!("{}{path}", server.ui))
        .header("Range", "bytes=0-999")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 206);
    assert_eq!(response.bytes().await.unwrap().len(), 1000);
    let access = collect(&server, 1, |row| {
        row["request"] == format!("GET {path} HTTP/1.1")
    })
    .await;
    let media = collect(&server, 1, |row| {
        row["kind"] == "media" && row["request_id"] == access[0]["request_id"]
    })
    .await;
    assert_eq!(media[0]["prefetch_id"], ready["prefetch_id"]);
    assert_eq!(media[0]["transcode_id"], ready["transcode_id"]);
    let started = collect(&server, 1, |row| {
        row["kind"] == "transcode" && row["event"] == "started"
    })
    .await;
    assert_eq!(started[0]["trigger"], "prefetch");
    assert_eq!(started[0]["prefetch_id"], ready["prefetch_id"]);
    server
        .graphql(
            "mutation($session:ID!, $queue:ID!){closeSession(session:$session,queue:$queue)}",
            json!({"session":session,"queue":queue}),
        )
        .await;
    let jobs = collect(&server, 2, |row| row["kind"] == "prefetch").await;
    assert_eq!(jobs.len(), 2);
    assert_eq!(jobs[0]["event"], "started");
    assert_eq!(jobs[0]["prefetch_id"], ready["prefetch_id"]);
}
