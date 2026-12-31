use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use porthmos_blueprint::{Checks, Outcome, Plan, Report, apply, plan, revert};
use porthmos_error::Error;
use porthmos_exec::{Command, CommandOutput, Exec, Privilege};
use porthmos_kernel::{Context, Envelope, Feature, FeatureId, Outbox, SessionId, Trail, tasks::Scope};

use crate::{
    ID, Node, Part, Phase, PlanCommand, PlanState, Problem, StepState,
    cluster::{self, LIST_NODES, WithToken},
    observe::{Direction, Observed, Seen, shown},
};

/// The most output kept for one step; the oldest is dropped.
const KEPT_BYTES: usize = 64 * 1024;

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
    /// The reports of the parts it got to, in order.
    Applied(Vec<Report>, Option<Vec<Node>>),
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
            let output = &mut state.output[step];
            output.push_str(&text);
            if output.len() > KEPT_BYTES {
                let mut cut = output.len() - KEPT_BYTES;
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
                state.problem = Some(problem(Some(step), error, output.text()));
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
            state.problem = None;
        }
    }

    fn check(&mut self, context: &Context<'_>, run: u64, parts: Vec<Part>) {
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
            problem: None,
        };
        let found: Option<Vec<(SessionId, Arc<dyn Exec>)>> = parts
            .iter()
            .map(|part| {
                let id = context
                    .usable_session_for(&part.connection)
                    .filter(|&id| context.session(id).is_some_and(|session| !session.container))?;
                Some((id, context.capability::<Arc<dyn Exec>>(id)?))
            })
            .collect();
        // Checking the same plan on the same servers again must not forget what it changed there.
        let (applied, id) = match self.current.take() {
            Some(before) if before.parts == parts && !before.applied.is_empty() => (before.applied, before.id),
            _ => (Vec::new(), new_id()),
        };
        let Some(servers) = found else {
            // Kept so that the changes survive until the server is back.
            self.current = (!applied.is_empty()).then(|| Current {
                servers: parts.iter().map(|_| (0, Arc::new(Gone) as Arc<dyn Exec>)).collect(),
                parts,
                plans: Vec::new(),
                applied,
                id,
                stop: Arc::default(),
            });
            state.phase = Phase::Failed;
            state.problem = Some(problem(None, &Error::new("plans.not_connected"), ""));
            self.state = Some(state);
            return self.publish(context);
        };
        self.state = Some(state);
        let stop = Arc::new(AtomicBool::new(false));
        let current = Current { parts, servers, plans: Vec::new(), applied, id, stop };
        let checked: Vec<_> = (0..current.parts.len())
            .map(|part| {
                let Part { connection, blueprint, .. } = &current.parts[part];
                (connection.clone(), current.exec(part), blueprint.clone())
            })
            .collect();
        let server = (current.parts.len() > 1).then(|| current.servers[0].1.clone());
        self.current = Some(current);
        spawn(context, run, async move {
            let mut plans = Vec::with_capacity(checked.len());
            for (connection, exec, blueprint) in checked {
                // The person read every check and pressed the button that runs them.
                let planned = plan(exec.as_ref(), &blueprint, Checks::Approved).await;
                // A cluster has several servers: say which one could not be checked.
                plans.push(planned.map_err(|mut error| {
                    error.affects = format!("{connection}: {}", error.affects);
                    error
                })?);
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

    /// The approval is in the log before anything changes, so a run that never ends is still listed.
    fn approved(&self, context: &Context<'_>) {
        if let Some(current) = &self.current {
            audit(&context.trail(current.servers[0].0), "plan.approve", true, current);
        }
    }

    fn apply(&mut self, context: &Context<'_>, run: u64) {
        let ready = matches!(self.phase(), Some((id, Phase::Planned | Phase::Failed)) if id == run);
        let Some(current) = self.current.as_ref().filter(|current| ready && !current.plans.is_empty()) else {
            return;
        };
        let (starts, plans) = (current.starts(), current.plans.clone());
        let server = (current.parts.len() > 1).then(|| current.servers[0].1.clone());
        self.set_phase(Phase::Applying);
        let mut work = Vec::with_capacity(plans.len());
        for (part, plan) in plans.into_iter().enumerate() {
            let needed = plan.steps().iter().enumerate().filter(|(_, step)| step.needed);
            let needed = needed.map(|(at, _)| starts[part] + at).collect();
            let Some(observed) = self.observed(context, run, Direction::Apply, part, needed) else {
                return;
            };
            work.push((observed, plan));
        }
        self.approved(context);
        spawn(context, run, async move {
            let mut reports = Vec::with_capacity(work.len());
            for (observed, plan) in work {
                let report = apply(&observed, &plan).await;
                let failed = report.failure().is_some();
                reports.push(report);
                if failed {
                    return Ok(Done::Applied(reports, None));
                }
            }
            Ok(Done::Applied(reports, listed(server).await))
        });
        self.publish(context);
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
        self.approved(context);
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
            Ok(Done::Applied(reports, nodes)) => {
                for (part, report) in reports.iter().enumerate() {
                    settle(state, current, part, report, false);
                }
                let ok = reports.iter().all(|report| report.failure().is_none());
                state.phase = if ok { Phase::Done } else { Phase::Failed };
                state.nodes = nodes;
                audit(&trail, "plan.apply", ok, current);
                current.applied.extend(reports.into_iter().enumerate());
                keep_changes(state, current);
            }
            Ok(Done::Reverted(reports)) => {
                for (part, report) in &reports {
                    settle(state, current, *part, report, true);
                }
                let ok = reports.iter().all(|(_, report)| report.failure().is_none());
                state.phase = if ok { Phase::Reverted } else { Phase::Failed };
                audit(&trail, "plan.revert", ok, current);
                // Undone, or partly undone in a way only a new plan can tell.
                current.applied.clear();
                current.plans.clear();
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
    if current.parts.len() > 1 {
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
            PlanCommand::Check { run, parts } => self.check(context, run, parts),
            PlanCommand::Apply { run } => self.apply(context, run),
            PlanCommand::Revert { run } => self.revert(context, run),
            PlanCommand::Stop { run } => {
                if let Some(current) = self.current.as_ref()
                    && self.phase().is_some_and(|(id, _)| id == run)
                {
                    current.stop.store(true, Ordering::Relaxed);
                }
            }
            PlanCommand::Internal(internal) => self.news(context, *internal),
        }
    }
}

#[cfg(test)]
mod tests;
