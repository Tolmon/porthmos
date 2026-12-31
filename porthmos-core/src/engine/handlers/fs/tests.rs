//! What the engine adds around the files feature; the feature's own behaviour is tested in `porthmos-files`.

use std::time::Duration;

use porthmos_vfs::VfsPath;

use crate::engine::{Command, Event, Location, testing::test_engine};

#[tokio::test]
async fn the_start_folder_listing_also_reports_free_space() {
    let mut t = test_engine();
    let (session, remote) = t.add_session("srv");
    remote.dir("/home/user/work").with_free_space(9_000);
    t.engine
        .book
        .sessions
        .get_mut(&session)
        .unwrap()
        .entry
        .options
        .insert("remote_path".to_string(), "work".to_string());

    t.engine.open_start_directory(session);

    assert!(matches!(t.next_event().await, Event::Listed { .. }));
    assert!(matches!(t.next_event().await, Event::FreeSpace { bytes: Some(9_000), .. }));
}

#[tokio::test]
async fn disconnecting_the_session_stops_its_running_hash_and_nothing_more_arrives() {
    let mut t = test_engine();
    let (session, remote) = t.add_session("srv");
    remote.file("/stuck", b"abcdef", None);
    remote.hanging_reads("/stuck", 0);

    t.engine.handle_command(Command::Checksum {
        request_id: 20,
        location: Location::Session(session),
        paths: vec![VfsPath::new("/stuck")],
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    t.engine.handle_command(Command::Disconnect { session });
    tokio::time::sleep(Duration::from_millis(300)).await;

    assert!(t.engine.tasks.live_names().is_empty(), "{:?}", t.engine.tasks.live_names());
    assert!(!t.drain().iter().any(|event| matches!(event, Event::Checksummed { .. } | Event::ChecksumProgress { .. })));
}

#[tokio::test]
async fn previewing_does_not_touch_the_transfer_queue_or_publish_notices() {
    let mut t = test_engine();
    let (session, remote) = t.add_session("srv");
    remote.file("/srv/a.txt", b"hello", Some(1));
    t.drain();

    let location = Location::Session(session);
    t.engine.handle_command(Command::Preview { request_id: 1, location, path: VfsPath::from("/srv/a.txt") });
    t.run_internal().await;

    let events = t.drain();
    assert!(events.iter().all(|event| matches!(event, Event::PreviewReady { .. })), "{events:?}");
    assert_eq!(t.engine.tx().transfers.jobs().count(), 0);
}
