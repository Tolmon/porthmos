use std::{
    any::{Any, TypeId},
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex},
};

use porthmos_core::Message;
use porthmos_exec::{Call, Command, CommandOutput, FakeExec, Invocation, ScriptedStream, StreamEnd};
use porthmos_kernel::{Services, Session, tasks::Tasks};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use super::*;
use crate::{Blueprint, cluster};

const SERVERS: [&str; 3] = ["web", "db", "cache"];

const TWO_STEPS: &str = r#"
format = 1
name = "two"
version = 1

[[steps]]
id = "one"
title = "First"
check = "check-one"
action = "do-one"
verify = "verify-one"
reverse = "undo-one"

[[steps]]
id = "two"
title = "Second"
root = true
check = "check-two"
action = "do-two"
verify = "verify-two"
reverse = false
"#;

/// `FakeExec` without streaming, so that one queue of answers serves every command.
struct Plain(Arc<FakeExec>);

#[porthmos_vfs::async_trait]
impl Exec for Plain {
    async fn run_with_input(&self, command: &Command, input: &[u8]) -> Result<CommandOutput, Error> {
        self.0.run_with_input(command, input).await
    }
}

/// The engine as this feature sees it: one session that runs commands on `exec`.
struct Engine {
    tasks: Tasks,
    events: UnboundedSender<Envelope>,
    internal: UnboundedSender<Envelope>,
    exec: Arc<dyn Exec>,
    /// Sessions with a server of their own; the rest use `exec`.
    others: HashMap<SessionId, Arc<dyn Exec>>,
    audit: Arc<Mutex<Vec<(String, bool, String)>>>,
}

impl Services for Engine {
    fn report(&self, _: porthmos_kernel::Severity, _: Message) {}
    fn info(&self, _: Message) {}
    fn announce(&self, _: porthmos_kernel::Severity, _: Message) {}
    fn location_changed(&self, _: porthmos_kernel::Location) {}
    fn trail(&self, _: SessionId) -> Trail {
        let audit = self.audit.clone();
        Box::new(move |action, ok, summary| audit.lock().unwrap().push((action.into(), ok, summary.into())))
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
        Some(1)
    }
    fn usable_session_for(&self, name: &str) -> Option<SessionId> {
        SERVERS.iter().position(|known| *known == name).map(|at| at as SessionId + 1)
    }
    fn session(&self, id: SessionId) -> Option<Session> {
        Some(Session { connection: SERVERS[id as usize - 1].into(), container: false, open: None })
    }
    fn reserve_session(&self, _: &str) -> SessionId {
        0
    }
    fn capability(&self, id: SessionId, wanted: TypeId) -> Option<Box<dyn Any + Send>> {
        let exec = self.others.get(&id).unwrap_or(&self.exec).clone();
        (wanted == TypeId::of::<Arc<dyn Exec>>()).then(|| Box::new(exec) as Box<dyn Any + Send>)
    }
}

struct Run {
    engine: Engine,
    events: UnboundedReceiver<Envelope>,
    internal: UnboundedReceiver<Envelope>,
    feature: PlansFeature,
    state: Option<PlanState>,
}

impl Run {
    fn new(exec: Arc<dyn Exec>) -> Self {
        let (events_in, events) = unbounded_channel();
        let (internal_in, internal) = unbounded_channel();
        let tasks = Tasks::new(|name, _, message| panic!("{name} panicked: {message}"));
        let engine = Engine {
            tasks,
            events: events_in,
            internal: internal_in,
            exec,
            others: HashMap::new(),
            audit: Arc::default(),
        };
        Self { engine, events, internal, feature: PlansFeature::default(), state: None }
    }

    fn send(&mut self, command: PlanCommand) {
        self.feature.handle_command(&Context::new(&self.engine), Envelope::new(ID, command));
        while let Ok(event) = self.events.try_recv() {
            self.state = event.payload::<PlanState>().cloned().or(self.state.take());
        }
    }

    /// Delivers the feature's own messages until the running task has ended.
    async fn settle(&mut self) -> PlanState {
        while self.state.as_ref().is_some_and(|state| state.phase.busy()) {
            let envelope = self.internal.recv().await.unwrap();
            self.feature.handle_command(&Context::new(&self.engine), envelope);
            while let Ok(event) = self.events.try_recv() {
                self.state = event.payload::<PlanState>().cloned().or(self.state.take());
            }
        }
        self.state.clone().unwrap()
    }

    async fn check(&mut self, connection: &str) -> PlanState {
        let blueprint = Box::new(Blueprint::parse(TWO_STEPS).unwrap());
        let part = Part { connection: connection.into(), blueprint, takes_token: false };
        self.send(PlanCommand::Check { run: 1, parts: vec![part] });
        self.settle().await
    }
}

fn answer(status: u32, stdout: &str) -> Result<CommandOutput, Error> {
    Ok(CommandOutput { stdout: stdout.into(), stderr: Vec::new(), status: Some(status) })
}

/// A server that gives one answer to each command, in the order they were pushed, and records the commands.
#[derive(Clone, Default)]
struct Answers(Arc<Mutex<VecDeque<Result<CommandOutput, Error>>>>);

impl Answers {
    fn push(&self, reply: Result<CommandOutput, Error>) {
        self.0.lock().unwrap().push_back(reply);
    }

    fn server(&self) -> Arc<FakeExec> {
        let (exec, answers) = (FakeExec::new(), self.clone());
        exec.respond_with(move |_| answers.0.lock().unwrap().pop_front().expect("one answer per command"));
        exec
    }
}

fn debian() -> Result<CommandOutput, Error> {
    answer(0, "ID=debian\n")
}

fn lines(calls: &[Call]) -> Vec<String> {
    calls
        .iter()
        .filter_map(|call| match &call.command.invocation {
            Invocation::Shell(line) => Some(line.clone()),
            Invocation::Program { .. } => None,
        })
        .collect()
}

#[tokio::test]
async fn only_an_approved_plan_changes_anything_and_a_failure_says_what_changed() {
    let answers = Answers::default();
    let exec = answers.server();
    // Plan: both needed. Apply: step one passes through, step two's action fails.
    for reply in [debian(), answer(1, ""), answer(1, "")] {
        answers.push(reply);
    }
    let mut run = Run::new(Arc::new(Plain(exec.clone())));
    run.send(PlanCommand::Apply { run: 1 });
    assert!(exec.calls().is_empty(), "nothing runs before the checks are approved");
    let state = run.check("web").await;
    assert_eq!((state.phase, state.needed.as_slice()), (Phase::Planned, &[true, true][..]));
    assert_eq!(lines(&exec.calls()), ["check-one", "check-two"]);
    run.send(PlanCommand::Apply { run: 7 });
    assert_eq!(exec.calls().len(), 3, "another plan's approval runs nothing");

    for reply in [
        answer(1, ""),
        answer(0, "installed password=hunter2\n"),
        answer(0, ""),
        answer(0, ""),
        answer(1, ""),
        answer(100, ""),
    ] {
        answers.push(reply);
    }
    run.send(PlanCommand::Apply { run: 1 });
    let state = run.settle().await;
    assert_eq!(state.phase, Phase::Failed);
    assert_eq!(state.steps, [StepState::Changed, StepState::Failed]);
    assert_eq!(state.problem.as_ref().unwrap().step, Some(1));
    assert!(state.output[0].contains("$ do-one") && state.output[0].contains("installed"), "{}", state.output[0]);
    assert!(!state.output[0].contains("hunter2"));
    assert!(state.output[1].contains("# do-two") && state.output[1].contains("[exit 100]"), "{}", state.output[1]);

    // A retry finds step one in place and must still count it as changed.
    for reply in [answer(0, ""), answer(1, ""), answer(100, "")] {
        answers.push(reply);
    }
    run.send(PlanCommand::Apply { run: 1 });
    let state = run.settle().await;
    assert_eq!(state.steps, [StepState::Changed, StepState::Failed]);
    assert!(state.can_apply && state.can_undo);

    // So must a new check of the same plan, after which it can still be undone.
    for reply in [debian(), answer(0, ""), answer(1, "")] {
        answers.push(reply);
    }
    let state = run.check("web").await;
    assert_eq!((state.phase, state.needed.as_slice()), (Phase::Planned, &[false, true][..]));
    assert_eq!(state.steps[0], StepState::Changed);

    let before = exec.calls().len();
    answers.push(answer(0, ""));
    answers.push(answer(1, ""));
    run.send(PlanCommand::Revert { run: 1 });
    let state = run.settle().await;
    assert_eq!(state.phase, Phase::Reverted);
    assert_eq!(state.steps[0], StepState::Reverted);
    assert_eq!(lines(&exec.calls()[before..]), ["undo-one", "check-one"]);

    // Every run is approved in the log before its result, all under one plan id, with no output in it.
    let audit = run.engine.audit.lock().unwrap().clone();
    let said: Vec<(&str, bool)> = audit.iter().map(|(action, ok, _)| (action.as_str(), *ok)).collect();
    let approve = ("plan.approve", true);
    assert_eq!(said, [approve, ("plan.apply", false), approve, ("plan.apply", false), approve, ("plan.revert", true)]);
    let summary = &audit[0].2;
    assert!(summary.starts_with("plan=") && summary.ends_with(" version=1 blueprint=two"), "{summary}");
    assert!(audit.iter().all(|entry| entry.2 == *summary), "{audit:?}");
}

#[tokio::test]
async fn a_step_already_in_place_is_left_alone_and_the_rest_is_verified() {
    let answers = Answers::default();
    let exec = answers.server();
    for reply in [debian(), answer(0, ""), answer(1, ""), answer(1, ""), answer(0, ""), answer(0, ""), answer(0, "")] {
        answers.push(reply);
    }
    let mut run = Run::new(Arc::new(Plain(exec.clone())));
    assert_eq!(run.check("web").await.needed, [false, true]);
    run.send(PlanCommand::Apply { run: 1 });
    let state = run.settle().await;
    assert_eq!(state.phase, Phase::Done);
    assert_eq!(state.steps, [StepState::Unchanged, StepState::Changed]);
    assert!(state.output[0].is_empty() && state.output[1].contains("# do-two"));
}

#[tokio::test]
async fn a_server_that_is_not_connected_fails_without_running_anything() {
    let exec = FakeExec::new();
    let mut run = Run::new(Arc::new(Plain(exec.clone())));
    let state = run.check("gone").await;
    assert_eq!((state.phase, state.problem.unwrap().code.as_str()), (Phase::Failed, "plans.not_connected"));
    assert!(exec.calls().is_empty());
}

#[tokio::test]
async fn output_is_shown_as_it_streams_and_stop_holds_the_next_step() {
    let exec = FakeExec::new();
    // The plan is made with `run`, the approved steps are followed as streams.
    exec.respond_with(|command| match command.invocation {
        Invocation::Program { .. } => debian(),
        Invocation::Shell(_) => answer(1, ""),
    });
    let ending = |status| StreamEnd { status: Some(status), ..StreamEnd::default() };
    // Step one: its check fails, the action writes, then verify and check pass (the default stream).
    exec.push_stream(Vec::new(), ending(1));
    // Slow enough that the stop arrives while the action is still running.
    let chunks = vec![b"one\n".to_vec(), b"two\n".to_vec()];
    let delay = Some(std::time::Duration::from_millis(100));
    exec.push_scripted_stream(ScriptedStream { chunks, delay, end: ending(0) });
    let mut run = Run::new(exec.clone());
    assert_eq!(run.check("web").await.phase, Phase::Planned);
    run.send(PlanCommand::Apply { run: 1 });
    // Stop once the first step has begun.
    let started = run.internal.recv().await.unwrap();
    run.feature.handle_command(&Context::new(&run.engine), started);
    run.send(PlanCommand::Stop { run: 1 });
    let state = run.settle().await;
    assert_eq!(state.phase, Phase::Failed);
    assert_eq!(state.steps[0], StepState::Changed);
    assert!(state.output[0].contains("one\ntwo\n"));
    assert!(state.problem.unwrap().stopped());
}

/// Every command the machines of a cluster got: the machine, the line and its input.
type Log = Arc<Mutex<Vec<(String, String, Vec<u8>)>>>;

/// A machine of the cluster test: a step's check passes once its action ran, and fails again after its undo.
fn machine(parts: &[Part], connection: &str, log: &Log) -> Arc<dyn Exec> {
    let steps: Vec<_> = parts
        .iter()
        .filter(|part| part.connection == connection)
        .flat_map(|part| part.blueprint.steps().to_vec())
        .collect();
    let exec = FakeExec::new();
    let (name, log, done) = (connection.to_string(), log.clone(), Mutex::new(vec![false; steps.len()]));
    exec.respond_with_input(move |command, input| {
        let Invocation::Shell(line) = &command.invocation else { return debian() };
        log.lock().unwrap().push((name.clone(), line.clone(), input.to_vec()));
        if line == cluster::READ_TOKEN {
            return answer(0, "K10secret::server:value\n");
        }
        if line == cluster::LIST_NODES {
            return answer(0, "web Ready control-plane 2m v1\ndb Ready <none> 1m v1\ncache Ready <none> 1m v1\n");
        }
        let mut done = done.lock().unwrap();
        for (at, step) in steps.iter().enumerate() {
            if step.check == *line {
                return answer(u32::from(!done[at]), "");
            }
            if step.action == *line {
                done[at] = true;
            }
            if step.reverse.as_ref() == Some(line) {
                done[at] = false;
            }
        }
        answer(0, "")
    });
    Arc::new(Plain(exec))
}

#[tokio::test]
async fn a_cluster_is_one_plan_and_the_token_only_travels_as_input() {
    let parts = cluster::cluster("web", "10.0.0.11", &["db".into(), "cache".into()]).unwrap();
    let log = Arc::new(Mutex::new(Vec::new()));
    let mut run = Run::new(machine(&parts, "web", &log));
    run.engine.others = HashMap::from([(2, machine(&parts, "db", &log)), (3, machine(&parts, "cache", &log))]);
    run.send(PlanCommand::Check { run: 1, parts: parts.clone() });
    let state = run.settle().await;
    assert_eq!(state.phase, Phase::Planned);
    assert!(state.needed.iter().all(|needed| *needed) && state.nodes.is_none());
    let count = state.steps.len();
    assert!(!log.lock().unwrap().iter().any(|(_, line, _)| line == cluster::READ_TOKEN), "checks read no token");

    run.send(PlanCommand::Apply { run: 1 });
    let state = run.settle().await;
    assert_eq!((state.phase, &state.steps), (Phase::Done, &vec![StepState::Changed; count]), "{:?}", state.problem);
    let names: Vec<_> = state.nodes.as_ref().unwrap().iter().map(|node| node.name.as_str()).collect();
    assert_eq!(names, ["web", "db", "cache"]);
    assert!(!state.output.iter().any(|output| output.contains("K10secret")));
    let calls = log.lock().unwrap().clone();
    let fed: Vec<&str> = calls.iter().filter(|call| !call.2.is_empty()).map(|call| call.0.as_str()).collect();
    assert_eq!(fed, ["db", "cache"], "only the two join actions get input");
    assert!(calls.iter().all(|call| !call.1.contains("K10secret")));
    let summary = run.engine.audit.lock().unwrap()[0].2.clone();
    assert!(summary.ends_with(" nodes=web,db,cache blueprint=k3s-cluster"), "{summary}");

    let before = log.lock().unwrap().len();
    run.send(PlanCommand::Revert { run: 1 });
    let state = run.settle().await;
    assert_eq!(state.phase, Phase::Reverted, "{:?}", state.problem);
    let undone: Vec<String> = log.lock().unwrap()[before..].iter().map(|call| call.0.clone()).collect();
    assert_eq!((undone.first().unwrap().as_str(), undone.last().unwrap().as_str()), ("cache", "web"));
}
