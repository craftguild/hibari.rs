use super::{Server, browse, browse_sorted, common};
use roxmltree::Document;
use std::{fs, path::Path};

fn title<'a>(node: roxmltree::Node<'a, '_>) -> &'a str {
    node.children()
        .find(|child| child.has_tag_name("title"))
        .unwrap()
        .text()
        .unwrap()
}

#[tokio::test]
async fn hierarchy_uses_immediate_children_and_does_not_convert_during_browse() {
    let server = Server::start_with_setup(Path::new(env!("CARGO_BIN_EXE_hibari")), |home| {
        let album = home.join("Music/Artist/Album & Live");
        let other = home.join("Other/Music");
        let empty = home.join("Empty");
        fs::create_dir_all(&album).unwrap();
        fs::create_dir_all(&other).unwrap();
        fs::create_dir_all(&empty).unwrap();
        fs::create_dir_all(home.join("Music/Unused")).unwrap();
        fs::write(album.join("Song.flac"), common::flac(2)).unwrap();
        fs::write(other.join("Different.flac"), common::flac(1)).unwrap();
        format!(
            "directories = {}",
            toml::Value::Array(
                [home.join("Music"), other, empty]
                    .into_iter()
                    .map(|path| toml::Value::String(path.to_str().unwrap().to_owned()))
                    .collect()
            )
        )
    })
    .await;
    let library = server.wait_for(3).await;
    let children = async |id: &str| browse(&server, id, "BrowseDirectChildren", 0, 0).await;
    let root = children("0").await;
    let doc = Document::parse(&root).unwrap();
    let roots: Vec<_> = doc
        .root_element()
        .children()
        .filter(|node| node.is_element())
        .collect();
    assert_eq!(roots.len(), 3);
    assert_eq!(roots[0].attribute("childCount"), Some("0"));
    assert_eq!(title(roots[0]), "Empty");
    let music = roots[1].attribute("id").unwrap();
    let other = roots[2].attribute("id").unwrap();
    assert_ne!(music, other);
    assert_eq!(roots[1].attribute("childCount"), Some("2"));
    assert_eq!(roots[2].attribute("childCount"), Some("1"));
    assert!(children(other).await.contains("Different"));
    assert!(!root.contains("Artist"));
    let first = browse(&server, music, "BrowseDirectChildren", 0, 1).await;
    let first = Document::parse(&first).unwrap();
    let artist = first.root_element().first_element_child().unwrap();
    assert_eq!(title(artist), "Artist");
    assert_eq!(artist.attribute("parentID"), Some(music));
    assert_eq!(artist.attribute("childCount"), Some("1"));
    let artist_id = artist.attribute("id").unwrap();
    let second = browse(&server, music, "BrowseDirectChildren", 1, 1).await;
    assert!(second.contains("A &amp; B"));
    assert!(!second.contains("Artist"));
    assert_eq!(
        browse_sorted(&server, music, "BrowseDirectChildren", 0, 1, "+dc:title").await,
        second
    );
    assert_eq!(
        browse_sorted(&server, music, "BrowseDirectChildren", 0, 1, "-dc:title").await,
        first.input_text()
    );
    assert_eq!(
        browse(&server, music, "BrowseMetadata", 0, 1).await,
        browse(&server, "0", "BrowseDirectChildren", 1, 1).await
    );
    assert_eq!(title(roots[1]), "Music");
    assert_eq!(title(roots[2]), "Music (2)");
    let albums = children(artist_id).await;
    let albums = Document::parse(&albums).unwrap();
    let album = albums.root_element().first_element_child().unwrap();
    assert_eq!(title(album), "Album & Live");
    assert_eq!(album.attribute("parentID"), Some(artist_id));
    let album_id = album.attribute("id").unwrap();
    let metadata = browse(&server, album_id, "BrowseMetadata", 0, 1).await;
    assert_eq!(album.attribute("childCount"), Some("1"));
    assert_eq!(metadata, children(artist_id).await);
    let tracks = children(album_id).await;
    let tracks = Document::parse(&tracks).unwrap();
    let song = tracks.root_element().first_element_child().unwrap();
    assert_eq!(song.attribute("parentID"), Some(album_id));
    assert_eq!(title(song), "Song");
    let song_id = song.attribute("id").unwrap();
    assert_eq!(
        browse(&server, song_id, "BrowseMetadata", 0, 1).await,
        children(album_id).await
    );
    let item = library["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == song_id)
        .unwrap();
    let url = song
        .children()
        .find(|node| node.has_tag_name("res"))
        .unwrap()
        .text()
        .unwrap();
    assert_eq!(
        url,
        format!(
            "{}/media/{song_id}/{}/mp3",
            server.dlna,
            item["version"].as_str().unwrap()
        )
    );
    let traffic = server.status().await;
    assert_eq!(traffic["traffic"]["read"], "0");
    assert_eq!(traffic["traffic"]["delivered"], "0");
    let status = server
        .graphql(
            "{ status { dlnaEndpoints { device playlist } } }",
            serde_json::json!({}),
        )
        .await;
    assert_eq!(
        status["status"]["dlnaEndpoints"][0]["device"],
        format!("{}/device.xml", server.dlna)
    );
    assert_eq!(
        status["status"]["dlnaEndpoints"][0]["playlist"],
        format!("{}/library.m3u", server.dlna)
    );
    let description = reqwest::get(
        status["status"]["dlnaEndpoints"][0]["device"]
            .as_str()
            .unwrap(),
    )
    .await
    .unwrap()
    .text()
    .await
    .unwrap();
    assert!(description.contains(&format!("<URLBase>{}/</URLBase>", server.dlna)));
    let response = reqwest::get(url).await.unwrap().error_for_status().unwrap();
    assert_eq!(response.headers()["content-type"], "audio/mpeg");
    assert!((48000..50000).contains(&response.bytes().await.unwrap().len()));
}
