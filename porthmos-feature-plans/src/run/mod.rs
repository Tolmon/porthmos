use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use futures_util::future::join_all;
use porthmos_blueprint::{Checks, Outcome, Plan, Report, apply, plan, revert};
use porthmos_error::Error;
use porthmos_exec::{Command, CommandOutput, Exec, Privilege};
use porthmos_kernel::{Context, Envelope, Feature, FeatureId, Outbox, SessionId, Trail, tasks::Scope};

use crate::{
    ID, Node, Part, Phase, PlanCommand, PlanState, Problem, StepState,
    cluster::{self, LIST_NODES, WithToken},
    health::{self, Baseline, UNHEALTHY, Unhealthy},
    observe::{Direction, Observed, Seen, shown},
};

/// The most output kept for one step; the oldest is dropped.
const KEPT_BYTES: usize = 64 * 1024;
/// The most output kept for a whole plan, shared by its steps: every change sends all of it to the desktop.
const PLAN_BYTES: usize = 4 * 1024 * 1024;
/// The least one step keeps, however many there are.
const LEAST_BYTES: usize = 2 * 1024;

/// What a task hands back to the feature.
pub struct Internal {
    run: u64,
    news: News,
}

enum News {
    Seen(Seen),
    Finished(Result<Done, Error>),
}

enum Done {
    Planned(Vec<Plan>, Option<Vec<Node>>),
    /// The reports of one wave's parts, in order; without a rollout a wave is one part.
    Applied(Vec<Report>, Option<Vec<Node>>, Vec<(usize, Baseline)>),
    /// The health check of the wave that just finished, and whether the person has already allowed the next one.
    Checked(Vec<(usize, Unhealthy)>, bool),
    /// What was undone, each with the part it belongs to.
    Reverted(Vec<(usize, Report)>),
}

/// Stands in for a server that is not connected: it runs nothing.
struct Gone;

#[porthmos_vfs::async_trait]
impl Exec for Gone {
    async fn run_with_input(&self, _: &Command, _: &[u8]) -> Result<CommandOutput, Error> {
        Err(Error::new("plans.not_connected"))
    }
}

/// A connected server: its session, and how commands run on it.
type Server = (SessionId, Arc<dyn Exec>);

/// The one plan on screen.
struct Current {
    parts: Vec<Part>,
    /// The connections the plan was made on, one for each part; approval is for these servers, so nothing else
    /// ever runs it.
    servers: Vec<(SessionId, Arc<dyn Exec>)>,
    /// One for each part, once the checks ran.
    plans: Vec<Plan>,
    /// One report for each part an approved run got to: a retry must not forget what the first one changed.
    applied: Vec<(usize, Report)>,
    /// How many parts make a wave; `None` when the parts depend on each other and run as one plan.
    wave: Option<usize>,
    /// Whether every wave of a rollout waits for the person.
    pause: bool,
    /// The units of each server that had failed before this plan first changed it; a retry keeps them, so that
    /// what the first run broke still counts.
    baselines: Vec<Option<Baseline>>,
    /// The parts of the approved run that have not started, in order.
    queue: VecDeque<(Observed, Plan)>,
    /// Ties the audit entries of this plan, its retries and its undo together.
    id: u128,
    stop: Arc<AtomicBool>,
}

impl Current {
    /// Where each part's steps begin among all the plan's steps.
    fn starts(&self) -> Vec<usize> {
        self.parts
            .iter()
            .scan(0, |next, part| {
                let start = *next;
                *next += part.blueprint.steps().len();
                Some(start)
            })
            .collect()
    }

    /// The step of `part` with `id`, among all the plan's steps: parts may use the same ids.
    fn step(&self, part: usize, id: &str) -> Option<usize> {
        let at = self.parts[part].blueprint.steps().iter().position(|step| step.id == id)?;
        Some(self.starts()[part] + at)
    }

    /// The cluster's server, which lists its nodes; a rollout or a single blueprint has no cluster.
    fn cluster(&self) -> Option<Arc<dyn Exec>> {
        (self.wave.is_none() && self.parts.len() > 1).then(|| self.servers[0].1.clone())
    }

    /// The parts an approved run changed.
    fn changed(&self) -> Vec<usize> {
        let changed = |report: &Report| report.outcomes().any(|(_, outcome)| *outcome == Outcome::Changed);
        let mut parts: Vec<usize> =
            self.applied.iter().filter(|(_, report)| changed(report)).map(|(part, _)| *part).collect();
        parts.sort_unstable();
        parts.dedup();
        parts
    }

    fn exec(&self, part: usize) -> Arc<dyn Exec> {
        let exec = self.servers[part].1.clone();
        if !self.parts[part].takes_token {
            return exec;
        }
        let action = self.parts[part].blueprint.steps()[0].action.clone();
        Arc::new(WithToken { inner: exec, server: self.servers[0].1.clone(), action })
    }
}

/// The server lists the nodes of a cluster; a single blueprint has none to list.
async fn listed(server: Option<Arc<dyn Exec>>) -> Option<Vec<Node>> {
    let command = Command::shell(LIST_NODES).privilege(Privilege::Root);
    let output = server?.run(&command).await.ok().filter(|output| output.status == Some(0));
    Some(output.map(|output| cluster::nodes(&shown(&output.stdout))).unwrap_or_default())
}

#[derive(Default)]
pub struct PlansFeature {
    current: Option<Current>,
    state: Option<PlanState>,
}

fn follow(state: &mut PlanState, seen: Seen) {
    match seen {
        Seen::Started(step) => state.steps[step] = StepState::Running,
        Seen::Unchanged(step) => state.steps[step] = StepState::Unchanged,
        Seen::Changed(step) => {
            let done = if state.phase == Phase::Reverting { StepState::Reverted } else { StepState::Changed };
            state.steps[step] = done;
        }
        Seen::Output(step, text) => {
            let kept = (PLAN_BYTES / state.output.len()).clamp(LEAST_BYTES, KEPT_BYTES);
            let output = &mut state.output[step];
            output.push_str(&text);
            if output.len() > kept {
                let mut cut = output.len() - kept;
                while !output.is_char_boundary(cut) {
                    cut += 1;
                }
                output.drain(..cut);
            }
        }
    }
}

fn problem(step: Option<usize>, error: &Error, said: &str) -> Problem {
    let text = if said.is_empty() { error.to_string() } else { format!("{error}\n{}", shown(said.as_bytes())) };
    Problem { step, code: error.code.to_string(), text }
}

/// Puts what the engine reports over what was seen while it ran.
fn settle(state: &mut PlanState, current: &Current, part: usize, report: &Report, reverting: bool) {
    for (id, outcome) in report.outcomes() {
        let Some(step) = current.step(part, id) else {
            continue;
        };
        match outcome {
            Outcome::Failed(error, output) => {
                state.steps[step] = StepState::Failed;
                // Several servers of a wave can fail: one that may still be running is the one to tell of.
                if !state.problem.as_ref().is_some_and(Problem::unknown_outcome) {
                    state.problem = Some(problem(Some(step), error, output.text()));
                }
            }
            Outcome::Irreversible => state.steps[step] = StepState::Irreversible,
            Outcome::Changed if reverting => state.steps[step] = StepState::Reverted,
            Outcome::Changed => state.steps[step] = StepState::Changed,
            // A retry finds its own earlier changes in place; they are still changes of this plan.
            Outcome::Unchanged if !reverting && state.steps[step] != StepState::Changed => {
                state.steps[step] = StepState::Unchanged;
            }
            Outcome::Unchanged => {}
            // An undo that never got to a step leaves it changed.
            Outcome::NotRun if reverting => {}
            Outcome::NotRun => state.steps[step] = StepState::Waiting,
        }
    }
}

/// A step any approved run changed stays changed, whatever a later run or check says, unless it failed.
fn keep_changes(state: &mut PlanState, current: &Current) {
    for (part, report) in &current.applied {
        for (id, outcome) in report.outcomes() {
            if *outcome == Outcome::Changed
                && let Some(step) = current.step(*part, id)
                && state.steps[step] != StepState::Failed
            {
                state.steps[step] = StepState::Changed;
            }
        }
    }
}

impl PlansFeature {
    fn publish(&self, context: &Context<'_>) {
        if let Some(state) = &self.state {
            let mut state = state.clone();
            state.can_apply = self.current.as_ref().is_some_and(|current| !current.plans.is_empty());
            state.can_undo = self.current.as_ref().is_some_and(|current| !current.applied.is_empty());
            context.emit(ID, state);
        }
    }

    fn phase(&self) -> Option<(u64, Phase)> {
        self.state.as_ref().map(|state| (state.run, state.phase))
    }

    fn set_phase(&mut self, phase: Phase) {
        if let Some(state) = self.state.as_mut() {
            state.phase = phase;
            state.nodes = None;
            state.unhealthy.clear();
            state.problem = None;
        }
    }

    fn check(&mut self, context: &Context<'_>, run: u64, parts: Vec<Part>, wave: Option<usize>, pause: bool) {
        if self.phase().is_some_and(|(_, phase)| phase.busy()) {
            return;
        }
        let Some(connection) = parts.first().map(|part| part.connection.clone()) else {
            return;
        };
        let count = parts.iter().map(|part| part.blueprint.steps().len()).sum();
        let mut state = PlanState {
            run,
            connection,
            phase: Phase::Checking,
            needed: Vec::new(),
            steps: vec![StepState::Waiting; count],
            output: vec![String::new(); count],
            can_apply: false,
            can_undo: false,
            nodes: None,
            ran: 0,
            unhealthy: Vec::new(),
            problem: None,
        };
        let wave = wave.map(|size| size.max(1));
        // All of them or none: a plan is never quietly narrowed to the servers that answer.
        let found: Result<Vec<Server>, &str> = parts
            .iter()
            .map(|part| {
                context
                    .usable_session_for(&part.connection)
                    .filter(|&id| context.session(id).is_some_and(|session| !session.container))
                    .and_then(|id| Some((id, context.capability::<Arc<dyn Exec>>(id)?)))
                    .ok_or(part.connection.as_str())
            })
            .collect();
        // Checking the same plan on the same servers again must not forget what it changed there.
        let (applied, baselines, id) = match self.current.take() {
            Some(before) if before.parts == parts && !before.applied.is_empty() => {
                (before.applied, before.baselines, before.id)
            }
            _ => (Vec::new(), vec![None; parts.len()], new_id()),
        };
        let servers = match found {
            Ok(servers) => servers,
            Err(missing) => {
                let mut error = Error::new("plans.not_connected");
                error.affects = missing.into();
                // Kept so that the changes survive until the server is back.
                self.current = (!applied.is_empty()).then(|| Current {
                    servers: parts.iter().map(|_| (0, Arc::new(Gone) as Arc<dyn Exec>)).collect(),
                    parts,
                    plans: Vec::new(),
                    applied,
                    wave,
                    pause,
                    baselines,
                    queue: VecDeque::new(),
                    id,
                    stop: Arc::default(),
                });
                state.phase = Phase::Failed;
                state.problem = Some(problem(None, &error, ""));
                self.state = Some(state);
                return self.publish(context);
            }
        };
        self.state = Some(state);
        let stop = Arc::new(AtomicBool::new(false));
        let queue = VecDeque::new();
        let current = Current { parts, servers, plans: Vec::new(), applied, wave, pause, baselines, queue, id, stop };
        let checked: Vec<_> = (0..current.parts.len())
            .map(|part| {
                let Part { connection, blueprint, .. } = &current.parts[part];
                (connection.clone(), current.exec(part), blueprint.clone())
            })
            .collect();
        let server = current.cluster();
        self.current = Some(current);
        spawn(context, run, async move {
            let mut plans = Vec::with_capacity(checked.len());
            for checks in checked.chunks(wave.unwrap_or(1)) {
                let planned = join_all(checks.iter().map(|(connection, exec, blueprint)| async move {
                    // The person read every check and pressed the button that runs them.
                    let planned = plan(exec.as_ref(), blueprint, Checks::Approved).await;
                    // There can be several servers: say which one could not be checked.
                    planned.map_err(|mut error| {
                        error.affects = format!("{connection}: {}", error.affects);
                        error
                    })
                }))
                .await;
                for planned in planned {
                    plans.push(planned?);
                }
            }
            let in_place = plans.iter().all(Plan::is_empty);
            let nodes = if in_place { listed(server).await } else { None };
            Ok(Done::Planned(plans, nodes))
        });
        self.publish(context);
    }

    /// The observer of one run over `steps`, sending what it sees as it goes.
    fn observed(
        &self, context: &Context<'_>, run: u64, direction: Direction, part: usize, steps: Vec<usize>,
    ) -> Option<Observed> {
        let current = self.current.as_ref()?;
        let outbox = context.outbox();
        let report = Arc::new(move |seen| send(&outbox, run, News::Seen(seen)));
        current.stop.store(false, Ordering::Relaxed);
        Some(Observed::new(current.exec(part), direction, steps, current.stop.clone(), report))
    }

    /// The approval is in the log before anything changes, so a run that never ends is still listed. The servers
    /// of a rollout each have entries of their own, so `parts` names those this approval is about to reach.
    fn approved(&self, context: &Context<'_>, parts: impl IntoIterator<Item = usize>) {
        let Some(current) = &self.current else {
            return;
        };
        if current.wave.is_none() {
            return audit(&context.trail(current.servers[0].0), "plan.approve", true, current);
        }
        for part in parts {
            audit(&context.trail(current.servers[part].0), "plan.approve", true, current);
        }
    }

    fn apply(&mut self, context: &Context<'_>, run: u64) {
        let ready = matches!(self.phase(), Some((id, Phase::Planned | Phase::Failed)) if id == run);
        let Some(current) = self.current.as_ref().filter(|current| ready && !current.plans.is_empty()) else {
            return;
        };
        let (starts, plans) = (current.starts(), current.plans.clone());
        self.set_phase(Phase::Applying);
        if let Some(state) = self.state.as_mut() {
            state.ran = 0;
        }
        let mut work = VecDeque::with_capacity(plans.len());
        for (part, plan) in plans.into_iter().enumerate() {
            let needed = plan.steps().iter().enumerate().filter(|(_, step)| step.needed);
            let needed = needed.map(|(at, _)| starts[part] + at).collect();
            let Some(observed) = self.observed(context, run, Direction::Apply, part, needed) else {
                return;
            };
            work.push_back((observed, plan));
        }
        if let Some(current) = self.current.as_mut() {
            current.queue = work;
            if current.wave.is_none() {
                self.approved(context, []);
            }
        }
        self.next_wave(context, run, 0);
        self.publish(context);
    }

    /// Starts the next parts of the approved run; `first` is the first of them.
    fn next_wave(&mut self, context: &Context<'_>, run: u64, first: usize) {
        let Some(current) = self.current.as_mut() else {
            return;
        };
        let size = current.wave.unwrap_or(1).min(current.queue.len());
        let work: Vec<_> = current.queue.drain(..size).collect();
        let server = current.cluster().filter(|_| current.queue.is_empty());
        // Every wave of a rollout is checked afterwards, against what had failed before.
        let unknown: Vec<(usize, Arc<dyn Exec>)> = (first..first + size)
            .filter(|_| current.wave.is_some())
            .filter(|&part| current.baselines[part].is_none())
            .map(|part| (part, current.exec(part)))
            .collect();
        if current.wave.is_some() {
            self.approved(context, first..first + size);
        }
        spawn(context, run, async move {
            let read = join_all(unknown.iter().map(|(part, exec)| async move {
                health::failed_units(exec.as_ref()).await.ok().map(|units| (*part, units))
            }));
            let baselines = read.await.into_iter().flatten().collect();
            let reports = join_all(work.iter().map(|(observed, plan)| apply(observed, plan))).await;
            let ok = reports.iter().all(|report| report.failure().is_none());
            let nodes = if ok { listed(server).await } else { None };
            Ok(Done::Applied(reports, nodes, baselines))
        });
    }

    /// Checks the health of the wave that finished last, before the next one or the end.
    fn gate(&mut self, context: &Context<'_>, run: u64, confirmed: bool) {
        let (Some(current), Some(state)) = (self.current.as_ref(), self.state.as_ref()) else {
            return;
        };
        let (Some(size), stop) = (current.wave, current.stop.clone()) else {
            return;
        };
        let wave: Vec<_> = (state.ran.saturating_sub(size)..state.ran)
            .map(|part| {
                let blueprint = current.parts[part].blueprint.clone();
                (part, current.exec(part), blueprint, current.baselines[part].clone())
            })
            .collect();
        spawn(context, run, async move {
            let checked = join_all(wave.iter().map(|(part, exec, blueprint, before)| {
                let stop = &stop;
                async move {
                    let found = health::check(exec.as_ref(), blueprint, before.as_ref(), stop).await;
                    found.map(|found| (*part, found))
                }
            }));
            Ok(Done::Checked(checked.await.into_iter().flatten().collect(), confirmed))
        });
    }

    /// Ends a rollout before its last wave.
    fn halt(&mut self, code: &'static str) {
        if let Some(current) = self.current.as_mut() {
            current.queue.clear();
        }
        if let Some(state) = self.state.as_mut() {
            state.phase = Phase::Failed;
            state.problem = Some(problem(None, &Error::new(code), ""));
        }
    }

    fn resume(&mut self, context: &Context<'_>, run: u64) {
        if self.phase() != Some((run, Phase::Paused)) {
            return;
        }
        self.set_phase(Phase::Applying);
        self.gate(context, run, true);
        self.publish(context);
    }

    fn stop(&mut self, context: &Context<'_>, run: u64) {
        let Some((_, phase)) = self.phase().filter(|(id, _)| *id == run) else {
            return;
        };
        if phase == Phase::Paused {
            self.halt(crate::observe::STOPPED);
            return self.publish(context);
        }
        if let Some(current) = self.current.as_ref() {
            current.stop.store(true, Ordering::Relaxed);
        }
    }

    fn revert(&mut self, context: &Context<'_>, run: u64) {
        let ready = matches!(self.phase(), Some((id, Phase::Planned | Phase::Done | Phase::Failed)) if id == run);
        let Some(current) = self.current.as_ref().filter(|current| ready && !current.applied.is_empty()) else {
            return;
        };
        let reports = current.applied.clone();
        // The order `revert` runs them: the latest report first, its last step first.
        let orders: Vec<Vec<usize>> = reports
            .iter()
            .rev()
            .map(|(part, report)| {
                let mut changed: Vec<usize> = report
                    .outcomes()
                    .filter(|(_, outcome)| **outcome == Outcome::Changed)
                    .filter_map(|(id, _)| {
                        let steps = current.parts[*part].blueprint.steps();
                        steps.iter().any(|step| step.id == id && step.reverse.is_some()).then_some(())?;
                        current.step(*part, id)
                    })
                    .collect();
                changed.reverse();
                changed
            })
            .collect();
        self.set_phase(Phase::Reverting);
        let mut work = Vec::with_capacity(reports.len());
        for ((part, report), order) in reports.into_iter().rev().zip(orders) {
            let Some(observed) = self.observed(context, run, Direction::Revert, part, order) else {
                return;
            };
            work.push((part, observed, report));
        }
        let changed: Vec<usize> = self.current.as_ref().map(Current::changed).unwrap_or_default();
        self.approved(context, changed);
        spawn(context, run, async move {
            let mut done = Vec::new();
            for (part, observed, report) in work {
                let reverted = revert(&observed, &report).await;
                let failed = reverted.failure().is_some();
                done.push((part, reverted));
                if failed {
                    break;
                }
            }
            Ok(Done::Reverted(done))
        });
        self.publish(context);
    }

    fn news(&mut self, context: &Context<'_>, internal: Internal) {
        let Internal { run, news } = internal;
        let (Some(current), Some(state)) = (self.current.as_mut(), self.state.as_mut()) else {
            return;
        };
        if state.run != run {
            return;
        }
        let result = match news {
            News::Seen(seen) => {
                follow(state, seen);
                return self.publish(context);
            }
            News::Finished(result) => result,
        };
        let trail = context.trail(current.servers[0].0);
        match result {
            Ok(Done::Planned(plans, nodes)) => {
                state.needed = plans.iter().flat_map(|plan| plan.steps().iter().map(|step| step.needed)).collect();
                state.phase = Phase::Planned;
                state.nodes = nodes;
                current.plans = plans;
                keep_changes(state, current);
            }
            Ok(Done::Applied(reports, nodes, baselines)) => {
                for (part, units) in baselines {
                    current.baselines[part] = Some(units);
                }
                // The parts that have neither run nor are waiting are these.
                let first = current.parts.len() - current.queue.len() - reports.len();
                let ok = reports.iter().all(|report| report.failure().is_none());
                state.ran = first + reports.len();
                for (part, report) in (first..).zip(reports) {
                    settle(state, current, part, &report, false);
                    if current.wave.is_some() {
                        let trail = context.trail(current.servers[part].0);
                        audit(&trail, "plan.apply", report.failure().is_none(), current);
                    }
                    current.applied.push((part, report));
                }
                keep_changes(state, current);
                let more = ok && !current.queue.is_empty();
                // A stop between two waves; inside one, the observer holds each server's next step.
                let stopped = more && current.wave.is_some() && current.stop.load(Ordering::Relaxed);
                // Every wave of a rollout that ran whole is checked, the last one too.
                if current.wave.is_some() && ok && !stopped {
                    self.gate(context, run, false);
                    return self.publish(context);
                }
                if more && !stopped {
                    let first = state.ran;
                    self.next_wave(context, run, first);
                    return self.publish(context);
                }
                current.queue.clear();
                state.phase = if ok && !stopped { Phase::Done } else { Phase::Failed };
                if stopped {
                    state.problem = Some(problem(None, &Error::new(crate::observe::STOPPED), ""));
                }
                state.nodes = nodes;
                if current.wave.is_none() {
                    audit(&trail, "plan.apply", ok, current);
                }
            }
            Ok(Done::Checked(unhealthy, confirmed)) => {
                for (part, _) in &unhealthy {
                    audit(&context.trail(current.servers[*part].0), "plan.health", false, current);
                }
                if current.stop.load(Ordering::Relaxed) {
                    self.halt(crate::observe::STOPPED);
                } else if !unhealthy.is_empty() {
                    state.unhealthy = unhealthy;
                    self.halt(UNHEALTHY);
                } else if current.queue.is_empty() {
                    state.phase = Phase::Done;
                } else if current.pause && !confirmed {
                    state.phase = Phase::Paused;
                } else {
                    let first = state.ran;
                    self.next_wave(context, run, first);
                }
            }
            Ok(Done::Reverted(reports)) => {
                for (part, report) in &reports {
                    settle(state, current, *part, report, true);
                }
                let ok = reports.iter().all(|(_, report)| report.failure().is_none());
                state.phase = if ok { Phase::Reverted } else { Phase::Failed };
                if current.wave.is_none() {
                    audit(&trail, "plan.revert", ok, current);
                    current.applied.clear();
                } else {
                    let changed = current.changed();
                    // The undo takes the reports latest first and a failure stops it: what it never reached can
                    // still be undone. A retry leaves several reports for one server, so count, do not match.
                    current.applied.truncate(current.applied.len() - reports.len());
                    let left = current.changed();
                    for part in changed {
                        let failed = reports.iter().any(|(at, report)| *at == part && report.failure().is_some());
                        let undone = !failed && !left.contains(&part);
                        audit(&context.trail(current.servers[part].0), "plan.revert", undone, current);
                    }
                }
                // Undone, or partly undone in a way only a new plan can tell.
                current.plans.clear();
                if current.applied.is_empty() {
                    current.baselines.fill(None);
                }
            }
            Err(error) => {
                state.phase = Phase::Failed;
                state.problem = Some(problem(None, &error, ""));
            }
        }
        self.publish(context);
    }
}

fn new_id() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_nanos())
}

// The name goes last: a long summary is cut at its end.
fn audit(trail: &Trail, action: &str, ok: bool, current: &Current) {
    let (id, first) = (current.id, &current.parts[0].blueprint);
    let (mut nodes, mut name) = (String::new(), first.name());
    if current.wave.is_none() && current.parts.len() > 1 {
        let mut servers: Vec<&str> = current.parts.iter().map(|part| part.connection.as_str()).collect();
        servers.dedup();
        (nodes, name) = (format!(" nodes={}", servers.join(",")), cluster::NAME);
    }
    trail(action, ok, &format!("plan={id} version={}{nodes} blueprint={name}", first.version()));
}

fn spawn(context: &Context<'_>, run: u64, work: impl Future<Output = Result<Done, Error>> + Send + 'static) {
    let outbox = context.outbox();
    context.tasks().spawn("plan", Scope::Background, move |_| async move {
        send(&outbox, run, News::Finished(work.await));
    });
}

fn send(outbox: &Outbox, run: u64, news: News) {
    outbox(Envelope::new(ID, PlanCommand::Internal(Box::new(Internal { run, news }))));
}

impl Feature for PlansFeature {
    fn id(&self) -> FeatureId {
        ID
    }

    fn handle_command(&mut self, context: &Context<'_>, command: Envelope) {
        let Ok(command) = command.take::<PlanCommand>() else {
            return;
        };
        match command {
            PlanCommand::Check { run, parts, wave, pause } => self.check(context, run, parts, wave, pause),
            PlanCommand::Continue { run } => self.resume(context, run),
            PlanCommand::Apply { run } => self.apply(context, run),
            PlanCommand::Revert { run } => self.revert(context, run),
            PlanCommand::Stop { run } => self.stop(context, run),
            PlanCommand::Internal(internal) => self.news(context, *internal),
        }
    }
}

#[cfg(test)]
mod tests;
