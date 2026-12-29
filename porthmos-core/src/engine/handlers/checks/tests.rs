use porthmos_protocol::testing::Recorded;
use std::{sync::Arc, time::Duration};

use porthmos_exec::{CommandOutput, Exec, FakeExec};
use porthmos_monitor::{Check, CheckKind, CheckOutcome};
use porthmos_vfs::{async_trait, testing::FakeFs};
use tokio::time::timeout;

use crate::engine::{
    Command, Event, SessionId,
    testing::{TestEngine, test_engine},
};

struct Stalled;

#[async_trait]
impl Exec for Stalled {
    async fn run_with_input(
        &self, _command: &porthmos_exec::Command, _input: &[u8],
    ) -> Result<CommandOutput, porthmos_exec::ExecError> {
        std::future::pending().await
    }
}

fn check() -> Check {
    Check::new(CheckKind::Port, "db", "5432").unwrap()
}

fn connect(t: &mut TestEngine, runner: Arc<dyn Exec>) -> SessionId {
    t.add_exec_session("prod", runner)
}

fn start(t: &mut TestEngine, session: SessionId) {
    t.engine.handle_command(Command::CheckConnectivity { session, check: check() });
}

async fn outcome(t: &mut TestEngine) -> CheckOutcome {
    loop {
        let internal = timeout(Duration::from_secs(300), t.internal.recv()).await.expect("progress").unwrap();
        t.engine.handle_internal(internal);
        for event in t.drain() {
            if let Event::Connectivity { outcome, .. } = event {
                return outcome;
            }
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_check_runs_on_the_server_and_reports_back() {
    let mut t = test_engine();
    let runner = FakeExec::new();
    runner.respond_to_text(|input| {
        assert!(input.contains("'db' 5432"), "{input}");
        Ok(CommandOutput { stdout: b"\n@porthmos bash 124 1 2\n".to_vec(), stderr: Vec::new(), status: Some(0) })
    });
    let session = connect(&mut t, runner);

    start(&mut t, session);

    assert_eq!(outcome(&mut t).await, CheckOutcome::TimedOut);
}

#[tokio::test(start_paused = true)]
async fn one_check_runs_at_a_time_and_a_silent_server_times_out() {
    let mut t = test_engine();
    let session = connect(&mut t, Arc::new(Stalled));

    start(&mut t, session);
    start(&mut t, session);

    assert_eq!(t.engine.tasks.live_names().iter().filter(|name| **name == "connectivity-check").count(), 1);
    assert!(matches!(outcome(&mut t).await, CheckOutcome::Failed(_)));
}

#[tokio::test(start_paused = true)]
async fn a_connection_without_commands_says_so() {
    let mut t = test_engine();
    let session = t.add_session_with("files", Arc::new(FakeFs::new()));

    start(&mut t, session);

    let events = t.drain();
    assert!(events.iter().any(|e| matches!(e, Event::Connectivity { outcome: CheckOutcome::Failed(_), .. })));
}
