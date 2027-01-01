mod common;
use hibari::{codec, config::Profile};
use std::{fs::File, path::Path};

#[test]
fn decodes_layer_one_frames() {
    let file = tempfile::NamedTempFile::new().unwrap();
    let mut frame = [0; 136];
    frame[..4].copy_from_slice(&[0xff, 0xff, 0x40, 0xc0]);
    std::fs::write(file.path(), frame.repeat(115)).unwrap();
    let path = Path::new("sample.mp1");
    let details = codec::inspect(file.reopen().unwrap(), path).unwrap();
    assert_eq!(details.audio, "MP1");
    let mut data = Vec::new();
    codec::transcode(file.reopen().unwrap(), path, Profile::Mp3, &mut data).unwrap();
    assert!((24000..27000).contains(&data.len()));
}

#[test]
fn extracts_only_audio_from_video_and_converts_supported_inputs() {
    for (ext, video, audio) in [
        ("mp4", "H.264", "AAC"),
        ("mkv", "H.264", "AAC"),
        ("webm", "VP8", "Opus"),
        ("aac", "", "AAC"),
        ("wav", "", "PCM"),
        ("aiff", "", "PCM"),
        ("ogg", "", "Vorbis"),
        ("m4a", "", "ALAC"),
        ("mp2", "", "MP2"),
    ] {
        let path = Path::new("tests/fixtures").join(format!("silent.{ext}"));
        let details = codec::inspect(File::open(&path).unwrap(), &path)
            .unwrap_or_else(|err| panic!("{ext}: {err}"));
        assert_eq!(details.video, video, "{ext}");
        assert_eq!(details.audio, audio, "{ext}");
        assert!(details.convertible, "{ext}");
        if ext == "mp4" {
            assert_eq!(details.title, "Silent test");
            assert_eq!(details.album, "Tests");
            assert_eq!(details.artist, "CraftGuild");
        }
        let mut data = Vec::new();
        codec::transcode(File::open(&path).unwrap(), &path, Profile::Mp3, &mut data)
            .unwrap_or_else(|err| panic!("{ext}: {err:#}"));
        assert!(
            (23000..29000).contains(&data.len()),
            "{ext}: {}",
            data.len()
        );
    }
}

#[test]
fn converts_flac_to_streamable_mp3_and_opus() {
    let dir = tempfile::tempdir().unwrap();
    let flac = dir.path().join("sample.flac");
    std::fs::write(&flac, common::flac(2)).unwrap();
    for (format, extension, expected) in [
        (Profile::Mp3, "mp3", "MP3"),
        (Profile::Opus, "opus", "Opus"),
    ] {
        let mut data = vec![];
        codec::transcode(File::open(&flac).unwrap(), &flac, format, &mut data).unwrap();
        let file = dir.path().join(extension).with_extension(extension);
        std::fs::write(&file, &data).unwrap();
        let details = codec::inspect(File::open(&file).unwrap(), &file).unwrap();
        assert_eq!(details.audio, expected);
        assert!(details.convertible);
        assert!(
            (1900..=2100).contains(&details.duration_ms),
            "{expected}: {}",
            details.duration_ms
        );
        if format == Profile::Mp3 {
            assert!((48000..50000).contains(&data.len()));
        } else {
            let mut packets = ogg::PacketReader::new(std::io::Cursor::new(&data));
            packets.read_packet_expected().unwrap();
            let tags = packets.read_packet_expected().unwrap();
            assert_eq!(tags.data, b"OpusTags\x06\0\0\0hibari\0\0\0\0");
        }
        let mut result = vec![];
        codec::transcode(File::open(&file).unwrap(), &file, Profile::Mp3, &mut result).unwrap();
        assert!((47000..51000).contains(&result.len()));
    }
}

#[test]
fn corrupt_audio_fails_without_an_output() {
    let file = tempfile::NamedTempFile::new().unwrap();
    let mut data = vec![];
    assert!(
        codec::transcode(
            file.reopen().unwrap(),
            Path::new("empty.flac"),
            Profile::Mp3,
            &mut data
        )
        .is_err()
    );
    assert!(data.is_empty());
}

#[test]
fn matching_bitrate_uses_the_whole_file_and_requires_a_known_duration() {
    use hibari::{catalog::Item, codec::Encoding};
    let mut item = Item {
        id: "track".into(),
        root: String::new(),
        path: String::new(),
        folder: String::new(),
        version: String::new(),
        title: String::new(),
        artist: String::new(),
        album: String::new(),
        duration_ms: 1000,
        bytes: 0,
        mime: String::new(),
        audio: String::new(),
        video: String::new(),
        convertible: true,
        has_cover: None,
        disc_number: None,
        track_number: None,
        order_tags_scanned: false,
    };
    for (audio, mime, encoding, bytes) in [
        ("MP3", "audio/mpeg", Encoding::Mp3Fixed(192), 24000),
        ("MP3", "audio/mpeg", Encoding::Mp3Variable(2), 23750),
        (
            "Opus",
            "audio/ogg",
            Encoding::Opus {
                kbps: 128,
                variable: true,
            },
            16000,
        ),
    ] {
        item.audio = audio.into();
        item.mime = mime.into();
        item.duration_ms = 1000;
        item.bytes = bytes;
        assert_eq!(encoding.browser_output(&item), Encoding::Original);
        item.bytes += 1;
        assert_eq!(encoding.browser_output(&item), encoding);
        item.bytes = 10;
        item.duration_ms = 0;
        assert_eq!(encoding.browser_output(&item), encoding);
    }
    item.duration_ms = 1000;
    item.audio = "Vorbis".into();
    assert_eq!(
        Encoding::from(Profile::Opus).browser_output(&item),
        Encoding::from(Profile::Opus)
    );
    item.video = "H.264".into();
    assert_eq!(
        Encoding::from(Profile::Mp3).browser_output(&item),
        Encoding::Original
    );
}
