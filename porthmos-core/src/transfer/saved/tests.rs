use porthmos_vfs::VfsPath;

use super::{load, render, unfinished};
use crate::{
    Paths,
    persist::Loaded,
    transfer::{Direction, JobStatus, TransferQueue},
};

fn queue_with(statuses: &[JobStatus]) -> (TransferQueue, Vec<u64>) {
    let mut queue = TransferQueue::new();
    let batch = queue.start_batch("photos".to_string());
    let ids: Vec<u64> = statuses
        .iter()
        .enumerate()
        .map(|(index, _)| {
            queue.enqueue(
                1,
                Direction::Upload,
                VfsPath::new(&format!("/home/u/{index}.jpg")),
                format!("/srv/{index}.jpg"),
                format!("{index}.jpg"),
                100 + index as u64,
                Some(batch),
            )
        })
        .collect();
    for (id, status) in ids.iter().zip(statuses) {
        queue.get_mut(*id).unwrap().status = status.clone();
    }
    (queue, ids)
}

fn paths_in(dir: &tempfile::TempDir) -> Paths {
    let paths = Paths::in_dir(dir.path());
    std::fs::create_dir_all(paths.unfinished_transfers_file().parent().unwrap()).unwrap();
    paths
}

fn names(_: u64) -> String {
    "srv".to_string()
}

#[test]
fn saved_jobs_survive_a_round_trip_through_the_file_text() {
    let (queue, _) = queue_with(&[JobStatus::Queued, JobStatus::Failed("boom".into())]);
    let saved = unfinished(&queue, names);

    let dir = tempfile::tempdir().unwrap();
    let paths = paths_in(&dir);
    std::fs::write(paths.unfinished_transfers_file(), render(&saved).unwrap()).unwrap();

    match load(&paths) {
        Loaded::Ready(loaded) => assert_eq!(loaded, saved),
        _ => panic!("the file should load"),
    }
}

#[test]
fn a_missing_file_is_not_an_error() {
    let dir = tempfile::tempdir().unwrap();

    assert!(matches!(load(&Paths::in_dir(dir.path())), Loaded::Missing));
}

#[test]
fn an_unreadable_file_is_set_aside_with_a_warning() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths_in(&dir);
    std::fs::write(paths.unfinished_transfers_file(), "jobs = [[[").unwrap();

    match load(&paths) {
        Loaded::SetAside { warning, .. } => {
            assert!(warning.starts_with("The unfinished transfers file was unreadable"))
        }
        _ => panic!("expected the file to be set aside"),
    }
    assert!(!paths.unfinished_transfers_file().exists());
}

#[test]
fn a_file_with_unknown_extra_fields_still_loads() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths_in(&dir);
    let text = "[[jobs]]\nconnection = \"srv\"\ndirection = \"download\"\nlocal_path = \"/d/a\"\nremote_path = \"/a\"\ndisplay_name = \"a\"\ntotal_bytes = 5\nfuture_field = true\n";
    std::fs::write(paths.unfinished_transfers_file(), text).unwrap();

    match load(&paths) {
        Loaded::Ready(jobs) => {
            assert_eq!(jobs.len(), 1);
            assert_eq!(jobs[0].transferred_bytes, 0);
            assert!(!jobs[0].remove_source);
        }
        _ => panic!("the file should load"),
    }
}

#[test]
fn a_failure_with_a_cause_survives_render_and_load() {
    let failure = crate::error::failure_report("Could not copy a.txt", &"disk full");
    let (queue, _) = queue_with(&[JobStatus::Failed(failure)]);
    let saved = unfinished(&queue, names);

    let dir = tempfile::tempdir().unwrap();
    let paths = paths_in(&dir);
    std::fs::write(paths.unfinished_transfers_file(), render(&saved).unwrap()).unwrap();

    match load(&paths) {
        Loaded::Ready(loaded) => assert_eq!(loaded[0].failure.as_deref(), Some("Could not copy a.txt:\ndisk full")),
        _ => panic!("the file should load"),
    }
}
