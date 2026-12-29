use super::super::prelude::*;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, UNIX_EPOCH},
};

use porthmos_lfs::from_os_path;
use porthmos_vfs::VfsPath;
use porthmos_vfs::testing::FakeFs;

use crate::{
    engine::{
        Command, Event,
        testing::{TestEngine, test_engine},
    },
    sync::{SyncBy, SyncDirection, SyncReason},
    transfer::rows::RowKind,
};

const REMOTE_ROOT: &str = "/srv";

fn options(direction: SyncDirection, by: SyncBy) -> SyncOptions {
    SyncOptions { direction, by, subfolders: true, mirror: false }
}

fn connect(t: &mut TestEngine, name: &str) -> (u64, FakeFs) {
    let (session, remote) = t.add_session(name);
    remote.dir(REMOTE_ROOT);
    (session, remote)
}

fn work_dir(t: &TestEngine) -> PathBuf {
    let dir = t.dir.path().join("work");
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn set_local_time(path: &Path, seconds: u64) {
    std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(UNIX_EPOCH + Duration::from_secs(seconds))
        .unwrap();
}

fn write_local(t: &TestEngine, name: &str, data: &[u8], seconds: u64) -> PathBuf {
    let path = work_dir(t).join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, data).unwrap();
    set_local_time(&path, seconds);
    path
}

fn plan_of(events: Vec<Event>) -> Option<Arc<SyncPlan>> {
    events.into_iter().find_map(|event| match event {
        Event::SyncPlanReady(plan) => Some(plan),
        _ => None,
    })
}

fn start(t: &mut TestEngine, session: u64, options: SyncOptions) {
    let local_dir = work_dir(t);
    t.engine.handle_command(Command::StartSync {
        session,
        local_dir: from_os_path(&local_dir),
        remote_dir: VfsPath::from(REMOTE_ROOT),
        options,
    });
}

async fn scan(t: &mut TestEngine, session: u64, options: SyncOptions) -> Arc<SyncPlan> {
    start(t, session, options);
    t.run_internal().await;
    plan_of(t.drain()).expect("a sync plan")
}

fn cancelled_notice(events: &[Event]) -> bool {
    events.iter().any(|event| matches!(event, Event::Notice { message, .. } if message == "Sync cancelled"))
}

async fn finished_scan(t: &mut TestEngine) -> Internal {
    tokio::time::timeout(Duration::from_secs(2), t.internal.recv())
        .await
        .expect("an internal event within two seconds")
        .expect("the internal channel is open")
}

fn ticked(plan: &SyncPlan) -> Vec<(u32, SyncAction)> {
    plan.items.iter().filter(|item| item.ticked).map(|item| (item.id, item.action)).collect()
}

async fn finish_transfers(t: &mut TestEngine) {
    for _ in 0..200 {
        let busy = t.engine.tx().transfers.active_count() > 0
            || t.engine.tx().transfers.queued_count() > 0
            || !t.engine.tx().work.planning.is_empty();
        if !busy {
            return;
        }
        t.run_internal().await;
    }
    panic!("the transfers did not finish");
}

fn planning_batch(t: &TestEngine, direction: Direction) -> u64 {
    t.engine.tx().work.planning.iter().find(|scan| scan.direction == direction).expect("a planning row").batch_id
}

#[tokio::test]
async fn disconnecting_withdraws_the_sessions_plans_and_only_those() {
    let mut t = test_engine();
    let (first, _a) = connect(&mut t, "one");
    let (second, _b) = connect(&mut t, "two");
    write_local(&t, "a.txt", b"x", 5);
    let plan_one = scan(&mut t, first, options(SyncDirection::LocalToRemote, SyncBy::Time)).await;
    let plan_two = scan(&mut t, second, options(SyncDirection::LocalToRemote, SyncBy::Time)).await;

    t.engine.disconnect(first);

    let withdrawn: Vec<Vec<u64>> = t
        .drain()
        .into_iter()
        .filter_map(|event| match event {
            Event::SyncWithdrawn { sync_ids } => Some(sync_ids),
            _ => None,
        })
        .collect();
    assert_eq!(withdrawn, vec![vec![plan_one.sync_id]]);
    assert!(t.engine.tx().sync.plans.contains_key(&plan_two.sync_id));
}

#[tokio::test]
async fn disconnecting_during_a_scan_cancels_it_quietly() {
    let mut t = test_engine();
    let (session, _remote) = connect(&mut t, "prod");
    write_local(&t, "a.txt", b"x", 5);
    start(&mut t, session, options(SyncDirection::LocalToRemote, SyncBy::Time));
    t.engine.disconnect(session);
    t.drain();

    t.run_internal().await;

    let events = t.drain();
    assert!(plan_of(events.clone()).is_none());
    assert!(!events.iter().any(|event| matches!(event, Event::Notice { message, .. } if message == "Sync cancelled")));
    assert!(t.engine.tx().work.planning.is_empty() && t.engine.tx().sync.scanning.is_empty());
}

#[tokio::test]
async fn a_panicking_scan_is_a_sync_failure_not_a_failed_copy() {
    let mut t = test_engine();
    let (session, _remote) = connect(&mut t, "prod");
    start(&mut t, session, options(SyncDirection::LocalToRemote, SyncBy::Time));
    let sync_id = t.engine.tx().work.planning[0].batch_id;
    t.drain();

    t.engine.handle_internal(Internal::TaskPanicked {
        name: "sync-scan",
        scope: Scope::Planning(sync_id),
        message: "boom".to_string(),
    });

    assert!(t.engine.tx().work.planning.is_empty() && t.engine.tx().sync.scanning.is_empty());
    assert!(t.engine.history.store.entries().is_empty());
    assert!(t.engine.tx().transfers.batch_label(sync_id).is_none());
    let notices = t.notices();
    assert!(
        notices.iter().any(|(severity, message)| *severity == crate::Severity::Error
            && message == "A background task failed: sync-scan"),
        "{notices:?}"
    );
}

#[tokio::test]
async fn a_plan_that_arrives_after_its_session_disconnected_is_dropped_with_an_error() {
    let mut t = test_engine();
    let (session, _remote) = connect(&mut t, "prod");
    write_local(&t, "a.txt", b"x", 5);
    start(&mut t, session, options(SyncDirection::LocalToRemote, SyncBy::Time));
    let done = finished_scan(&mut t).await;
    t.engine.book.sessions.remove(&session);
    t.drain();

    t.engine.handle_internal(done);

    let events = t.drain();
    assert!(plan_of(events.clone()).is_none());
    assert!(events.iter().any(|event| matches!(event, Event::Notice { severity: crate::Severity::Error, message } if message == "Sync failed: session disconnected")));
    assert!(t.engine.tx().sync.plans.is_empty());
    assert!(t.engine.tx().work.planning.is_empty() && t.engine.tx().sync.scanning.is_empty());
}

#[tokio::test]
async fn a_disconnect_after_the_scan_finished_cancels_it_quietly() {
    let mut t = test_engine();
    let (session, _remote) = connect(&mut t, "prod");
    write_local(&t, "a.txt", b"x", 5);
    start(&mut t, session, options(SyncDirection::LocalToRemote, SyncBy::Time));
    let done = finished_scan(&mut t).await;
    t.engine.disconnect(session);
    t.drain();

    t.engine.handle_internal(done);

    let events = t.drain();
    assert!(plan_of(events.clone()).is_none());
    assert!(!cancelled_notice(&events));
    assert!(!events.iter().any(|event| matches!(event, Event::Notice { severity: crate::Severity::Error, .. })));
    assert!(t.engine.tx().work.planning.is_empty() && t.engine.tx().sync.scanning.is_empty());
}

#[tokio::test]
async fn shutting_down_during_a_scan_writes_no_history_entry() {
    let mut t = test_engine();
    let (session, _remote) = connect(&mut t, "prod");
    write_local(&t, "a.txt", b"x", 5);
    start(&mut t, session, options(SyncDirection::LocalToRemote, SyncBy::Time));

    t.engine.record_interrupted();

    assert!(t.engine.history.store.entries().is_empty());
}

#[tokio::test]
async fn a_copy_scan_is_still_recorded_as_interrupted_at_shutdown() {
    let mut t = test_engine();
    let (session, _remote) = connect(&mut t, "prod");
    let batch = t.engine.tx_mut().transfers.start_batch("copy".to_string());
    t.engine.tx_mut().work.planning.push(PlanningScan {
        batch_id: batch,
        session_id: session,
        direction: Direction::Upload,
        display_name: "copy".to_string(),
    });

    t.engine.record_interrupted();

    assert_eq!(t.engine.history.store.entries().len(), 1);
}

#[tokio::test]
async fn withdrawing_nothing_emits_nothing() {
    let mut t = test_engine();
    let (session, _remote) = connect(&mut t, "prod");
    t.drain();

    t.engine.disconnect(session);
    t.engine.handle_command(Command::CancelAllTransfers);

    assert!(!t.drain().iter().any(|event| matches!(event, Event::SyncWithdrawn { .. })));
}

#[tokio::test]
async fn a_session_that_vanished_before_running_is_an_error() {
    let mut t = test_engine();
    let (session, _remote) = connect(&mut t, "prod");
    write_local(&t, "a.txt", b"1", 10);
    let plan = scan(&mut t, session, options(SyncDirection::LocalToRemote, SyncBy::Time)).await;
    t.engine.book.sessions.remove(&session);
    t.drain();

    t.engine.handle_command(Command::RunSync { sync_id: plan.sync_id, choices: ticked(&plan) });

    assert!(
        t.notices()
            .iter()
            .any(|(severity, message)| *severity == crate::Severity::Error && message.contains("disconnected"))
    );
    assert!(
        t.engine.tx().work.planning.is_empty()
            && t.engine.tx().sync.scanning.is_empty()
            && t.engine.tx().sync.plans.is_empty()
    );
    assert!(t.engine.tx().transfers.active_count() == 0 && t.engine.tx().transfers.queued_count() == 0);
    assert!(t.engine.snapshot().rows.is_empty());
}

#[tokio::test]
async fn a_panicking_folder_creation_fails_only_its_own_direction_and_writes_no_history() {
    let mut t = test_engine();
    let (session, remote) = connect(&mut t, "prod");
    write_local(&t, "up.txt", b"u", 10);
    remote.file("/srv/down.txt", b"d", Some(20));
    let plan = scan(&mut t, session, options(SyncDirection::Both, SyncBy::Time)).await;
    t.drain();
    t.engine.handle_command(Command::RunSync { sync_id: plan.sync_id, choices: ticked(&plan) });
    let upload = planning_batch(&t, Direction::Upload);

    t.engine.handle_internal(Internal::TaskPanicked {
        name: "sync-folders",
        scope: Scope::Planning(upload),
        message: "boom".to_string(),
    });

    assert_eq!(t.engine.tx().work.planning.len(), 1);
    assert!(!t.engine.tx().sync.scanning.contains(&upload));
    assert!(t.engine.history.store.entries().is_empty());
    assert!(t.engine.tx().transfers.batch_label(upload).is_none());
    let notices = t.notices();
    assert!(
        notices.iter().any(|(severity, message)| *severity == crate::Severity::Error
            && message == "A background task failed: sync-folders"),
        "{notices:?}"
    );

    finish_transfers(&mut t).await;

    assert_eq!(std::fs::read(t.dir.path().join("work/down.txt")).unwrap(), b"d");
    assert!(!remote.exists("/srv/up.txt"));
    assert!(t.engine.tx().sync.scanning.is_empty() && t.engine.tx().work.planning.is_empty());
}

#[tokio::test]
async fn shutting_down_during_folder_creation_writes_no_history_for_that_row() {
    let mut t = test_engine();
    let (session, remote) = connect(&mut t, "prod");
    write_local(&t, "up.txt", b"u", 10);
    remote.file("/srv/down.txt", b"d", Some(20));
    let plan = scan(&mut t, session, options(SyncDirection::Both, SyncBy::Time)).await;
    t.engine.handle_command(Command::RunSync { sync_id: plan.sync_id, choices: ticked(&plan) });
    assert_eq!(t.engine.tx().work.planning.len(), 2);

    t.engine.record_interrupted();

    assert!(t.engine.history.store.entries().is_empty());
}

#[tokio::test]
async fn a_cancel_during_folder_creation_copies_nothing_and_writes_no_history() {
    let mut t = test_engine();
    let (session, remote) = connect(&mut t, "prod");
    write_local(&t, "deep/up.txt", b"u", 10);
    let plan = scan(&mut t, session, options(SyncDirection::LocalToRemote, SyncBy::Time)).await;
    t.engine.handle_command(Command::RunSync { sync_id: plan.sync_id, choices: ticked(&plan) });
    t.drain();

    t.engine.handle_command(Command::CancelAllTransfers);
    finish_transfers(&mut t).await;

    assert!(!remote.exists("/srv/deep/up.txt"));
    assert!(cancelled_notice(&t.drain()));
    assert!(t.engine.history.store.entries().is_empty());
    assert!(t.engine.tx().sync.scanning.is_empty() && t.engine.tx().work.planning.is_empty());
}

#[tokio::test]
async fn a_cancel_that_arrives_after_the_folders_were_made_still_cancels_the_batch() {
    let mut t = test_engine();
    let (session, remote) = connect(&mut t, "prod");
    write_local(&t, "up.txt", b"u", 10);
    let plan = scan(&mut t, session, options(SyncDirection::LocalToRemote, SyncBy::Time)).await;
    t.engine.handle_command(Command::RunSync { sync_id: plan.sync_id, choices: ticked(&plan) });
    let done = finished_scan(&mut t).await;
    t.drain();

    t.engine.handle_command(Command::CancelAllTransfers);
    t.engine.handle_internal(done);

    assert!(cancelled_notice(&t.drain()));
    assert!(!remote.exists("/srv/up.txt"));
    assert!(t.engine.tx().transfers.active_count() == 0 && t.engine.tx().transfers.queued_count() == 0);
    assert!(t.engine.history.store.entries().is_empty());
    assert!(t.engine.tx().sync.scanning.is_empty() && t.engine.tx().work.planning.is_empty());
}
