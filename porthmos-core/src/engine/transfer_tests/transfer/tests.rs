use super::super::prelude::*;
use std::{collections::HashMap, sync::Arc};

use porthmos_lfs::from_os_path;
use porthmos_vfs::VfsPath;

use porthmos_vfs::testing::FakeFs;

use crate::{
    engine::testing::{TestEngine, test_engine},
    tasks::Scope,
    transfer::{
        conflicts::ConflictPolicy,
        plan::{ExistingFile, PlannedFile},
        rows::RowState,
    },
};

fn enqueue_job(t: &mut TestEngine, session_id: u64, name: &str, batch_id: Option<u64>) -> u64 {
    t.engine.tx_mut().transfers.enqueue(
        session_id,
        Direction::Upload,
        VfsPath::from(format!("/local/{name}")),
        format!("/remote/{name}"),
        name.to_string(),
        10,
        batch_id,
    )
}

fn mark_active(t: &mut TestEngine, id: u64) {
    t.engine.tx_mut().transfers.get_mut(id).unwrap().status = JobStatus::InProgress;
}

fn failed_partial_upload(t: &mut TestEngine, session_id: u64, name: &str) -> u64 {
    let id = enqueue_job(t, session_id, name, None);
    let mut job = t.engine.tx_mut().transfers.get_mut(id).unwrap();
    job.status = JobStatus::Failed("session closed".into());
    job.transferred_bytes = 5;
    id
}

#[tokio::test]
async fn progress_events_update_the_job_and_are_published_at_most_every_interval() {
    let mut t = test_engine();
    t.engine.tx_mut().work.publish_interval = std::time::Duration::from_secs(30);
    let job = enqueue_job(&mut t, 1, "a.txt", None);
    mark_active(&mut t, job);
    t.engine.publish_transfers();
    t.drain();

    t.engine.handle_internal(Internal::Feature(porthmos_kernel::Envelope::new(
        porthmos_transfers::feature::ID,
        TransferEvent::Progress { id: job, transferred: 5 },
    )));
    t.engine.handle_internal(Internal::Feature(porthmos_kernel::Envelope::new(
        porthmos_transfers::feature::ID,
        TransferEvent::Progress { id: job, transferred: 10 },
    )));

    assert_eq!(t.engine.tx().transfers.get(job).unwrap().transferred_bytes, 10);
    let snapshots = t.drain().into_iter().filter(|event| matches!(event, Event::TransfersChanged(_))).count();
    assert_eq!(snapshots, 0, "progress right after a publish is held back");
    t.engine.handle_internal(Internal::Feature(porthmos_kernel::Envelope::new(
        porthmos_transfers::feature::ID,
        TransferEvent::Finished { id: job, outcome: TransferOutcome::Completed },
    )));
    assert!(t.engine.flush_deadline().is_some(), "the finish is published by the trailing flush");
    t.engine.publish_transfers();
    assert!(
        t.drain().iter().any(|event| matches!(event, Event::TransfersChanged(snapshot) if snapshot.active.is_empty()))
    );
}

#[tokio::test]
async fn retry_moves_a_failed_job_onto_the_reconnected_session_and_resumes_it() {
    let mut t = test_engine();
    let (old_session, _) = t.add_session("alpha");
    let failed = failed_partial_upload(&mut t, old_session, "big.bin");
    t.engine.disconnect(old_session);
    let (new_session, _) = t.add_session("alpha");
    assert_ne!(old_session, new_session);

    t.engine.retry_row(RowKind::Single(failed));

    let job = t.engine.tx().transfers.get(failed).unwrap();
    assert_eq!(job.session_id, new_session);
    assert!(job.resume);
    assert!(matches!(job.status, JobStatus::Queued | JobStatus::InProgress), "{:?}", job.status);
}

#[test]
fn retry_names_the_connection_to_reconnect_when_none_is_live() {
    let mut t = test_engine();
    let (old_session, _) = t.add_session("alpha");
    let failed = failed_partial_upload(&mut t, old_session, "big.bin");
    t.engine.disconnect(old_session);
    t.drain();

    t.engine.retry_row(RowKind::Single(failed));

    assert_eq!(t.engine.tx().transfers.get(failed).unwrap().status, JobStatus::Failed("session closed".into()));
    let warnings: Vec<String> = t
        .notices()
        .into_iter()
        .filter(|(severity, _)| *severity == Severity::Warning)
        .map(|(_, message)| message)
        .collect();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("alpha"), "{}", warnings[0]);
}

#[test]
fn retry_does_not_reuse_a_session_that_is_still_listed_but_lost() {
    let mut t = test_engine();
    let (lost, _) = t.add_session("alpha");
    let failed = failed_partial_upload(&mut t, lost, "big.bin");
    t.engine.book.lost_sessions.insert(lost);
    t.drain();

    t.engine.retry_row(RowKind::Single(failed));

    assert_eq!(t.engine.tx().transfers.get(failed).unwrap().session_id, lost);
    assert_eq!(t.engine.tx().transfers.get(failed).unwrap().status, JobStatus::Failed("session closed".into()));
    assert_eq!(t.notices(), vec![(Severity::Warning, "Can't retry: reconnect to alpha first".to_string())]);
}

#[tokio::test]
async fn retry_moves_a_job_off_a_lost_session_onto_a_healthy_one_with_the_same_name() {
    let mut t = test_engine();
    let (lost, _) = t.add_session("alpha");
    let failed = failed_partial_upload(&mut t, lost, "big.bin");
    t.engine.book.lost_sessions.insert(lost);
    let (healthy, _) = t.add_session("alpha");

    t.engine.retry_row(RowKind::Single(failed));

    assert_eq!(t.engine.tx().transfers.get(failed).unwrap().session_id, healthy);
}

#[tokio::test]
async fn retry_leaves_the_queue_and_the_row_route_consistent_after_moving_sessions() {
    let mut t = test_engine();
    let (old_session, _) = t.add_session("alpha");
    let batch = t.engine.tx_mut().transfers.start_batch("photos".to_string());
    let first = enqueue_job(&mut t, old_session, "a", Some(batch));
    let second = enqueue_job(&mut t, old_session, "b", Some(batch));
    for id in [first, second] {
        t.engine.tx_mut().transfers.get_mut(id).unwrap().status = JobStatus::Failed("session closed".into());
    }
    t.engine.disconnect(old_session);
    let (new_session, _) = t.add_session("alpha");

    t.engine.retry_row(RowKind::Batch(batch));

    t.engine.tx().transfers.assert_consistent();
    let row = t.engine.tx().transfers.row(RowKind::Batch(batch)).unwrap();
    assert_eq!(row.session_id, Some(new_session));
}

#[tokio::test]
async fn retry_points_a_move_batch_at_the_reconnected_session() {
    let mut t = test_engine();
    let (old_session, _) = t.add_session("alpha");
    let batch = t.engine.tx_mut().transfers.start_batch("photos".to_string());
    t.engine
        .tx_mut()
        .work
        .moves
        .insert(batch, MoveBatch { session_id: old_session, direction: Direction::Upload, roots: Vec::new() });
    let failed = enqueue_job(&mut t, old_session, "a", Some(batch));
    t.engine.tx_mut().transfers.get_mut(failed).unwrap().status = JobStatus::Failed("session closed".into());
    t.engine.disconnect(old_session);
    let (new_session, _) = t.add_session("alpha");

    t.engine.retry_row(RowKind::Batch(batch));

    assert_eq!(t.engine.tx().work.moves[&batch].session_id, new_session);
}
