use porthmos_protocol::testing::Recorded;
use std::sync::{Arc, Mutex};

use porthmos_exec::{CommandOutput, FakeExec};
use porthmos_kernel::{Context, Envelope, Feature, FeatureId, Features, Summary};
use porthmos_monitor::Privilege;
use porthmos_vfs::FileSystem;

use super::ListedContainers;
use crate::{
    Severity,
    engine::{
        Command, Event, Internal, Location,
        testing::{TestEngine, sample_entry, test_engine},
    },
    history::{HistoryEntry, HistoryResult},
    i18n,
    tasks::Scope,
    transfer::Direction,
};

const RECORDER: FeatureId = FeatureId("recorder");

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<String>>>);

impl Log {
    fn lines(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }

    fn push(&self, line: impl Into<String>) {
        self.0.lock().unwrap().push(line.into());
    }
}

struct Recorder(Log);

impl Feature for Recorder {
    fn id(&self) -> FeatureId {
        RECORDER
    }

    fn started(&mut self, _context: &Context<'_>) {
        self.0.push("started");
    }

    fn handle_command(&mut self, context: &Context<'_>, command: Envelope) {
        let Some(text) = command.payload::<String>() else {
            return;
        };
        self.0.push(format!("command {text}"));
        match text.as_str() {
            "emit" => context.emit(RECORDER, "event".to_string()),
            "hooks" => {
                context.announce(Severity::Error, "announced");
                context.location_changed(Location::Local);
                context.record_history(history_entry());
                context.record_history("not an entry");
            }
            "audit" => context.trail(1)("upload", false, "/srv/file"),
            "report" => context.report(Severity::Warning, "reported"),
            "panic" => {
                context.tasks().spawn("own", Scope::Test, |_| async { panic!("scripted") });
            }
            "again" => context.send(Envelope::new(RECORDER, "second".to_string())),
            _ => {}
        }
    }

    fn after_command(&mut self, _context: &Context<'_>) {
        self.0.push("after");
    }

    fn shutdown(&mut self, context: &Context<'_>) {
        self.0.push("shutdown");
        context.record_history(history_entry());
    }

    fn summary(&self) -> Summary {
        Summary { total: self.0.lines().len(), ..Summary::default() }
    }

    fn session_connected(&mut self, _context: &Context<'_>, session: u64, connection: &str) {
        self.0.push(format!("connected {session} {connection}"));
    }

    fn session_closed(&mut self, _context: &Context<'_>, session: u64) -> usize {
        self.0.push(format!("closed {session}"));
        2
    }

    fn task_panicked(&mut self, _context: &Context<'_>, name: &'static str, scope: Scope) -> bool {
        self.0.push(format!("panicked {name} {scope:?}"));
        name == "own"
    }

    fn session_lost(&mut self, _context: &Context<'_>, session: u64) {
        self.0.push(format!("lost {session}"));
    }

    fn connection_renamed(&mut self, _context: &Context<'_>, old: &str, new: &str) {
        self.0.push(format!("renamed {old} {new}"));
    }

    fn connection_deleted(&mut self, _context: &Context<'_>, connection: &str) {
        self.0.push(format!("deleted {connection}"));
    }
}

fn history_entry() -> HistoryEntry {
    HistoryEntry {
        finished_at: Default::default(),
        connection: "srv".to_string(),
        direction: Direction::Upload,
        label: "file".to_string(),
        local_path: String::new(),
        remote_path: String::new(),
        files_done: 1,
        files_total: 1,
        bytes: 0,
        result: HistoryResult::Done,
        failed_count: 0,
        failed_files: Vec::new(),
    }
}

fn engine_with_recorder() -> (TestEngine, Log) {
    let log = Log::default();
    let mut t = test_engine();
    t.engine.features = Features::new(vec![Box::new(Recorder(log.clone()))]);
    (t, log)
}

fn say(text: &str) -> Envelope {
    Envelope::new(RECORDER, text.to_string())
}

#[tokio::test]
async fn a_command_envelope_reaches_the_feature_it_names() {
    let (mut t, log) = engine_with_recorder();
    t.engine.handle_command(Command::Feature(say("hello")));
    t.engine.handle_command(Command::Feature(Envelope::new(FeatureId("unknown"), 1u8)));
    assert_eq!(log.lines(), vec!["command hello", "after", "after"]);
}

#[tokio::test]
async fn a_feature_event_reaches_the_event_channel() {
    let (mut t, _log) = engine_with_recorder();
    t.engine.handle_command(Command::Feature(say("emit")));
    let emitted: Vec<String> = t
        .drain()
        .into_iter()
        .filter_map(|event| match event {
            Event::Feature(envelope) => envelope.payload::<String>().cloned(),
            _ => None,
        })
        .collect();
    assert_eq!(emitted, vec!["event"]);
}

#[tokio::test]
async fn a_feature_can_report_to_the_user() {
    let (mut t, _log) = engine_with_recorder();
    t.engine.handle_command(Command::Feature(say("report")));
    assert_eq!(t.first_notice(), Some((Severity::Warning, "reported".to_string())));
}

#[tokio::test]
async fn a_message_sent_by_a_feature_arrives_through_the_internal_queue() {
    let (mut t, log) = engine_with_recorder();
    t.engine.handle_command(Command::Feature(say("again")));
    let queued = t.internal.recv().await.unwrap();
    assert!(matches!(queued, Internal::Feature(_)));
    t.engine.handle_internal(queued);
    assert_eq!(log.lines(), vec!["command again", "after", "command second", "after"]);
}

#[tokio::test]
async fn features_start_once_when_the_engine_starts() {
    let (mut t, log) = engine_with_recorder();
    t.engine.start_features();
    assert_eq!(log.lines(), vec!["started"]);
}

#[tokio::test]
async fn the_session_lifecycle_is_broadcast_to_every_feature() {
    let (mut t, log) = engine_with_recorder();
    let fs: Arc<dyn porthmos_vfs::FileSystem> = Arc::new(porthmos_vfs::testing::FakeFs::new());
    let protocol: Arc<dyn porthmos_protocol::Protocol> =
        Arc::new(porthmos_protocol::testing::FakeProtocol::new(porthmos_vfs::testing::FakeFs::new()));
    t.engine.finish_connect(sample_entry("web"), protocol, fs.into(), None);
    let session = *t.engine.book.sessions.keys().next().unwrap();

    t.engine.session_health_changed(session, false);
    t.engine.session_health_changed(session, true);
    t.engine.disconnect(session);

    let order: Vec<String> = log
        .lines()
        .into_iter()
        .filter(|line| line.starts_with("lost") || line.starts_with("closed") || line.starts_with("connected"))
        .collect();
    assert_eq!(
        order,
        vec![
            format!("connected {session} web"),
            format!("lost {session}"),
            format!("connected {session} web"),
            format!("closed {session}"),
        ]
    );
}

#[tokio::test]
async fn renaming_and_deleting_a_connection_is_broadcast() {
    let (mut t, log) = engine_with_recorder();
    t.engine.connection_renamed("old", "new");
    t.engine.connection_deleted("new");
    assert_eq!(log.lines(), vec!["renamed old new", "deleted new"]);
}

#[tokio::test]
async fn a_feature_can_read_the_session_filesystem_and_its_listed_containers() {
    let runner = FakeExec::new();
    runner.respond_to_text(|input| {
        let start = input.find("@@").expect("a token") + 2;
        let token = &input[start..start + input[start..].find(':').unwrap()];
        let rows = "aaa\tweb\tnginx\trunning\tUp\t\t\"\"\n";
        let text = format!("@@{token}:os\nLinux\n@@{token}:access\nsudo\n@@{token}:containers\n{rows}@@{token}:end\n");
        Ok(CommandOutput { stdout: text.into_bytes(), stderr: Vec::new(), status: Some(0) })
    });
    let mut t = test_engine();
    let session = t.add_exec_session("srv", runner);

    assert!(Context::new(&t.engine).capability::<Arc<dyn FileSystem>>(session).is_some());
    assert!(Context::new(&t.engine).capability::<ListedContainers>(session).is_none());

    t.engine.handle_command(Command::StartContainers { session });
    let internal = t.internal.recv().await.unwrap();
    t.engine.handle_internal(internal);

    let (containers, privilege) = Context::new(&t.engine).capability::<ListedContainers>(session).unwrap();
    assert_eq!(containers.len(), 1);
    assert_eq!(containers[0].name, "web");
    assert_eq!(privilege, Privilege::Sudo);
}

#[tokio::test]
async fn a_feature_can_look_a_session_up_while_it_is_open_lost_and_closed() {
    let mut t = test_engine();
    let (older, _) = t.add_session("srv");
    let (newer, _) = t.add_session("srv");
    let lookup = |t: &TestEngine, id| Context::new(&t.engine).session(id).unwrap();

    assert!(!lookup(&t, newer).open.unwrap().lost);
    t.engine.session_health_changed(newer, false);
    assert!(lookup(&t, newer).open.unwrap().lost);
    assert_eq!(Context::new(&t.engine).usable_session_for("srv"), Some(older));
    assert_eq!(Context::new(&t.engine).session_for("srv"), Some(newer));

    t.engine.disconnect(newer);
    let closed = lookup(&t, newer);
    assert_eq!((closed.connection.as_str(), closed.open), ("srv", None));
    assert!(Context::new(&t.engine).session(999).is_none());
}

#[tokio::test]
async fn a_feature_can_announce_refresh_and_record_history() {
    let (mut t, _log) = engine_with_recorder();
    t.engine.handle_command(Command::Feature(say("hooks")));
    let events = t.drain();
    assert!(events.iter().any(|event| matches!(event, Event::LocationChanged { location: Location::Local })));
    assert!(
        events.iter().any(
            |event| matches!(event, Event::Notice { severity: Severity::Error, message } if *message == "announced")
        )
    );
    assert!(events.iter().any(|event| matches!(event, Event::History(entries) if entries == &[history_entry()])));
}

#[tokio::test]
async fn a_feature_writes_to_the_audit_log_of_a_session() {
    let (mut t, _log) = engine_with_recorder();
    t.engine.open_audit();
    t.engine.handle_command(Command::Feature(say("audit")));
    let written = std::fs::read_to_string(t.engine.host.paths.audit_file()).unwrap();
    assert!(written.contains("upload") && written.contains("/srv/file") && written.contains("failed"), "{written}");
}

#[tokio::test]
async fn dropping_the_engine_still_stores_what_a_feature_records_at_shutdown() {
    let (t, log) = engine_with_recorder();
    let file = t.engine.host.paths.history_file();
    drop(t.engine);
    assert_eq!(log.lines(), vec!["shutdown"]);
    assert!(std::fs::read_to_string(file).unwrap().contains("srv"));
}

#[tokio::test]
async fn the_disconnect_notice_counts_what_features_cancelled() {
    let (mut t, _log) = engine_with_recorder();
    let (session, _) = t.add_session("srv");
    t.engine.disconnect(session);
    let counted = i18n::plural("connection.transfers_cancelled", 2);
    assert!(t.drain().iter().any(|event| matches!(event, Event::Notice { message, .. } if *message == counted)));
}

#[tokio::test]
async fn a_feature_takes_over_the_panic_of_its_own_task() {
    let (mut t, log) = engine_with_recorder();
    t.engine.handle_command(Command::Feature(say("panic")));
    let panicked = t.internal.recv().await.unwrap();
    t.engine.handle_internal(panicked);
    assert!(log.lines().contains(&"panicked own Test".to_string()));
    assert_eq!(t.first_notice(), None);
}

#[tokio::test]
async fn a_panic_no_feature_takes_over_is_still_announced() {
    let (mut t, log) = engine_with_recorder();
    t.engine.handle_internal(Internal::TaskPanicked {
        name: "other",
        scope: Scope::Background,
        message: "scripted".to_string(),
    });
    assert!(log.lines().contains(&"panicked other Background".to_string()));
    let failed = i18n::text_with("engine.task_failed", &[("name", "other")]);
    assert_eq!(t.first_notice(), Some((Severity::Error, failed)));
}

#[tokio::test]
async fn a_lost_link_and_a_disconnect_stop_the_server_tools() {
    let mut t = test_engine();
    let session = t.add_exec_session("web", FakeExec::new());
    let other = t.add_exec_session("db", FakeExec::new());
    for session in [session, other] {
        t.engine.handle_command(Command::StartPorts { session });
        t.engine.handle_command(Command::StartServices { session });
        t.engine.handle_command(Command::StartMonitor { session });
        t.engine.handle_command(Command::StartContainers { session });
    }
    t.settle().await;
    let answers = |events: &[Event]| {
        events
            .iter()
            .filter(|event| {
                matches!(
                    event,
                    Event::Ports { .. } | Event::Services { .. } | Event::Monitor { .. } | Event::Containers { .. }
                )
            })
            .count()
    };
    assert_eq!(answers(&t.drain()), 8);

    t.engine.session_health_changed(session, false);
    t.engine.disconnect(other);
    for session in [session, other] {
        t.engine.handle_command(Command::RefreshPorts { session });
        t.engine.handle_command(Command::RefreshServices { session });
        t.engine.handle_command(Command::RefreshMonitor { session, pair: false });
        t.engine.handle_command(Command::RefreshContainers { session });
    }
    t.settle().await;

    assert_eq!(answers(&t.drain()), 0);
}
