use super::super::prelude::*;
use std::time::Duration;

use porthmos_lfs::from_os_path;
use porthmos_vfs::{FileSystem, VfsPath, testing::FakeFs};

use crate::{
    Severity,
    engine::{
        Command, Event, Location, TransferEvent,
        testing::{TestEngine, test_engine},
    },
    transfer::{
        Direction, JobStatus, TransferOutcome,
        rows::{RowKind, RowState},
    },
};

fn batch_of(t: &mut TestEngine, session: u64, names: &[&str], size: usize) -> (u64, Vec<u64>) {
    let batch = t.engine.tx_mut().transfers.start_batch("batch".to_string());
    let ids = names
        .iter()
        .map(|name| {
            std::fs::write(t.dir.path().join(name), vec![5u8; size]).unwrap();
            t.engine.tx_mut().transfers.enqueue(
                session,
                Direction::Upload,
                from_os_path(&t.dir.path().join(name)),
                format!("/up/{name}"),
                name.to_string(),
                size as u64,
                Some(batch),
            )
        })
        .collect();
    (batch, ids)
}

fn job(t: &TestEngine, id: u64) -> crate::transfer::TransferJob {
    t.engine.tx().transfers.get(id).unwrap().clone()
}

fn engine_with_idle_queue(names: &[&str]) -> (TestEngine, FakeFs, u64, Vec<u64>) {
    let mut t = test_engine();
    t.engine.tx_mut().work.max_parallel = 0;
    let (session, remote) = t.add_session("srv");
    remote.dir("/up");
    let (batch, ids) = batch_of(&mut t, session, names, 4000);
    (t, remote, batch, ids)
}

fn mark_running(t: &mut TestEngine, id: u64, bytes: u64) {
    let mut running = t.engine.tx_mut().transfers.get_mut(id).unwrap();
    running.status = JobStatus::InProgress;
    running.transferred_bytes = bytes;
}

#[test]
fn disconnecting_while_a_row_is_paused_fails_its_jobs_and_forgets_the_stops() {
    let (mut t, _remote, batch, ids) = engine_with_idle_queue(&["a.bin", "b.bin"]);
    mark_running(&mut t, ids[0], 100);
    t.engine.handle_command(Command::PauseRow { kind: RowKind::Batch(batch) });
    let session = t.engine.book.sessions.keys().next().copied().unwrap();

    t.engine.disconnect(session);

    assert!(t.engine.tx().work.pause_stops.is_empty());
    assert!(matches!(job(&t, ids[1]).status, JobStatus::Failed(_)));
}
