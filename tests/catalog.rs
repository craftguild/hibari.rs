mod common;
use hibari::{
    catalog::{
        Catalog, Item, Snapshot,
        browse::{Filter, Sort, SortKey},
        scan::{Status, refresh},
    },
    config::Config,
};
use std::fs;

#[test]
fn library_sort_orders_numbers_missing_values_and_ties_consistently() {
    let mut library = Snapshot::default();
    for (id, title, album, artist, duration_ms) in [
        ("a", "Track 10", "Album 2", "Band 10", 9000),
        ("b", "track 2", " album 2 ", "Band 2", 9000),
        ("c", "Track 2", "Album 10", "Band 2", 10000),
        ("d", "あ", " ", "", 0),
        ("e", "Track 100000000000000000000", "", "Band 2", 0),
    ] {
        let item = Item {
            id: id.into(),
            title: title.into(),
            album: album.into(),
            artist: artist.into(),
            duration_ms,
            root: "/music".into(),
            folder: "music".into(),
            path: format!("/music/{id}.flac"),
            version: "1".into(),
            bytes: 1,
            mime: "audio/flac".into(),
            audio: "FLAC".into(),
            video: String::new(),
            convertible: true,
            has_cover: Some(false),
            disc_number: None,
            track_number: None,
            order_tags_scanned: true,
        };
        library.items.insert(item.id.clone(), item);
    }
    let order = |key, descending| {
        let filter = Filter {
            sort: Some(Sort { key, descending }),
            ..Default::default()
        };
        library
            .matching(&filter)
            .unwrap()
            .iter()
            .map(|item| item.id.as_str())
            .collect::<String>()
    };
    assert_eq!(order(SortKey::Title, false), "bcaed");
    assert_eq!(order(SortKey::Title, true), "deabc");
    assert_eq!(order(SortKey::Album, false), "baced");
    assert_eq!(order(SortKey::Album, true), "cbaed");
    assert_eq!(order(SortKey::Artist, false), "bcead");
    assert_eq!(order(SortKey::Artist, true), "abced");
    assert_eq!(order(SortKey::Duration, false), "baced");
    assert_eq!(order(SortKey::Duration, true), "cbaed");
}

#[tokio::test]
async fn album_order_uses_numeric_tags_and_preserves_stable_ties() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Music");
    fs::create_dir(&root).unwrap();
    let config = Config {
        home: temp.path().join(".config"),
        directories: vec![root.clone()],
        ..Config::default()
    };
    fs::create_dir(&config.home).unwrap();
    let catalog = Catalog::open(&config.database()).await.unwrap();
    let data = common::flac(1);
    for (title, album, disc, track) in [
        ("A", "Album 10", "1", "1"),
        ("Z", "album 2", "1/2", "1/12"),
        ("B", "Album 2", "", "2/12"),
        ("C", "Album 2", "1", "10"),
        ("D", "Album 2", "", "0"),
        ("E", "Album 2", "bad", "bad"),
        ("F", "Album 2", "2", "1"),
        ("G", "Album 2", "2", "1"),
        ("Untitled", "", "", ""),
    ] {
        let mut fields = vec![format!("TITLE={title}"), format!("ALBUM={album}")];
        if !disc.is_empty() {
            fields.push(format!("DISCNUMBER={disc}"));
        }
        if !track.is_empty() {
            fields.push(format!("TRACKNUMBER={track}"));
        }
        let mut comment = Vec::new();
        comment.extend(0u32.to_le_bytes());
        comment.extend((fields.len() as u32).to_le_bytes());
        for field in fields {
            comment.extend((field.len() as u32).to_le_bytes());
            comment.extend(field.as_bytes());
        }
        let mut tagged = data.clone();
        let length = u32::from_be_bytes([0, data[5], data[6], data[7]]) as usize;
        tagged[4] &= 0x7f;
        let header = (0x84000000 | comment.len() as u32).to_be_bytes();
        tagged.splice(8 + length..8 + length, header.into_iter().chain(comment));
        fs::write(root.join(format!("{title}.flac")), tagged).unwrap();
    }
    refresh(&catalog, &config, &Status::default())
        .await
        .unwrap();
    let snapshot = catalog.snapshot();
    let sorted = snapshot.matching(&Filter::default()).unwrap();
    let titles: Vec<_> = sorted.iter().map(|item| item.title.as_str()).collect();
    assert_eq!(titles, ["Z", "B", "C", "D", "E", "F", "G", "A", "Untitled"]);
    assert_eq!(sorted[0].disc_number, Some(1));
    assert_eq!(sorted[1].track_number, Some(2));
    assert_eq!(sorted[3].track_number, None);
    assert_eq!(sorted[4].disc_number, None);
    let mut tied = sorted[0].clone();
    tied.id = "0".into();
    let mut library = Snapshot::default();
    library.items.insert(tied.id.clone(), tied);
    library
        .items
        .insert(sorted[0].id.clone(), sorted[0].clone());
    let order = library.matching(&Filter::default()).unwrap();
    assert_eq!(order[0].id, "0");
}

#[tokio::test]
async fn persists_a_snapshot_and_reconciles_missing_and_empty_roots() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Music");
    fs::create_dir(&root).unwrap();
    let file = root.join("A.flac");
    fs::write(&file, common::flac(1)).unwrap();
    let config = Config {
        home: temp.path().join(".config"),
        directories: vec![root.clone()],
        ..Config::default()
    };
    fs::create_dir(&config.home).unwrap();
    let catalog = Catalog::open(&config.database()).await.unwrap();
    let status = Status::default();
    refresh(&catalog, &config, &status).await.unwrap();
    let first = catalog.snapshot();
    assert_eq!(first.items.len(), 1);
    assert_eq!(first.revision, 1);
    let uuid = catalog.uuid.clone();
    drop(catalog);
    let catalog = Catalog::open(&config.database()).await.unwrap();
    assert_eq!(catalog.uuid, uuid);
    assert_eq!(catalog.snapshot().items, first.items);
    refresh(&catalog, &config, &status).await.unwrap();
    assert_eq!(catalog.snapshot().revision, 1);
    let offline = temp.path().join("offline");
    let inaccessible = root.join("Inaccessible");
    fs::create_dir(&inaccessible).unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&inaccessible, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read_dir(&inaccessible).is_err() {
        fs::rename(&file, root.join("Changed.flac")).unwrap();
        refresh(&catalog, &config, &status).await.unwrap();
        assert_eq!(status.sources()[0].state, "unavailable");
        assert_eq!(catalog.snapshot().items, first.items);
        assert_eq!(catalog.snapshot().revision, 1);
        fs::rename(root.join("Changed.flac"), &file).unwrap();
    }
    fs::set_permissions(&inaccessible, fs::Permissions::from_mode(0o700)).unwrap();
    fs::rename(&root, &offline).unwrap();
    refresh(&catalog, &config, &status).await.unwrap();
    assert_eq!(status.sources()[0].state, "unavailable");
    assert_eq!(status.sources()[0].count, 0);
    assert!(catalog.snapshot().items.is_empty());
    assert_eq!(catalog.snapshot().revision, 2);
    refresh(&catalog, &config, &status).await.unwrap();
    assert_eq!(catalog.snapshot().revision, 2);
    fs::rename(&offline, &root).unwrap();
    fs::write(&file, common::flac(2)).unwrap();
    refresh(&catalog, &config, &status).await.unwrap();
    assert_eq!(catalog.snapshot().revision, 3);
    let old = first.items.values().next().unwrap();
    assert!(hibari::catalog::scan::open(old).is_err());
    fs::remove_file(&file).unwrap();
    refresh(&catalog, &config, &status).await.unwrap();
    assert!(catalog.snapshot().items.is_empty());
    assert_eq!(catalog.snapshot().revision, 4);
    assert_eq!(status.sources()[0].state, "ready");
}
