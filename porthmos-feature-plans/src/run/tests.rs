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
use crate::{Blueprint, Unhealthy, cluster};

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
    /// The connected servers, in the order of their session ids.
    servers: Vec<String>,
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
        self.servers.iter().position(|known| known == name).map(|at| at as SessionId + 1)
    }
    fn session(&self, id: SessionId) -> Option<Session> {
        Some(Session { connection: self.servers[id as usize - 1].clone(), container: false, open: None })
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
            servers: SERVERS.map(String::from).into(),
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
        self.send(PlanCommand::Check { run: 1, parts: vec![part], wave: None, pause: false });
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
    run.send(PlanCommand::Check { run: 1, parts: parts.clone(), wave: None, pause: false });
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

const HOSTS: usize = 100;

/// A hundred hosts that rolls out `TWO_STEPS`; `broken` fails its second action until it is mended.
struct Fleet {
    run: Run,
    log: Log,
    broken: Arc<Mutex<Option<String>>>,
    sick: Sick,
}

/// What goes wrong on a host once it was changed: (host, command, exit status, output).
type Sick = Arc<Mutex<Vec<(String, String, u32, String)>>>;

impl Fleet {
    fn new(broken: Option<&str>) -> Self {
        let names: Vec<String> = (0..HOSTS).map(|at| format!("host{at}")).collect();
        let log: Log = Arc::default();
        let broken = Arc::new(Mutex::new(broken.map(String::from)));
        let sick: Sick = Arc::default();
        let host = |name: String| -> Arc<dyn Exec> {
            let (log, broken, done) = (log.clone(), broken.clone(), Mutex::new([false; 2]));
            let sick = sick.clone();
            let exec = FakeExec::new();
            exec.respond_with(move |command| {
                let Invocation::Shell(line) = &command.invocation else { return debian() };
                log.lock().unwrap().push((name.clone(), line.clone(), Vec::new()));
                let mut done = done.lock().unwrap();
                let changed = done.contains(&true);
                let ill = sick.lock().unwrap().iter().find(|ill| ill.0 == name && ill.1 == *line).cloned();
                if let Some((_, _, status, output)) = ill.filter(|_| changed) {
                    return answer(status, &output);
                }
                let Some((verb, step)) = line.split_once('-') else { return answer(0, "") };
                let at = usize::from(step == "two");
                match verb {
                    "check" => return answer(u32::from(!done[at]), ""),
                    "do" if at == 1 && broken.lock().unwrap().as_ref() == Some(&name) => return answer(1, ""),
                    "do" => done[at] = true,
                    "undo" => done[at] = false,
                    _ => {}
                }
                answer(0, "")
            });
            Arc::new(Plain(exec))
        };
        let mut run = Run::new(FakeExec::new());
        run.engine.others =
            names.iter().enumerate().map(|(at, name)| (at as SessionId + 1, host(name.clone()))).collect();
        run.engine.servers = names;
        Self { run, log, broken, sick }
    }

    fn parts(&self) -> Vec<Part> {
        let blueprint = Box::new(Blueprint::parse(TWO_STEPS).unwrap());
        let part = |name: &String| Part { connection: name.clone(), blueprint: blueprint.clone(), takes_token: false };
        self.run.engine.servers.iter().map(part).collect()
    }

    async fn check(&mut self) -> PlanState {
        let parts = self.parts();
        self.run.send(PlanCommand::Check { run: 1, parts, wave: Some(10), pause: false });
        self.run.settle().await
    }

    /// The hosts that got `line`.
    fn got(&self, line: &str) -> usize {
        self.log.lock().unwrap().iter().filter(|call| call.1 == line).count()
    }

    fn audited(&self, action: &str, ok: bool) -> usize {
        self.run.engine.audit.lock().unwrap().iter().filter(|entry| entry.0 == action && entry.1 == ok).count()
    }
}

#[tokio::test]
async fn a_rollout_takes_waves_of_ten_and_stops_after_the_wave_that_failed() {
    let mut fleet = Fleet::new(Some("host23"));
    assert_eq!(fleet.check().await.phase, Phase::Planned);
    assert_eq!((fleet.got("do-one"), fleet.audited("plan.approve", true)), (0, 0));

    fleet.run.send(PlanCommand::Apply { run: 1 });
    let state = fleet.run.settle().await;
    assert_eq!(state.phase, Phase::Failed);
    assert_eq!(state.problem.as_ref().unwrap().step, Some(23 * 2 + 1));
    // The wave of the failure ran to its end; nothing of the seven later ones was touched.
    assert_eq!((fleet.got("do-one"), fleet.got("do-two")), (30, 30));
    assert!(state.steps[60..].iter().all(|step| *step == StepState::Waiting));
    assert_eq!(state.steps[58], StepState::Changed, "host29, beside the failed one, is done");
    assert_eq!((fleet.audited("plan.approve", true), fleet.audited("plan.apply", true)), (30, 29));
    assert_eq!(fleet.audited("plan.apply", false), 1);

    // The retry runs the same approved servers from the first wave and changes only what is missing.
    *fleet.broken.lock().unwrap() = None;
    fleet.run.send(PlanCommand::Apply { run: 1 });
    let state = fleet.run.settle().await;
    assert_eq!(state.phase, Phase::Done, "{:?}", state.problem);
    assert_eq!(state.steps, vec![StepState::Changed; HOSTS * 2]);
    assert_eq!((fleet.got("do-one"), fleet.got("do-two")), (HOSTS, HOSTS + 1));
}

#[tokio::test]
async fn a_failed_undo_of_a_rollout_keeps_the_servers_it_never_reached() {
    let mut fleet = Fleet::new(Some("host95"));
    fleet.check().await;
    fleet.run.send(PlanCommand::Apply { run: 1 });
    assert_eq!(fleet.run.settle().await.phase, Phase::Failed);
    // A retry leaves a second report for each server, which must not hide what the first one changed.
    *fleet.broken.lock().unwrap() = None;
    fleet.run.send(PlanCommand::Apply { run: 1 });
    assert_eq!(fleet.run.settle().await.phase, Phase::Done);
    let fail = FakeExec::new();
    fail.respond_with(|_| answer(1, ""));
    let host50 = fleet.run.engine.others.insert(51, Arc::new(Plain(fail.clone()))).unwrap();
    // The undo runs on the sessions the plan was made on, so the failure is set up before a new check.
    fleet.run.send(PlanCommand::Check { run: 1, parts: fleet.parts(), wave: Some(10), pause: false });
    fleet.run.settle().await;
    fleet.run.send(PlanCommand::Revert { run: 1 });
    let state = fleet.run.settle().await;
    assert_eq!(state.phase, Phase::Failed);
    assert!(state.can_undo);
    // Hosts 99 down to 51 are undone, host50 failed, the rest are still to do.
    assert_eq!((fleet.got("undo-one"), fleet.audited("plan.revert", true)), (49, 49));
    assert_eq!(fleet.audited("plan.revert", false), 51);

    fleet.run.engine.others.insert(51, host50);
    fleet.run.send(PlanCommand::Check { run: 1, parts: fleet.parts(), wave: Some(10), pause: false });
    fleet.run.settle().await;
    fleet.run.send(PlanCommand::Revert { run: 1 });
    assert_eq!(fleet.run.settle().await.phase, Phase::Reverted);
    assert_eq!(fleet.got("undo-one"), 99, "host50 was left as its failed undo had it");
}

#[tokio::test]
async fn a_stop_keeps_the_next_wave_from_starting() {
    let mut fleet = Fleet::new(None);
    fleet.check().await;
    fleet.run.send(PlanCommand::Apply { run: 1 });
    // Let the first wave end before the feature hears of it, and stop between the two.
    while fleet.got("do-two") < 10 {
        tokio::task::yield_now().await;
    }
    fleet.run.send(PlanCommand::Stop { run: 1 });
    let state = fleet.run.settle().await;
    assert_eq!(state.phase, Phase::Failed);
    let problem = state.problem.unwrap();
    assert!(problem.stopped() && problem.step.is_none() && state.can_apply);
    assert_eq!(fleet.got("do-one"), 10);
    assert!(state.steps[20..].iter().all(|step| *step == StepState::Waiting));
}

#[tokio::test]
async fn a_rollout_with_a_server_missing_runs_nothing_and_names_it() {
    let mut fleet = Fleet::new(None);
    let blueprint = Box::new(Blueprint::parse(TWO_STEPS).unwrap());
    let part = |name: &str| Part { connection: name.into(), blueprint: blueprint.clone(), takes_token: false };
    let parts = vec![part("host0"), part("gone")];
    fleet.run.send(PlanCommand::Check { run: 1, parts, wave: Some(10), pause: false });
    let state = fleet.run.settle().await;
    let problem = state.problem.unwrap();
    assert!(problem.text.contains("gone"), "{}", problem.text);
    assert!(fleet.log.lock().unwrap().is_empty());
}

impl Fleet {
    fn sicken(&self, host: &str, line: &str, status: u32, output: &str) {
        self.sick.lock().unwrap().push((host.into(), line.into(), status, output.into()));
    }

    async fn apply(&mut self) -> PlanState {
        self.run.send(PlanCommand::Apply { run: 1 });
        self.run.settle().await
    }

    /// Settles a paused rollout, whose phase counts as busy.
    async fn until_paused(&mut self) -> PlanState {
        while self.run.state.as_ref().is_some_and(|state| state.phase != Phase::Paused && state.phase.busy()) {
            let envelope = self.run.internal.recv().await.unwrap();
            self.run.feature.handle_command(&Context::new(&self.run.engine), envelope);
            while let Ok(event) = self.run.events.try_recv() {
                self.run.state = event.payload::<PlanState>().cloned().or(self.run.state.take());
            }
        }
        self.run.state.clone().unwrap()
    }
}

#[tokio::test]
async fn a_newly_failed_unit_stops_the_later_waves_and_a_retry_does_not_forget_it() {
    let mut fleet = Fleet::new(None);
    // Only once the host was changed: before that it has nothing failed.
    fleet.sicken("host13", crate::FAILED_UNITS, 0, "app.service loaded failed failed The \u{1b}[31mApp\n");
    fleet.check().await;
    let state = fleet.apply().await;
    assert_eq!((state.phase, state.ran), (Phase::Failed, 20));
    assert_eq!(state.problem.as_ref().unwrap().code, crate::UNHEALTHY);
    assert_eq!(state.unhealthy, [(13, Unhealthy::Units(vec!["app.service".into()]))]);
    assert_eq!((fleet.got("do-one"), fleet.got("undo-one")), (20, 0));
    assert_eq!(fleet.audited("plan.health", false), 1);

    let state = fleet.apply().await;
    assert_eq!((state.phase, state.ran), (Phase::Failed, 20), "the unit failed since before the first run");
    assert_eq!(fleet.got("do-one"), 20);
}

#[tokio::test]
async fn units_that_had_failed_before_do_not_stop_a_rollout() {
    let mut fleet = Fleet::new(None);
    let old = Arc::new(Mutex::new(0));
    let seen = old.clone();
    let exec = FakeExec::new();
    let done = Mutex::new([false; 2]);
    exec.respond_with(move |command| {
        let Invocation::Shell(line) = &command.invocation else { return debian() };
        if line == crate::FAILED_UNITS {
            *seen.lock().unwrap() += 1;
            return answer(0, "old.service loaded failed failed Old\n");
        }
        let mut done = done.lock().unwrap();
        match line.split_once('-') {
            Some(("check", step)) => return answer(u32::from(!done[usize::from(step == "two")]), ""),
            Some(("do", step)) => done[usize::from(step == "two")] = true,
            _ => {}
        }
        answer(0, "")
    });
    fleet.run.engine.others.insert(1, Arc::new(Plain(exec)));
    fleet.check().await;
    let state = fleet.apply().await;
    assert_eq!((state.phase, state.ran), (Phase::Done, HOSTS), "{:?}", state.unhealthy);
    assert_eq!(*old.lock().unwrap(), 2, "once before the change and once after");
    assert_eq!(fleet.got("verify-two"), (HOSTS - 1) * 2, "every other host, the last wave too, is verified twice");
}

#[tokio::test]
async fn a_wave_that_stops_passing_stops_the_rollout() {
    let cases = [("verify-two", Unhealthy::Verify(1)), (crate::FAILED_UNITS, Unhealthy::UnitsUnread)];
    for (line, why) in cases {
        let mut fleet = Fleet::new(None);
        fleet.check().await;
        // The apply verifies each step once; only a later answer may differ, so break it after the wave.
        fleet.run.send(PlanCommand::Apply { run: 1 });
        while fleet.got("do-two") < 10 {
            tokio::task::yield_now().await;
        }
        fleet.sicken("host3", line, 1, "");
        let state = fleet.run.settle().await;
        assert_eq!((state.phase, state.unhealthy.as_slice()), (Phase::Failed, &[(3, why)][..]), "{line}");
        assert_eq!(fleet.got("do-one"), 10);
    }
}

#[tokio::test]
async fn a_paused_rollout_waits_for_each_wave_and_checks_again_before_the_next() {
    let mut fleet = Fleet::new(None);
    let parts = fleet.parts();
    fleet.run.send(PlanCommand::Check { run: 1, parts, wave: Some(10), pause: true });
    fleet.run.settle().await;
    fleet.run.send(PlanCommand::Apply { run: 1 });
    let state = fleet.until_paused().await;
    assert_eq!((state.phase, state.ran, fleet.got("do-one")), (Phase::Paused, 10, 10));
    fleet.run.send(PlanCommand::Continue { run: 7 });
    fleet.run.send(PlanCommand::Continue { run: 1 });
    let state = fleet.until_paused().await;
    assert_eq!((state.phase, state.ran, fleet.got("do-one")), (Phase::Paused, 20, 20));
    // The server goes bad while the person waits.
    fleet.sicken("host15", "verify-one", 1, "");
    fleet.run.send(PlanCommand::Continue { run: 1 });
    let state = fleet.until_paused().await;
    assert_eq!((state.phase, state.unhealthy.as_slice()), (Phase::Failed, &[(15, Unhealthy::Verify(0))][..]));
    assert_eq!(fleet.got("do-one"), 20);
}

#[tokio::test]
async fn stopping_a_paused_rollout_ends_it_without_another_command() {
    let mut fleet = Fleet::new(None);
    let parts = fleet.parts();
    fleet.run.send(PlanCommand::Check { run: 1, parts, wave: Some(10), pause: true });
    fleet.run.settle().await;
    fleet.run.send(PlanCommand::Apply { run: 1 });
    fleet.until_paused().await;
    let before = fleet.log.lock().unwrap().len();
    fleet.run.send(PlanCommand::Stop { run: 1 });
    let state = fleet.run.state.clone().unwrap();
    assert_eq!(state.phase, Phase::Failed);
    assert!(state.problem.unwrap().stopped() && state.can_undo);
    fleet.run.send(PlanCommand::Continue { run: 1 });
    assert_eq!(fleet.log.lock().unwrap().len(), before);
}

#[tokio::test]
async fn the_last_wave_is_checked_too_and_a_healthy_rollout_writes_no_health_entry() {
    let mut fleet = Fleet::new(None);
    fleet.check().await;
    let state = fleet.apply().await;
    assert_eq!((state.phase, state.ran), (Phase::Done, HOSTS));
    assert_eq!((fleet.got(crate::FAILED_UNITS), fleet.audited("plan.health", false)), (HOSTS * 2, 0));

    let mut fleet = Fleet::new(None);
    fleet.sicken("host95", crate::FAILED_UNITS, 0, "app.service loaded failed failed App\n");
    fleet.check().await;
    let state = fleet.apply().await;
    assert_eq!((state.phase, state.ran), (Phase::Failed, HOSTS));
    assert_eq!(state.problem.as_ref().unwrap().code, crate::UNHEALTHY);
    assert_eq!(state.unhealthy, [(95, Unhealthy::Units(vec!["app.service".into()]))]);
    assert_eq!(fleet.audited("plan.health", false), 1);
    assert!(state.can_apply && state.can_undo);
}
