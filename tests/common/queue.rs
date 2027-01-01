use super::Server;
use serde_json::{Value, json};
use std::{fs, path::Path};

#[tokio::test]
async fn playback_requires_an_occurrence_and_rejects_removed_or_mismatched_positions() {
    let server = Server::start(Path::new(env!("CARGO_BIN_EXE_hibari"))).await;
    for name in ["B", "C", "D"] {
        fs::write(
            server.root.path().join(format!("Music/{name}.flac")),
            super::common::flac(1),
        )
        .unwrap();
    }
    let library = server.wait_for(4).await;
    let session = uuid::Uuid::new_v4();
    let queue = server
        .open(&library, session, &library["items"][0]["id"], false)
        .await;
    let mut update = json!({
        "session":session,"queue":queue["id"],"index":0,"occurrence":"0","state":"PLAYING","sequence":"1",
        "aheadMs":"0","positionMs":"0","repeatAll":true,"seeking":false,"repeatOne":false,"waiting":true
    });
    server.update(update.clone()).await;
    let removed = server.graphql(
        "mutation($input:QueueRef!){removeFromQueue(input:$input,occurrence:\"1\"){id count canShuffle next{occurrence}}}",
        json!({"input":{"session":session,"queue":queue["id"],"current":"0"}})
    ).await;
    let view = &removed["removeFromQueue"];
    assert_eq!(view["count"], 3);
    assert_eq!(view["canShuffle"], true);
    assert_eq!(view["next"]["occurrence"], "2");
    update["queue"] = view["id"].clone();
    update["index"] = json!(1);
    update["occurrence"] = json!("1");
    update["sequence"] = json!("10");
    let config = json!({"session":session,"queue":view["id"],"index":1,"occurrence":"1",
        "shuffle":true,"musicOnly":false,"audio":{"format":"ORIGINAL"}});
    for (query, input) in [
        (
            "mutation($input: PlaybackUpdate!){updatePlayback(input:$input){id}}",
            &update,
        ),
        (
            "mutation($input: ConfigurePlaybackInput!){configurePlayback(input:$input){id}}",
            &config,
        ),
    ] {
        for value in [None, Some("1"), Some("2")] {
            let mut invalid = input.clone();
            invalid.as_object_mut().unwrap().remove("occurrence");
            if let Some(position) = value {
                invalid["occurrence"] = json!(position);
            }
            let response = reqwest::Client::new()
                .post(format!("{}/graphql", server.ui))
                .json(&json!({"query":query,"variables":{"input":invalid}}))
                .send()
                .await
                .unwrap()
                .json::<Value>()
                .await
                .unwrap();
            assert!(response["errors"].is_array(), "{response}");
            if value.is_some() {
                assert_eq!(
                    response["errors"][0]["extensions"]["code"],
                    "STALE_POSITION"
                );
            }
        }
    }
    assert_eq!(server.status().await["sessions"][0]["index"], 0);
    update["occurrence"] = json!("5");
    update["sequence"] = json!("1");
    server.update(update).await;
    assert_eq!(server.status().await["sessions"][0]["index"], 1);
}

async fn page(server: &Server, input: &Value, after: Value) -> Value {
    server.graphql(
        "query($input:QueueRef!, $after:ID){ queuePage(input:$input,after:$after){next items{occurrence manual item{title}}}}",
        json!({"input":input,"after":after}),
    ).await["queuePage"].clone()
}

async fn enqueue(server: &Server, input: &Value, item: &Value) -> Value {
    server.graphql(
        "mutation($input:QueueRef!, $id:ID!, $version:String!){ enqueue(input:$input,id:$id,version:$version){id next{occurrence}}}",
        json!({"input":input,"id":item["id"],"version":item["version"]}),
    ).await["enqueue"].clone()
}

async fn reject(server: &Server, input: &Value, occurrence: &Value) {
    let response = reqwest::Client::new().post(format!("{}/graphql", server.ui)).json(&json!({
        "query":"mutation($input:QueueRef!, $occurrence:ID!){ removeFromQueue(input:$input,occurrence:$occurrence){id}}",
        "variables":{"input":input,"occurrence":occurrence}
    })).send().await.unwrap().json::<Value>().await.unwrap();
    assert!(response["errors"].is_array(), "{response}");
}

#[tokio::test]
async fn queue_edits_and_cursors_are_scoped_to_the_session_and_occurrence() {
    let server = Server::start(Path::new(env!("CARGO_BIN_EXE_hibari"))).await;
    for title in ["B", "C", "Outside"] {
        fs::write(
            server.root.path().join(format!("Music/{title}.flac")),
            super::common::flac(2),
        )
        .unwrap();
    }
    let library = server.wait_for(4).await;
    let items = &library["items"];
    let session = uuid::Uuid::new_v4();
    let queue = server.graphql(
        "mutation($input:OpenQueueInput!){openQueue(input:$input){id current{occurrence}}}",
        json!({"input":{"session":session,"selected":items[0]["id"],"revision":library["revision"],
            "selection":{"page":0,"search":"","musicOnly":false},"shuffle":false,"audio":{"format":"ORIGINAL"}}})
    ).await;
    let mut input = json!({"session":session,"queue":queue["openQueue"]["id"],"current":queue["openQueue"]["current"]["occurrence"]});
    let initial = page(&server, &input, Value::Null).await;
    assert_eq!(initial["items"].as_array().unwrap().len(), 4);
    assert_eq!(initial["next"], Value::Null);
    server.update(json!({"session":session,"queue":input["queue"],"index":0,"occurrence":input["current"],"state":"PLAYING","sequence":"1",
        "aheadMs":"12000","positionMs":"0","durationMs":"20000","repeatAll":true,"seeking":false,"repeatOne":false,"waiting":false})).await;
    let first = page(&server, &input, Value::Null).await;
    let second = page(&server, &input, first["next"].clone()).await;
    assert_eq!(first["items"].as_array().unwrap().len(), 50);
    assert_eq!(second["items"].as_array().unwrap().len(), 50);
    assert_eq!(second["items"][0]["occurrence"], "50");
    let old = input.clone();
    let added = enqueue(&server, &input, &items[3]).await;
    input["queue"] = added["id"].clone();
    input["queue"] = enqueue(&server, &input, &items[3]).await["id"].clone();
    let rows = page(&server, &input, Value::Null).await;
    assert_eq!(rows["items"][1]["occurrence"], added["next"]["occurrence"]);
    assert_eq!(rows["items"][1]["manual"], true);
    assert_eq!(rows["items"][2]["manual"], true);
    assert_ne!(
        rows["items"][1]["occurrence"],
        rows["items"][2]["occurrence"]
    );
    assert_eq!(rows["items"][3]["item"]["title"], "B");
    reject(&server, &old, &first["items"][1]["occurrence"]).await;
    reject(&server, &input, &input["current"]).await;
    let removed = server.graphql(
        "mutation($input:QueueRef!, $occurrence:ID!){ removeFromQueue(input:$input,occurrence:$occurrence){id}}",
        json!({"input":input,"occurrence":rows["items"][3]["occurrence"]})
    ).await;
    input["queue"] = removed["removeFromQueue"]["id"].clone();
    let rows = page(&server, &input, Value::Null).await;
    assert_eq!(rows["items"][3]["item"]["title"], "C");
    assert_eq!(rows["items"][6]["item"]["title"], "B");
    let result = server.graphql(
        "mutation($input:QueueRef!, $occurrence:ID!){ jumpToQueueEntry(input:$input,occurrence:$occurrence){id current{occurrence} previous{item{title}} next{item{title}}}}",
        json!({"input":input,"occurrence":rows["items"][3]["occurrence"]})
    ).await;
    let jumped = &result["jumpToQueueEntry"];
    assert_eq!(jumped["previous"]["item"]["title"], items[0]["title"]);
    assert_eq!(jumped["next"]["item"]["title"], "Outside");
    input["queue"] = jumped["id"].clone();
    reject(&server, &input, &rows["items"][4]["occurrence"]).await;
    input["current"] = jumped["current"]["occurrence"].clone();
    reject(&server, &input, &rows["items"][1]["occurrence"]).await;
}

#[tokio::test]
async fn group_addition_is_atomic_and_uses_the_whole_selection_in_album_order() {
    let server = Server::start(Path::new(env!("CARGO_BIN_EXE_hibari"))).await;
    let folder = server.root.path().join("Music/Group");
    fs::create_dir_all(folder.join("Nested")).unwrap();
    let data = super::common::flac(1);
    for n in 1..=51 {
        fs::write(folder.join(format!("Nested/Song {n}.flac")), &data).unwrap();
    }
    fs::copy("tests/fixtures/silent.mp4", folder.join("Clip.mp4")).unwrap();
    let library = server.wait_for(53).await;
    let session = uuid::Uuid::new_v4();
    let selection = json!({"search":"", "page":1, "folder":folder, "musicOnly":true,
        "sort":{"key":"TITLE","direction":"DESC"}});
    let open = server.graphql(
        "mutation($input:OpenQueueInput!){ openQueue(input:$input){ id count current{occurrence item{title}} next{item{title}} }}",
        json!({"input":{"session":session,"revision":library["revision"],"selection":selection,
        "audio":{"format":"ORIGINAL"},"shuffle":true}})
    ).await;
    assert_eq!(open["openQueue"]["count"], 51);
    assert_eq!(open["openQueue"]["current"]["item"]["title"], "Song 1");
    assert_eq!(open["openQueue"]["next"]["item"]["title"], "Song 2");
    let current = &open["openQueue"]["current"];
    let mut input =
        json!({"session":session,"queue":open["openQueue"]["id"],"current":current["occurrence"]});
    let original = input.clone();
    let query = "mutation($input:QueueRef!, $selection:LibraryInput!, $revision:String!){enqueueGroup(input:$input,selection:$selection,revision:$revision){id current{occurrence} next{item{title}}}}";
    let add =
        |input: &Value| json!({"input":input,"selection":selection,"revision":library["revision"]});
    for _ in 0..2 {
        let result = server.graphql(query, add(&input)).await;
        let queue = &result["enqueueGroup"];
        assert_eq!(queue["current"]["occurrence"], input["current"]);
        assert_eq!(queue["next"]["item"]["title"], "Song 1");
        assert_ne!(queue["id"], input["queue"]);
        input["queue"] = queue["id"].clone();
    }
    let mut stale = add(&input);
    stale["revision"] = json!("0");
    let mut moved = add(&input);
    moved["input"]["current"] = json!("0");
    let mut empty = add(&input);
    empty["selection"]["search"] = json!("Absent");
    for (variables, code) in [
        (add(&original), "STALE_QUEUE"),
        (stale, "STALE_LIBRARY"),
        (moved, "STALE_POSITION"),
        (empty, "EMPTY_GROUP"),
    ] {
        let response = reqwest::Client::new()
            .post(format!("{}/graphql", server.ui))
            .json(&json!({"query":query,"variables":variables}))
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap();
        assert_eq!(
            response["errors"][0]["extensions"]["code"], code,
            "{response}"
        );
    }
    let mut after = Value::Null;
    let mut all = Vec::new();
    loop {
        let result = page(&server, &input, after).await;
        all.extend(result["items"].as_array().unwrap().iter().cloned());
        after = result["next"].clone();
        if after.is_null() {
            break;
        }
    }
    assert_eq!(all.len(), 153);
    assert_eq!(all[0]["item"]["title"], "Song 1");
    for (offset, row) in all[1..].iter().enumerate() {
        let expected = if offset < 102 {
            offset % 51 + 1
        } else {
            offset - 100
        };
        assert_eq!(row["item"]["title"], format!("Song {expected}"));
        assert_eq!(row["manual"], offset < 102);
    }
    assert_ne!(all[1]["occurrence"], all[52]["occurrence"]);
}

#[tokio::test]
async fn track_information_probes_the_original_and_checks_its_version() {
    let server = Server::start(Path::new(env!("CARGO_BIN_EXE_hibari"))).await;
    let library = server.wait_for(1).await;
    let item = &library["items"][0];
    let query = "query($id:ID!, $version:String!){trackInformation(id:$id,version:$version){available sampleRate bitDepth channels}}";
    let variables = json!({"id":item["id"],"version":item["version"]});
    let info = server.graphql(query, variables.clone()).await;
    assert_eq!(info["trackInformation"]["available"], true);
    assert!(info["trackInformation"]["sampleRate"].is_number());
    assert!(info["trackInformation"]["bitDepth"].is_number());
    assert!(info["trackInformation"]["channels"].is_number());
    fs::remove_file(server.root.path().join("Music/A & B.flac")).unwrap();
    let response = reqwest::Client::new()
        .post(format!("{}/graphql", server.ui))
        .json(&json!({"query":query,"variables":variables}))
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert!(
        response["errors"].is_array() || response["data"]["trackInformation"]["available"] == false
    );
}
