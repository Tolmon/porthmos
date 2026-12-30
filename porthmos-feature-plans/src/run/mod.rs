use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use porthmos_blueprint::{Blueprint, Checks, Outcome, Plan, Report, apply, plan, revert};
use porthmos_error::Error;
use porthmos_exec::{Command, CommandOutput, Exec};
use porthmos_kernel::{Context, Envelope, Feature, FeatureId, Outbox, SessionId, Trail, tasks::Scope};

use crate::{
    ID, Phase, PlanCommand, PlanState, Problem, StepState,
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
    Planned(Plan),
    Applied(Report),
    Reverted(Vec<Report>),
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
    blueprint: Box<Blueprint>,
    session: SessionId,
    /// The connection the plan was made on; approval is for this server, so nothing else ever runs it.
    exec: Arc<dyn Exec>,
    plan: Option<Plan>,
    /// One report for each approved run: a retry must not forget what the first one changed.
    applied: Vec<Report>,
    /// Ties the audit entries of this plan, its retries and its undo together.
    id: u128,
    stop: Arc<AtomicBool>,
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
fn settle(state: &mut PlanState, ids: &[String], report: &Report, reverting: bool) {
    for (id, outcome) in report.outcomes() {
        let Some(step) = ids.iter().position(|known| known == id) else {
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
fn keep_changes(state: &mut PlanState, ids: &[String], applied: &[Report]) {
    for (id, outcome) in applied.iter().flat_map(Report::outcomes) {
        if *outcome == Outcome::Changed
            && let Some(step) = ids.iter().position(|known| known == id)
            && state.steps[step] != StepState::Failed
        {
            state.steps[step] = StepState::Changed;
        }
    }
}

impl PlansFeature {
    fn publish(&self, context: &Context<'_>) {
        if let Some(state) = &self.state {
            let mut state = state.clone();
            state.can_apply = self.current.as_ref().is_some_and(|current| current.plan.is_some());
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
            state.problem = None;
        }
    }

    fn check(&mut self, context: &Context<'_>, run: u64, connection: String, blueprint: Box<Blueprint>) {
        if self.phase().is_some_and(|(_, phase)| phase.busy()) {
            return;
        }
        let count = blueprint.steps().len();
        let mut state = PlanState {
            run,
            connection: connection.clone(),
            phase: Phase::Checking,
            needed: Vec::new(),
            steps: vec![StepState::Waiting; count],
            output: vec![String::new(); count],
            can_apply: false,
            can_undo: false,
            problem: None,
        };
        let found = context
            .usable_session_for(&connection)
            .filter(|&id| context.session(id).is_some_and(|session| !session.container))
            .and_then(|id| Some((id, context.capability::<Arc<dyn Exec>>(id)?)));
        // Checking the same plan on the same server again must not forget what it changed there.
        let same_server = self.state.as_ref().is_some_and(|state| state.connection == connection);
        let (applied, id) = match self.current.take() {
            Some(before) if same_server && before.blueprint == blueprint && !before.applied.is_empty() => {
                (before.applied, before.id)
            }
            _ => (Vec::new(), new_id()),
        };
        let Some((session, exec)) = found else {
            // Kept so that the changes survive until the server is back.
            self.current = (!applied.is_empty()).then(|| Current {
                blueprint,
                session: 0,
                exec: Arc::new(Gone),
                plan: None,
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
        let checked = blueprint.clone();
        let runner = exec.clone();
        self.current = Some(Current { blueprint, session, exec, plan: None, applied, id, stop });
        spawn(context, run, async move {
            // The person read every check and pressed the button that runs them.
            plan(runner.as_ref(), &checked, Checks::Approved).await.map(Done::Planned)
        });
        self.publish(context);
    }

    /// The observer of one run over `steps`, sending what it sees as it goes.
    fn observed(&self, context: &Context<'_>, run: u64, direction: Direction, steps: Vec<usize>) -> Option<Observed> {
        let current = self.current.as_ref()?;
        let outbox = context.outbox();
        let report = Arc::new(move |seen| send(&outbox, run, News::Seen(seen)));
        current.stop.store(false, Ordering::Relaxed);
        Some(Observed::new(current.exec.clone(), direction, steps, current.stop.clone(), report))
    }

    /// The approval is in the log before anything changes, so a run that never ends is still listed.
    fn approved(&self, context: &Context<'_>) {
        if let Some(current) = &self.current {
            audit(&context.trail(current.session), "plan.approve", true, current);
        }
    }

    fn apply(&mut self, context: &Context<'_>, run: u64) {
        let ready = matches!(self.phase(), Some((id, Phase::Planned | Phase::Failed)) if id == run);
        let Some(plan) = self.current.as_ref().filter(|_| ready).and_then(|current| current.plan.clone()) else {
            return;
        };
        let needed = plan.steps().iter().enumerate().filter(|(_, step)| step.needed).map(|(at, _)| at).collect();
        self.set_phase(Phase::Applying);
        let Some(observed) = self.observed(context, run, Direction::Apply, needed) else {
            return;
        };
        self.approved(context);
        spawn(context, run, async move { Ok(Done::Applied(apply(&observed, &plan).await)) });
        self.publish(context);
    }

    fn revert(&mut self, context: &Context<'_>, run: u64) {
        let ready = matches!(self.phase(), Some((id, Phase::Planned | Phase::Done | Phase::Failed)) if id == run);
        let Some(current) = self.current.as_ref().filter(|current| ready && !current.applied.is_empty()) else {
            return;
        };
        let reports = current.applied.clone();
        let ids: Vec<&str> = current.blueprint.steps().iter().map(|step| step.id.as_str()).collect();
        // The order `revert` runs them: the latest run first, its last step first.
        let order: Vec<usize> = reports
            .iter()
            .rev()
            .flat_map(|report| {
                let mut changed: Vec<usize> = report
                    .outcomes()
                    .filter(|(_, outcome)| **outcome == Outcome::Changed)
                    .filter_map(|(id, _)| ids.iter().position(|known| *known == id))
                    .filter(|&at| current.blueprint.steps()[at].reverse.is_some())
                    .collect();
                changed.reverse();
                changed
            })
            .collect();
        self.set_phase(Phase::Reverting);
        let Some(observed) = self.observed(context, run, Direction::Revert, order) else {
            return;
        };
        self.approved(context);
        spawn(context, run, async move {
            let mut done = Vec::new();
            for report in reports.iter().rev() {
                let reverted = revert(&observed, report).await;
                let failed = reverted.failure().is_some();
                done.push(reverted);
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
        let ids: Vec<String> = current.blueprint.steps().iter().map(|step| step.id.clone()).collect();
        let trail = context.trail(current.session);
        match result {
            Ok(Done::Planned(plan)) => {
                state.needed = plan.steps().iter().map(|step| step.needed).collect();
                state.phase = Phase::Planned;
                current.plan = Some(plan);
                keep_changes(state, &ids, &current.applied);
            }
            Ok(Done::Applied(report)) => {
                settle(state, &ids, &report, false);
                let ok = report.failure().is_none();
                state.phase = if ok { Phase::Done } else { Phase::Failed };
                audit(&trail, "plan.apply", ok, current);
                current.applied.push(report);
                keep_changes(state, &ids, &current.applied);
            }
            Ok(Done::Reverted(reports)) => {
                for report in &reports {
                    settle(state, &ids, report, true);
                }
                let ok = reports.iter().all(|report| report.failure().is_none());
                state.phase = if ok { Phase::Reverted } else { Phase::Failed };
                audit(&trail, "plan.revert", ok, current);
                // Undone, or partly undone in a way only a new plan can tell.
                current.applied.clear();
                current.plan = None;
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
    let (id, blueprint) = (current.id, &current.blueprint);
    trail(action, ok, &format!("plan={id} version={} blueprint={}", blueprint.version(), blueprint.name()));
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
            PlanCommand::Check { run, connection, blueprint } => self.check(context, run, connection, blueprint),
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
