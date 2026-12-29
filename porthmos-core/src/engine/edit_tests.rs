//! What the engine itself does for external editing; the editing is tested in `porthmos-files`.

use porthmos_vfs::{VfsPath, testing::FakeFs};

use super::{
    Command, Event, Internal, Location,
    testing::{TestEngine, test_engine},
};
use crate::{Severity, edit::EditorExit};

const REMOTE: &str = "/home/user/a.txt";

/// Opens the server file, saves over the copy and closes the editor; the upload is then running.
async fn upload_started(t: &mut TestEngine) -> FakeFs {
    let (session, fs) = t.add_session("prod");
    fs.file(REMOTE, b"old content", Some(10));
    t.engine.handle_command(Command::EditFile { location: Location::Session(session), path: VfsPath::from(REMOTE) });
    t.run_internal().await;
    let (edit_id, file) = t
        .drain()
        .into_iter()
        .find_map(|event| match event {
            Event::EditReady { edit_id, file, .. } => Some((edit_id, file)),
            _ => None,
        })
        .expect("EditReady");
    std::fs::write(file, b"new content!").unwrap();
    t.engine.handle_command(Command::FinishEdit { edit_id, exit: EditorExit::Success });
    fs
}

async fn upload_outcome(t: &mut TestEngine) -> Internal {
    // the inspection, which starts the upload
    t.run_internal().await;
    t.drain();
    t.internal.recv().await.expect("the upload's outcome")
}

#[tokio::test]
async fn an_upload_result_that_arrives_during_shutdown_is_applied() {
    let mut t = test_engine();
    upload_started(&mut t).await;
    let done = upload_outcome(&mut t).await;

    t.engine.apply_late_result(done);

    assert!(t.notices().contains(&(Severity::Info, "Uploaded a.txt".to_string())));
}

#[tokio::test]
async fn a_question_that_arrives_during_shutdown_is_not_asked() {
    let mut t = test_engine();
    let fs = upload_started(&mut t).await;
    fs.file(REMOTE, b"someone else was here", Some(10));
    let done = upload_outcome(&mut t).await;

    t.engine.apply_late_result(done);

    assert!(!t.drain().iter().any(|event| matches!(event, Event::EditQuestion { .. })));
}
