use std::any::{Any, TypeId};

use porthmos_core::Message;
use porthmos_kernel::{Outbox, Services, SessionId, tasks::Tasks};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use super::*;

/// The engine as this feature sees it: no sessions, and the two queues in plain sight.
struct Engine {
    tasks: Tasks,
    events: UnboundedSender<Envelope>,
    internal: UnboundedSender<Envelope>,
}

impl Services for Engine {
    fn report(&self, _: Severity, _: Message) {}
    fn info(&self, _: Message) {}
    fn announce(&self, _: Severity, _: Message) {}
    fn location_changed(&self, _: porthmos_kernel::Location) {}
    fn trail(&self, _: SessionId) -> Trail {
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
    fn session_for(&self, _: &str) -> Option<SessionId> {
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
    fn capability(&self, _: SessionId, _: TypeId) -> Option<Box<dyn Any + Send>> {
        None
    }
}

fn last_state(events: &mut UnboundedReceiver<Envelope>) -> CaState {
    let mut state = None;
    while let Ok(event) = events.try_recv() {
        state = event.payload::<CaState>().cloned().or(state);
    }
    state.unwrap()
}

#[tokio::test]
async fn creating_and_issuing_run_as_tasks_and_publish_the_result() {
    let dir = tempfile::tempdir().unwrap();
    let paths = porthmos_core::Paths::in_dir(dir.path());
    let (events_in, mut events) = unbounded_channel();
    let (internal_in, mut internal) = unbounded_channel();
    let tasks = Tasks::new(|name, _, message| panic!("{name} panicked: {message}"));
    let engine = Engine { tasks, events: events_in, internal: internal_in };
    let context = Context::new(&engine);
    let mut feature = CaFeature::new(&paths);
    let passphrase = || porthmos_core::Passphrase::new("correct horse battery".to_string());

    feature.handle_command(&context, Envelope::new(ID, CaCommand::Create { passphrase: passphrase() }));
    assert!(last_state(&mut events).busy);
    feature.handle_command(&context, internal.recv().await.unwrap());
    let state = last_state(&mut events);
    assert!(!state.busy && state.public_key.is_some() && state.problem.is_none());

    let issue = CaCommand::Issue {
        passphrase: passphrase(),
        holder: crate::store::Holder::this_computer(),
        roles: vec!["operator".into()],
        hours: 8,
    };
    feature.handle_command(&context, Envelope::new(ID, issue));
    feature.handle_command(&context, internal.recv().await.unwrap());
    assert_eq!(last_state(&mut events).certificate.unwrap().serial, 1);

    let trust = TrustRequest {
        connection: "gone".into(),
        account: "root".into(),
        users: vec!["anna".into()],
        recovery_key: String::new(),
        passphrase: passphrase(),
    };
    feature.handle_command(&context, Envelope::new(ID, CaCommand::Trust(Box::new(trust))));
    assert!(last_state(&mut events).problem.is_some());

    // No session: the revocation is recorded and the server is listed as not reached.
    let server = crate::store::Server {
        connection: "gone".into(),
        host: "gone.test".into(),
        port: 22,
        account: "root".into(),
        user: "anna".into(),
    };
    Store::new(&paths.config_dir, &paths.state_dir).remember_server(&server).unwrap();
    let revoke = CaCommand::Revoke { passphrase: passphrase(), user: "anna".into(), device: None };
    feature.handle_command(&context, Envelope::new(ID, revoke));
    feature.handle_command(&context, internal.recv().await.unwrap());
    let state = last_state(&mut events);
    assert_eq!((state.revoked, state.servers), (vec!["anna".to_string()], vec!["gone (gone.test)".to_string()]));
    let results = state.revocation.unwrap().servers;
    assert!(matches!(&results[..], [one] if one.problem.is_some()), "{results:?}");
}

#[test]
fn the_test_login_uses_someone_the_server_still_accepts() {
    let server = Server {
        connection: "web".into(),
        host: "web.test".into(),
        port: 22,
        account: "deploy".into(),
        user: "anna".into(),
    };
    let listed = |lines: &[(&str, &str)]| -> Vec<(String, String)> {
        lines.iter().map(|(account, user)| (account.to_string(), format!("porthmos-user:{user}"))).collect()
    };
    let revoked = vec!["anna".to_string()];
    let pick = |lines: &[(&str, &str)]| test_as(&listed(lines), &server, &revoked);
    let pair = |account: &str, user: &str| Some((account.to_string(), user.to_string()));
    assert_eq!(pick(&[("deploy", "anna"), ("deploy", "bob")]), pair("deploy", "bob"));
    assert_eq!(pick(&[("deploy", "anna"), ("root", "bob")]), pair("root", "bob"), "not the revoked one");
    assert_eq!(pick(&[("deploy", "anna")]), pair("deploy", "anna"), "while it is still listed");
    assert_eq!(pick(&[]), None);
}

#[tokio::test]
async fn a_server_that_lists_nobody_is_given_the_serials_and_is_not_counted_as_reached() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(&dir.path().join("config"), &dir.path().join("state"));
    store.create("correct horse battery").unwrap();
    let ca = Arc::new(store.unlock("correct horse battery").unwrap());
    let exec = porthmos_exec::FakeExec::new();
    exec.respond_with(|command| {
        let porthmos_exec::Invocation::Shell(line) = &command.invocation else { unreachable!("{command:?}") };
        let said = if line.contains("for p in") && line.contains("echo trusted") { "trusted\n" } else { "" };
        Ok(porthmos_exec::CommandOutput { status: Some(0), stdout: said.into(), stderr: Vec::new() })
    });
    let revocation = Revoking { store, ca, serials: vec![4, 11], revoked: vec!["bob".into()], whole: None };
    let server = Server {
        connection: "web".into(),
        host: "web.test".into(),
        port: 22,
        account: "deploy".into(),
        user: "bob".into(),
    };
    let target = Target {
        name: "web".into(),
        host: "web.test".into(),
        port: 22,
        username: "admin".into(),
        password: None,
        options: Default::default(),
    };
    let link = Link { exec: exec.clone(), target, trail: Box::new(|_, _, _| {}) };
    let mut result = ServerResult { server: "web".into(), problem: None, done: Vec::new(), unfinished: None };
    revocation.on(&server, link, &mut result).await;

    let sent = exec.calls().into_iter().any(
        |call| matches!(call.command.invocation, porthmos_exec::Invocation::Shell(line) if line.contains("'4' '11'")),
    );
    assert!(sent, "the server's own list must get the serials");
    assert!(result.problem.is_some(), "sshd's list was not changed");
}
