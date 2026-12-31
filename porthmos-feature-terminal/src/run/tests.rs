use std::{
    any::{Any, TypeId},
    collections::HashMap,
    sync::Arc,
    time::Duration,
};

use porthmos_core::{Container, ContainerState, ListedContainers, Message, Severity};
use porthmos_kernel::{Context, Envelope, Feature, Outbox, Services, SessionId, tasks::Tasks};
use porthmos_monitor::{ContainerRef, Privilege};
use porthmos_vfs::{FileSystem, ShellSize, testing::FakeFs};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
};

use crate::{ID, TerminalCommand, TerminalFeature, TerminalReply};

const SIZE: ShellSize = ShellSize { columns: 80, rows: 24 };

struct Host {
    tasks: Tasks,
    events: UnboundedSender<Envelope>,
    internal: UnboundedSender<Envelope>,
    sessions: HashMap<SessionId, (Arc<dyn FileSystem>, Option<ListedContainers>)>,
}

impl Services for Host {
    fn report(&self, _severity: Severity, message: Message) {
        panic!("unexpected report: {message}");
    }

    fn info(&self, message: Message) {
        panic!("unexpected notice: {message}");
    }

    fn announce(&self, _: Severity, _: Message) {}
    fn location_changed(&self, _: porthmos_kernel::Location) {}
    fn trail(&self, _: SessionId) -> porthmos_kernel::Trail {
        Box::new(|_, _, _| {})
    }
    fn record_history(&self, _: Box<dyn Any + Send>) {}
    fn emit(&self, event: Envelope) {
        let _ = self.events.send(event);
    }

    fn outbox(&self) -> Outbox {
        let internal = self.internal.clone();
        Arc::new(move |envelope| {
            let _ = internal.send(envelope);
        })
    }

    fn tasks(&self) -> &Tasks {
        &self.tasks
    }

    fn session_for(&self, _connection: &str) -> Option<SessionId> {
        None
    }

    fn usable_session_for(&self, _: &str) -> Option<SessionId> {
        None
    }

    fn session(&self, _: SessionId) -> Option<porthmos_kernel::Session> {
        None
    }

    fn reserve_session(&self, _: &str) -> SessionId {
        0
    }

    fn capability(&self, session: SessionId, wanted: TypeId) -> Option<Box<dyn Any + Send>> {
        let (fs, containers) = self.sessions.get(&session)?;
        if wanted == TypeId::of::<Arc<dyn FileSystem>>() {
            return Some(Box::new(fs.clone()));
        }
        if wanted == TypeId::of::<ListedContainers>() {
            return containers.clone().map(|listed| Box::new(listed) as Box<dyn Any + Send>);
        }
        None
    }
}

struct Engine {
    host: Host,
    events: UnboundedReceiver<Envelope>,
    internal: UnboundedReceiver<Envelope>,
}

impl Engine {
    fn new() -> Self {
        let (events_tx, events) = unbounded_channel();
        let (internal_tx, internal) = unbounded_channel();
        let tasks = Tasks::new(|name, scope, message| panic!("task {name} of {scope:?} panicked: {message}"));
        let host = Host { tasks, events: events_tx, internal: internal_tx, sessions: HashMap::new() };
        Self { host, events, internal }
    }

    fn add_session_with(&mut self, fs: Arc<dyn FileSystem>) -> SessionId {
        let id = self.host.sessions.len() as SessionId + 1;
        self.host.sessions.insert(id, (fs, None));
        id
    }

    fn listed_session(&mut self, fs: Arc<FakeFs>, privilege: Privilege) -> SessionId {
        let id = self.add_session_with(fs);
        let container = |id: &str, name: &str, state| Container {
            id: ContainerRef::new(id).unwrap(),
            name: name.to_string(),
            state,
            image: String::new(),
            status: String::new(),
            ports: String::new(),
            project: None,
        };
        let listed =
            vec![container("aaa", "web", ContainerState::Running), container("bbb", "job", ContainerState::Exited)];
        self.host.sessions.get_mut(&id).unwrap().1 = Some((listed, privilege));
        id
    }

    fn handle(&mut self, command: TerminalCommand) {
        TerminalFeature.handle_command(&Context::new(&self.host), Envelope::new(ID, command));
    }

    async fn next_reply(&mut self) -> TerminalReply {
        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                tokio::select! {
                    Some(event) = self.events.recv() => return event.take::<TerminalReply>().unwrap(),
                    Some(done) = self.internal.recv() => {
                        TerminalFeature.handle_command(&Context::new(&self.host), done)
                    }
                }
            }
        })
        .await
        .expect("a reply within two seconds")
    }
}

fn container_shell(t: &mut Engine, id: u64, session: u64, container: &str) {
    let container = ContainerRef::new(container).unwrap();
    t.handle(TerminalCommand::OpenContainerShell { id, session, container, size: SIZE });
}

#[tokio::test]
async fn opening_a_terminal_answers_with_the_stream() {
    let mut t = Engine::new();
    let session = t.add_session_with(Arc::new(FakeFs::new().with_shell()));

    t.handle(TerminalCommand::Open { id: 5, session, size: SIZE });

    let TerminalReply::Opened { id, session: opened, stream } = t.next_reply().await else {
        panic!("expected the terminal to open");
    };
    assert_eq!((id, opened), (5, session));
    let mut stream = stream.take().expect("the first take gets the stream");
    stream.writer.write_all(b"hi").await.unwrap();
    let mut received = [0u8; 2];
    stream.reader.read_exact(&mut received).await.unwrap();
    assert_eq!(&received, b"hi");
}

#[tokio::test]
async fn opening_a_terminal_on_a_filesystem_without_shells_fails() {
    let mut t = Engine::new();
    let session = t.add_session_with(Arc::new(FakeFs::new()));

    t.handle(TerminalCommand::Open { id: 6, session, size: SIZE });

    let TerminalReply::OpenFailed { id, message } = t.next_reply().await else {
        panic!("expected a failure");
    };
    assert_eq!(id, 6);
    assert!(!message.to_string().is_empty());
}

#[tokio::test]
async fn opening_a_terminal_on_a_missing_session_fails() {
    let mut t = Engine::new();

    t.handle(TerminalCommand::Open { id: 7, session: 99, size: SIZE });

    assert!(matches!(t.next_reply().await, TerminalReply::OpenFailed { id: 7, .. }));
}

#[tokio::test]
async fn a_container_shell_runs_docker_exec_in_a_terminal() {
    for (privilege, wanted) in
        [(Privilege::Direct, "docker exec -it aaa sh"), (Privilege::Sudo, "sudo docker exec -it aaa sh")]
    {
        let mut t = Engine::new();
        let fs = Arc::new(FakeFs::new().with_shell());
        let session = t.listed_session(fs.clone(), privilege);

        container_shell(&mut t, 8, session, "aaa");

        let TerminalReply::Opened { id, session: opened, stream } = t.next_reply().await else {
            panic!("expected the shell to open");
        };
        assert_eq!((id, opened), (8, session));
        assert!(stream.take().is_some());
        assert_eq!(fs.shell_commands(), [wanted]);
    }
}

#[tokio::test]
async fn a_shell_is_refused_for_an_unlisted_or_stopped_container() {
    let mut t = Engine::new();
    let fs = Arc::new(FakeFs::new().with_shell());
    let session = t.listed_session(fs.clone(), Privilege::Direct);

    for (id, container, wanted) in [(1, "zzz", "no longer"), (2, "bbb", "job")] {
        container_shell(&mut t, id, session, container);
        let TerminalReply::OpenFailed { id: failed, message } = t.next_reply().await else {
            panic!("expected a refusal");
        };
        assert_eq!(failed, id);
        assert!(message.to_string().contains(wanted), "{message}");
    }
    container_shell(&mut t, 3, 99, "aaa");
    assert!(matches!(t.next_reply().await, TerminalReply::OpenFailed { id: 3, .. }));
    assert!(fs.shell_commands().is_empty());
}

#[tokio::test]
async fn a_container_shell_on_a_connection_without_terminals_says_so() {
    let mut t = Engine::new();
    let fs = Arc::new(FakeFs::new());
    let session = t.listed_session(fs, Privilege::Direct);

    container_shell(&mut t, 4, session, "aaa");

    let TerminalReply::OpenFailed { id, message } = t.next_reply().await else {
        panic!("expected a failure");
    };
    assert_eq!(id, 4);
    assert!(message.to_string().contains("terminal"), "{message}");
}
