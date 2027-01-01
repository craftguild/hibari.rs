use super::*;
use crate::{catalog::Item, codec::Encoding};

fn session() -> (Playback, Uuid, Uuid, Settings) {
    let playback = Playback::new(2 << 20, Changes::default());
    let settings = Settings {
        audio: Encoding::Mp3Fixed(192),
        shuffle: false,
        music_only: false,
    };
    let items = (0..4)
        .map(|n| {
            Arc::new(Item {
                id: n.to_string(),
                root: "Music".into(),
                path: format!("Music/{n}.wav"),
                folder: "Music".into(),
                version: "1".into(),
                title: n.to_string(),
                artist: String::new(),
                album: String::new(),
                duration_ms: 180_000,
                bytes: 17_280_044,
                mime: "audio/wav".into(),
                audio: "PCM".into(),
                video: String::new(),
                convertible: true,
                has_cover: Some(false),
                disc_number: None,
                track_number: None,
                order_tags_scanned: true,
            })
        })
        .collect();
    let selection = Selection::new(items, Some("0"), settings).unwrap();
    let timeline = Timeline::new(selection.build(), Some("0"), 4).unwrap();
    let id = Uuid::new_v4();
    let queue = Uuid::new_v4();
    let mut session = Session {
        id,
        queue,
        selection,
        timeline,
        sequence: 0,
        state: State::Ready,
        cursor: Cursor::default(),
        last_seen: Instant::now(),
        history: vec![],
        measurements: Default::default(),
        prefixes: vec![],
        window: Default::default(),
    };
    session.record_transition(State::Ready, true);
    let mut store = playback.store.lock().unwrap();
    store.policies.insert("Music".into(), Policy::default());
    store.sessions.insert(id, session);
    drop(store);
    (playback, id, queue, settings)
}

fn report(queue: Uuid, sequence: u64, slot: usize, state: State) -> Update {
    Update {
        queue,
        sequence,
        state,
        occurrence: Position::base(slot),
        index: Some(slot % 4),
        repeat_all: true,
        repeat_one: false,
        crossfade_seconds: 0,
        position_ms: 0,
        duration_ms: None,
        ahead_ms: 0,
        seeking: false,
        waiting: true,
        attempt: None,
    }
}

#[tokio::test]
async fn invalid_positions_leave_the_entire_session_unchanged() {
    let (playback, id, queue, settings) = session();
    let playing = State::Playing;
    playback.update(id, report(queue, 1, 0, playing)).unwrap();
    let current = {
        let mut store = playback.store.lock().unwrap();
        let session = store.sessions.get_mut(&id).unwrap();
        session.timeline.remove(Position::base(1));
        session.renew();
        session.record_transition(playing, false);
        session.queue
    };
    let mut mismatch = report(current, 4, 2, State::Paused);
    mismatch.index = Some(1);
    for bad in [
        report(queue, 4, 0, State::Paused),
        report(current, 4, 1, State::Paused),
        mismatch,
    ] {
        assert!(playback.update(id, bad).is_err());
    }
    assert!(
        playback
            .configure(id, current, None, Position::base(1), settings)
            .is_err()
    );
    let store = playback.store.lock().unwrap();
    let session = &store.sessions[&id];
    assert_eq!(session.queue, current);
    assert_eq!(session.state, playing);
    assert_eq!(session.timeline.current, Position::base(0));
    assert_eq!(session.sequence, 0);
    assert_eq!(session.history.len(), 3);
    drop(store);
    let view = playback.update(id, report(current, 1, 5, playing)).unwrap();
    assert_eq!(view.current.item.id, "1");
    assert_eq!(view.count, 4);
}

#[tokio::test]
async fn configuration_records_one_transition_even_when_playback_continues() {
    for state in [State::Ready, State::Playing, State::Paused, State::Failed] {
        let (playback, id, queue, mut settings) = session();
        playback.update(id, report(queue, 1, 2, state)).unwrap();
        let before = playback.store.lock().unwrap().sessions[&id].history.len();
        settings.shuffle = true;
        let view = playback
            .configure(id, queue, Some(2), Position::base(2), settings)
            .unwrap();
        assert_ne!(view.id, queue);
        assert_eq!(view.current.item.id, "2");
        playback.update(id, report(view.id, 1, 0, state)).unwrap();
        settings.audio = Encoding::Mp3Fixed(128);
        let changed = playback
            .configure(id, view.id, None, view.current.occurrence, settings)
            .unwrap();
        let store = playback.store.lock().unwrap();
        let history = &store.sessions[&id].history;
        assert_eq!(history.len(), before + 2);
        let reconfigured = if state == State::Failed {
            State::Failed
        } else {
            State::Ready
        };
        for (row, view, target) in [
            (&history[before], view, state),
            (&history[before + 1], changed, reconfigured),
        ] {
            assert_eq!(row.session, id);
            assert_eq!(row.queue, view.id);
            assert_eq!(row.index, view.current.index);
            assert_eq!(row.occurrence, view.current.occurrence.to_string());
            assert_eq!((row.from, row.to), (Some(state), target));
        }
    }
}

#[test]
fn count_excludes_hidden_and_removed_entries_but_keeps_played_tracks() {
    let (playback, id, _, mut settings) = session();
    let mut store = playback.store.lock().unwrap();
    let session = store.sessions.get_mut(&id).unwrap();
    let mut selection = session.selection.clone();
    let clip = Arc::make_mut(&mut selection.items[3]);
    clip.video = "H.264".into();
    clip.mime = "video/mp4".into();
    settings.music_only = true;
    selection.configure("0", settings);
    session.replace(selection, Position::base(1)).unwrap();
    let timeline = &mut session.timeline;
    assert_eq!(timeline.count(), 3);
    timeline.remove(Position::base(2));
    assert_eq!(timeline.count(), 2);
    assert!(timeline.can_shuffle());
    let entry = timeline.entry(Position::base(0));
    timeline.enqueue(vec![entry]);
    assert_eq!(timeline.count(), 3);
    let inserted = timeline.upcoming(false).next().unwrap();
    timeline.advance(inserted, false);
    assert_eq!(timeline.count(), 3);
    timeline.advance(Position::base(4), true);
    assert_eq!(timeline.count(), 3);
}

#[tokio::test]
async fn prefetch_has_one_terminal_event_on_cancellation_or_read_failure() {
    let (_guard, rows) = crate::logging::capture();
    let (playback, id, queue, _) = session();
    let slot = playback.store.lock().unwrap().policies["Music"]
        .slot
        .clone();
    let permit = slot.acquire().await.unwrap();
    let mut update = report(queue, 1, 0, State::Playing);
    update.waiting = false;
    update.ahead_ms = 6000;
    assert_eq!(playback.update(id, update).unwrap().prefixes.len(), 3);
    playback
        .update(id, report(queue, 2, 0, State::Paused))
        .unwrap();
    tokio::task::yield_now().await;
    drop(permit);
    let mut update = report(queue, 3, 0, State::Playing);
    update.waiting = false;
    update.ahead_ms = 6000;
    playback.update(id, update).unwrap();
    let mut events = Vec::new();
    tokio::time::timeout(Duration::from_secs(3), async {
        while events.len() < 12 {
            for line in rows.try_iter() {
                let event: serde_json::Value = serde_json::from_str(&line.unwrap()).unwrap();
                if event["kind"] == "prefetch" {
                    events.push(event);
                }
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(events.len(), 12);
    for (n, started) in events
        .iter()
        .filter(|row| row["event"] == "started")
        .enumerate()
    {
        let related: Vec<_> = events
            .iter()
            .filter(|row| row["prefetch_id"] == started["prefetch_id"])
            .collect();
        assert_eq!(related.len(), 2);
        assert_eq!(
            related[1]["event"],
            if n < 3 { "cancelled" } else { "failed" }
        );
        assert_eq!(related[1]["prepared_bytes"], 0);
    }
}
