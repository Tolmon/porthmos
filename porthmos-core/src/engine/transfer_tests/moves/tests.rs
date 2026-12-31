use super::super::prelude::*;
use std::{path::PathBuf, sync::Arc};

use porthmos_lfs::from_os_path;
use porthmos_vfs::VfsPath;

use crate::{
    Severity,
    engine::testing::{TestEngine, test_engine},
    transfer::{JobStatus, conflicts::ConflictPolicy},
};

fn local_entry(t: &TestEngine, name: &str) -> Entry {
    let path = t.dir.path().join(name);
    let metadata = std::fs::metadata(&path).unwrap();
    {
        let mut entry = porthmos_vfs::Entry::new(
            from_os_path(&path),
            porthmos_vfs::Metadata::new(
                if metadata.is_dir() { porthmos_vfs::FileKind::Dir } else { porthmos_vfs::FileKind::File },
                metadata.len(),
            ),
        );
        entry.name = name.to_string();
        entry
    }
}

fn local(t: &TestEngine, name: &str) -> PathBuf {
    t.dir.path().join(name)
}

async fn upload(t: &mut TestEngine, session: u64, names: &[&str], dest: &str) {
    let entries = names.iter().map(|name| local_entry(t, name)).collect();
    t.engine.move_entries(Location::Local, entries, Location::Session(session), VfsPath::from(dest));
    t.settle().await;
}

fn move_batch(t: &mut TestEngine, session: u64, roots: Vec<VfsPath>) -> u64 {
    let batch_id = t.engine.tx_mut().transfers.start_batch("batch (move)".to_string());
    t.engine
        .tx_mut()
        .work
        .moves
        .insert(batch_id, MoveBatch { session_id: session, direction: Direction::Upload, roots });
    batch_id
}

#[tokio::test(flavor = "multi_thread")]
async fn the_history_remembers_a_move_under_its_move_label() {
    let mut t = test_engine();
    let (session, remote) = t.add_session("srv");
    remote.dir("/up");
    std::fs::write(local(&t, "a.txt"), b"a").unwrap();
    upload(&mut t, session, &["a.txt"], "/up").await;

    t.engine.publish_transfers();

    let labels: Vec<&str> = t.engine.history.store.entries().iter().map(|entry| entry.label.as_str()).collect();
    assert_eq!(labels, ["a.txt (move)"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_is_never_moved_onto_itself_through_a_loopback_session() {
    let mut t = test_engine();
    t.engine.tx_mut().work.on_conflict = ConflictPolicy::Overwrite;
    let same_place = Arc::new(porthmos_lfs::LocalFs::new(t.dir.path().to_path_buf()));
    let session = t.add_session_with("self", same_place);
    t.engine.book.sessions.get_mut(&session).unwrap().entry.host = "localhost".to_string();
    std::fs::write(local(&t, "a.txt"), b"precious").unwrap();

    let dest = from_os_path(t.dir.path()).to_string_lossy().into_owned();
    upload(&mut t, session, &["a.txt"], &dest).await;

    assert_eq!(std::fs::read(local(&t, "a.txt")).unwrap(), b"precious");
    assert_eq!(t.engine.tx().transfers.jobs().count(), 0);
    let notices = t.notices();
    assert!(
        notices.iter().any(|(severity, message)| *severity == Severity::Warning && message.contains("onto itself")),
        "{notices:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_loopback_session_still_moves_files_to_a_different_place() {
    let mut t = test_engine();
    let elsewhere = tempfile::tempdir().unwrap();
    let place = Arc::new(porthmos_lfs::LocalFs::new(elsewhere.path().to_path_buf()));
    let session = t.add_session_with("self", place);
    t.engine.book.sessions.get_mut(&session).unwrap().entry.host = "127.0.0.1".to_string();
    std::fs::write(local(&t, "a.txt"), b"hello").unwrap();

    upload(&mut t, session, &["a.txt"], &from_os_path(elsewhere.path()).to_string_lossy()).await;

    assert_eq!(std::fs::read(elsewhere.path().join("a.txt")).unwrap(), b"hello");
    assert!(!local(&t, "a.txt").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_upload_batch_is_cleaned_up_even_after_its_session_is_gone() {
    let mut t = test_engine();
    let (session, _remote) = t.add_session("srv");
    std::fs::create_dir_all(local(&t, "tree/hollow")).unwrap();
    let root = local(&t, "tree");
    let batch_id = move_batch(&mut t, session, vec![from_os_path(&root)]);
    t.engine.book.sessions.clear();

    t.engine.finish_move_batch(batch_id);
    t.settle().await;

    assert!(!local(&t, "tree").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_lost_before_the_original_is_removed_fails_the_job_and_keeps_both() {
    let mut t = test_engine();
    let (session, _remote) = t.add_session("srv");
    let batch_id = move_batch(&mut t, session, Vec::new());
    std::fs::write(local(&t, "a.txt"), b"hello").unwrap();
    let source = from_os_path(&local(&t, "a.txt"));
    let id = t.engine.tx_mut().transfers.enqueue(
        session,
        Direction::Upload,
        source,
        "/up/a.txt".to_string(),
        "a.txt".to_string(),
        5,
        Some(batch_id),
    );
    t.engine.tx_mut().transfers.get_mut(id).unwrap().status = JobStatus::InProgress;
    t.engine.book.sessions.clear();

    t.engine.remove_moved_source(id);

    let job = t.engine.tx().transfers.get(id).unwrap();
    assert!(
        matches!(&job.status, JobStatus::Failed(message) if message.to_string().contains("session disconnected")),
        "{:?}",
        job.status
    );
    assert!(local(&t, "a.txt").exists());
}
