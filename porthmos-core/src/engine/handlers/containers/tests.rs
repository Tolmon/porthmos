use std::{sync::Arc, time::Duration};

use porthmos_exec::{CommandOutput, FakeExec};
use porthmos_monitor::ContainerRef;
use porthmos_protocol::testing::Recorded;
use tokio::time::timeout;

use crate::{
    ContainersState, Severity,
    engine::{
        Command, Event, SessionId,
        testing::{TestEngine, test_engine},
    },
};

const ROWS: &str = "aaa\tweb\tnginx\trunning\tUp\t\t\"\"\nbbb\tjob\talpine\texited\tExited (0)\t\t\"\"\n";

fn reference(text: &str) -> ContainerRef {
    ContainerRef::new(text).unwrap()
}

async fn next_event<T>(t: &mut TestEngine, wanted: impl Fn(Event) -> Option<T>) -> T {
    loop {
        let event = timeout(Duration::from_secs(300), async {
            tokio::select! {
                event = t.events.recv() => Some(event.unwrap()),
                internal = t.internal.recv() => { t.engine.handle_internal(internal.unwrap()); None }
            }
        })
        .await
        .expect("an event");
        if let Some(found) = event.and_then(&wanted) {
            return found;
        }
    }
}

/// An engine with one server whose container list is on screen.
async fn with_snapshot() -> (TestEngine, SessionId) {
    let mut t = test_engine();
    let runner = FakeExec::new();
    runner.respond_to_text(|input| {
        let stdout = match input.find("@@").filter(|_| input.contains("m containers")) {
            Some(start) => {
                let token = &input[start + 2..start + 2 + input[start + 2..].find(':').unwrap()];
                format!("@@{token}:os\nLinux\n@@{token}:access\ndirect\n@@{token}:containers\n{ROWS}@@{token}:end\n")
            }
            None => String::new(),
        };
        Ok(CommandOutput { stdout: stdout.into_bytes(), stderr: Vec::new(), status: Some(0) })
    });
    let session = t.add_exec_session("prod", Arc::clone(&runner) as _);
    t.engine.handle_command(Command::StartContainers { session });
    next_event(&mut t, |event| match event {
        Event::Containers { state: ContainersState::Snapshot(_), .. } => Some(()),
        _ => None,
    })
    .await;
    t.drain();
    (t, session)
}

async fn open_files(t: &mut TestEngine, session: SessionId) -> SessionId {
    t.engine.handle_command(Command::OpenContainerFiles { session, container: reference("aaa") });
    next_event(t, |event| match event {
        Event::ContainerFilesOpened { session } => Some(session),
        _ => None,
    })
    .await
}

#[tokio::test(start_paused = true)]
async fn a_containers_files_open_once_as_their_own_tab_and_close_with_the_server() {
    let (mut t, session) = with_snapshot().await;

    let child = open_files(&mut t, session).await;
    assert_eq!(open_files(&mut t, session).await, child);

    assert_ne!(child, session);
    assert_eq!(t.engine.book.sessions[&child].name, "web @ prod");
    assert!(t.engine.book.sessions[&child].exec.is_none());
    assert!(t.engine.shell_target(child).is_none(), "a terminal here would open on the server itself");
    t.engine.remember_open_connections();
    assert!(!t.engine.ui_state.reopen.contains(&"web @ prod".to_string()));

    t.engine.handle_command(Command::Disconnect { session });
    assert!(t.engine.book.sessions.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_stopped_container_has_no_files_to_open() {
    let (mut t, session) = with_snapshot().await;

    t.engine.handle_command(Command::OpenContainerFiles { session, container: reference("bbb") });

    assert_eq!(
        next_event(&mut t, |event| match event {
            Event::Notice { severity, .. } => Some(severity),
            _ => None,
        })
        .await,
        Severity::Warning
    );
    assert_eq!(t.engine.book.sessions.len(), 1);
}
