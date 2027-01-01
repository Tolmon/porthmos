use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use porthmos_exec::{Command, CommandOutput, Exec, ExecError};
use porthmos_kernel::{
    Context, Message, Outbox, SessionId, Severity,
    tasks::{Scope, wait_unless_cancelled},
};
use porthmos_monitor::{
    CommandError, Nice, POLL_TIMEOUT, PROCESS_ACTION_MAX_AGE, Parsed, SHELL_COMMAND, Sample, Signal as ProcessSignal,
    Snapshot as HealthSnapshot, Token, may_signal, parse, probe_command, renice_command, signal_command,
};
use porthmos_protocol::exec_failure;
use tokio::time::{Instant, timeout};

use super::{MonitorState, NodeHealth, Output, ServerTools, TaskEvent, emit, is_open, runner, send};
use crate::{
    fetch::{FAILURES_BEFORE_NOTICE, Fetches, first_line, run_change},
    i18n,
};

const PAIR_GAP: Duration = Duration::from_secs(1);
/// How long the Node may take before the server is asked itself.
const NODE_TIMEOUT: Duration = Duration::from_secs(5);
/// After a change to a process the server itself is asked for this long, until the Node has read it again.
const NODE_SETTLES: Duration = Duration::from_secs(15);

#[derive(Debug)]
pub(super) enum MonitorUpdate {
    Snapshot {
        snapshot: Box<HealthSnapshot>,
        sample: Sample,
        at: Instant,
        last: bool,
    },
    /// A snapshot the server's Node gave, read at `at`.
    Node {
        snapshot: Box<HealthSnapshot>,
        at: Instant,
    },
    Unavailable(Message),
    Failed(String),
}

pub(super) struct Taken {
    snapshot: HealthSnapshot,
    /// What the next probe's rates are measured from; a Node's snapshot has none.
    sample: Option<Sample>,
    at: Instant,
}

#[derive(Default)]
pub(super) struct MonitorRun {
    pub(super) fetches: Fetches<Taken>,
    cancels: HashMap<SessionId, Arc<AtomicBool>>,
    pub(super) node_health: Option<NodeHealth>,
    /// Sessions whose Node did not answer: not asked again until the page is reopened.
    without_node: HashSet<SessionId>,
    /// When a process was last changed from here; the Node's reading may be from before.
    changed: HashMap<SessionId, Instant>,
}

enum Change {
    Signal(ProcessSignal),
    Priority(Nice),
}

fn judge(
    ran: Result<Result<CommandOutput, ExecError>, tokio::time::error::Elapsed>, token: &Token,
    previous: Option<&Sample>, elapsed: Duration, started: Instant, last: bool,
) -> MonitorUpdate {
    let output = match ran {
        Err(_) => return MonitorUpdate::Failed(i18n::text("monitor.reason_timeout")),
        Ok(Err(error)) => return MonitorUpdate::Failed(exec_failure(error).to_string()),
        Ok(Ok(output)) => output,
    };
    if output.status != Some(0) {
        return MonitorUpdate::Failed(
            first_line(&output.stderr).unwrap_or_else(|| i18n::text("monitor.reason_failed")),
        );
    }
    match parse(&output.stdout, token, previous, elapsed) {
        Parsed::Linux { snapshot, sample } => MonitorUpdate::Snapshot { snapshot, sample, at: started, last },
        Parsed::Unsupported { os } => {
            MonitorUpdate::Unavailable(Message::new(i18n::text_with("monitor.unavailable_not_linux", &[("os", &os)])))
        }
        Parsed::Garbled => MonitorUpdate::Failed(i18n::text("monitor.reason_unreadable")),
    }
}

async fn probe(runner: &Arc<dyn Exec>, previous: Option<&(Sample, Instant)>, last: bool) -> MonitorUpdate {
    let token = Token::new();
    let started = Instant::now();
    let ran =
        timeout(POLL_TIMEOUT, runner.run_with_input(&Command::shell(SHELL_COMMAND), probe_command(&token).as_bytes()))
            .await;
    let elapsed = previous.map_or(Duration::ZERO, |(_, at)| started.duration_since(*at));
    judge(ran, &token, previous.map(|(sample, _)| sample), elapsed, started, last)
}

async fn from_node(node_health: NodeHealth, runner: Arc<dyn Exec>) -> Option<MonitorUpdate> {
    let (snapshot, age) = timeout(NODE_TIMEOUT, node_health(runner)).await.ok()??;
    let at = Instant::now().checked_sub(age)?;
    Some(MonitorUpdate::Node { snapshot: Box::new(snapshot), at })
}

async fn fetch(
    runner: Arc<dyn Exec>, node_health: Option<NodeHealth>, session: SessionId, generation: u64, outbox: Outbox,
    cancel: Arc<AtomicBool>, (pair, previous): (bool, Option<(Sample, Instant)>),
) {
    if let Some(node_health) = node_health {
        let update = from_node(node_health, runner.clone()).await;
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        match update {
            Some(update) => return send(&outbox, TaskEvent::Monitor { session, generation, update }),
            None => send(&outbox, TaskEvent::WithoutNodeHealth { session, generation }),
        }
    }
    let mut previous = previous;
    let mut first_of_pair = pair;
    loop {
        let update = probe(&runner, previous.as_ref(), !first_of_pair).await;
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        let carried = match &update {
            MonitorUpdate::Snapshot { sample, at, .. } if first_of_pair => Some((sample.clone(), *at)),
            _ => None,
        };
        send(&outbox, TaskEvent::Monitor { session, generation, update });
        let Some(carried) = carried else {
            return;
        };
        previous = Some(carried);
        first_of_pair = false;
        if !wait_unless_cancelled(PAIR_GAP, &cancel).await {
            return;
        }
    }
}

impl ServerTools {
    pub(super) fn start_monitor(&mut self, context: &Context<'_>, session: SessionId) {
        if self.monitor_run.fetches.has(session) {
            self.replay_monitor_unavailable(context, session);
            return;
        }
        self.fetch_monitor(context, session, true);
    }

    pub(super) fn refresh_monitor(&mut self, context: &Context<'_>, session: SessionId, pair: bool) {
        if self.monitor_run.fetches.has(session) {
            self.fetch_monitor(context, session, pair);
        }
    }

    pub(super) fn stop_monitor(&mut self, session: SessionId) {
        self.monitor_run.fetches.stop(session);
        self.monitor_run.without_node.remove(&session);
        self.monitor_run.changed.remove(&session);
        if let Some(cancel) = self.monitor_run.cancels.remove(&session) {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    fn replay_monitor_unavailable(&mut self, context: &Context<'_>, session: SessionId) -> bool {
        let unavailable = self.monitor_run.fetches.slot(session).and_then(|slot| slot.unavailable.clone());
        let replayed = unavailable.is_some();
        if let Some(message) = unavailable {
            emit(context, Output::Monitor { session, state: MonitorState::Unavailable(message), node: false });
        }
        replayed
    }

    fn fetch_monitor(&mut self, context: &Context<'_>, session: SessionId, pair: bool) {
        if !is_open(context, session) {
            return;
        }
        let runner = runner(context, session);
        if self.replay_monitor_unavailable(context, session) {
            return;
        }
        let Some(runner) = runner else {
            let message = Message::new(i18n::text("monitor.unavailable_no_runner"));
            emit(context, Output::Monitor { session, state: MonitorState::Unavailable(message), node: false });
            return;
        };
        let Some(generation) = self.monitor_run.fetches.begin(session) else {
            return;
        };
        let latest = self.monitor_run.fetches.slot(session).and_then(|slot| slot.latest.as_ref());
        // After a Node's snapshot there is nothing to measure rates from, so the probe is taken twice.
        let pair = pair || latest.is_some_and(|taken| taken.sample.is_none());
        let previous = latest.filter(|_| !pair).and_then(|taken| Some((taken.sample.clone()?, taken.at)));
        let settled = self.monitor_run.changed.get(&session).is_none_or(|changed| changed.elapsed() >= NODE_SETTLES);
        let node_health =
            self.monitor_run.node_health.filter(|_| settled && !self.monitor_run.without_node.contains(&session));
        let outbox = context.outbox();
        let cancel = context.tasks().spawn("monitor-fetch", Scope::Session(session), move |cancel| {
            fetch(runner, node_health, session, generation, outbox, cancel, (pair, previous))
        });
        self.monitor_run.cancels.insert(session, cancel);
    }

    pub(super) fn monitor_update(
        &mut self, context: &Context<'_>, session: SessionId, generation: u64, update: MonitorUpdate,
    ) {
        let fetches = &mut self.monitor_run.fetches;
        let slot = match &update {
            MonitorUpdate::Snapshot { last: false, .. } => fetches.current(session, generation),
            _ => fetches.finish(session, generation),
        };
        let Some(slot) = slot else {
            return;
        };
        let node = matches!(update, MonitorUpdate::Node { .. });
        let (state, notice) = match update {
            MonitorUpdate::Node { snapshot, at } => {
                slot.failures = 0;
                slot.latest = Some(Taken { snapshot: (*snapshot).clone(), sample: None, at });
                (MonitorState::Snapshot(snapshot), None)
            }
            MonitorUpdate::Snapshot { snapshot, sample, at, last } => {
                if last {
                    slot.failures = 0;
                }
                slot.latest = Some(Taken { snapshot: (*snapshot).clone(), sample: Some(sample), at });
                (MonitorState::Snapshot(snapshot), None)
            }
            MonitorUpdate::Unavailable(message) => {
                slot.failures = 0;
                slot.latest = None;
                slot.unavailable = Some(message.clone());
                (MonitorState::Unavailable(message), None)
            }
            MonitorUpdate::Failed(reason) => {
                slot.failures += 1;
                let message = Message::new(i18n::text_with("monitor.failing", &[("reason", &reason)]));
                let notice = (slot.failures == FAILURES_BEFORE_NOTICE).then(|| message.clone());
                (MonitorState::Failing(message), notice)
            }
        };
        if let Some(message) = notice {
            context.report(Severity::Warning, message);
        }
        emit(context, Output::Monitor { session, state, node });
    }

    pub(super) fn without_node_health(&mut self, session: SessionId, generation: u64) {
        if self.monitor_run.fetches.current(session, generation).is_some() {
            self.monitor_run.without_node.insert(session);
        }
    }

    pub(super) fn signal_process(
        &mut self, context: &Context<'_>, session: SessionId, pid: u32, name: &str, signal: ProcessSignal,
    ) {
        self.change_process(context, session, pid, name, Change::Signal(signal));
    }

    pub(super) fn renice_process(
        &mut self, context: &Context<'_>, session: SessionId, pid: u32, name: &str, nice: Nice,
    ) {
        self.change_process(context, session, pid, name, Change::Priority(nice));
    }

    fn change_process(
        &mut self, context: &Context<'_>, session: SessionId, pid: u32, expected_name: &str, change: Change,
    ) {
        let taken = self.monitor_run.fetches.slot(session).and_then(|slot| slot.latest.as_ref());
        if taken.is_some_and(|taken| taken.at.elapsed() > PROCESS_ACTION_MAX_AGE) {
            context.report(Severity::Warning, i18n::text("monitor.list_is_old"));
            return;
        }
        let latest = taken.map(|taken| &taken.snapshot);
        let Some((owner, process)) = latest.and_then(|snapshot| {
            snapshot
                .processes
                .iter()
                .find(|process| process.pid == pid && process.name == expected_name)
                .map(|process| (snapshot.uid, process))
        }) else {
            context.report(Severity::Warning, i18n::text("monitor.unknown_process"));
            return;
        };
        let (name, pid_text) = (process.name.clone(), pid.to_string());
        let values = [("name", name.as_str()), ("pid", pid_text.as_str())];
        let command = match &change {
            Change::Signal(signal) => signal_command(pid, *signal),
            Change::Priority(nice) => renice_command(pid, *nice),
        };
        let command = match command {
            Ok(command) if may_signal(owner, process.uid) => command,
            Ok(_) | Err(CommandError::PidNotAllowed) => {
                context.report(Severity::Warning, i18n::text_with("monitor.not_yours", &values));
                return;
            }
        };
        let Some(runner) = runner(context, session) else {
            context.report(Severity::Warning, i18n::text("monitor.unavailable_no_runner"));
            return;
        };
        self.monitor_run.changed.insert(session, Instant::now());
        let success = match &change {
            Change::Signal(signal) => {
                let word = match signal {
                    ProcessSignal::Terminate => "TERM",
                    ProcessSignal::Kill => "KILL",
                };
                i18n::text_with("monitor.signal_sent", &[("signal", word), ("name", &name), ("pid", &pid_text)])
            }
            Change::Priority(nice) => i18n::text_with(
                "monitor.reniced",
                &[("name", &name), ("pid", &pid_text), ("nice", &nice.get().to_string())],
            ),
        };
        let gone = i18n::text_with("monitor.already_gone", &values);
        let trail = context.trail(session);
        let outbox = context.outbox();
        let summary = command.clone();
        context.tasks().spawn("monitor-change", Scope::Background, move |_| async move {
            let ran = run_change(runner, command).await;
            trail("process", matches!(&ran, Ok(output) if output.status == Some(0)), &summary);
            let signalled = matches!(change, Change::Signal(_));
            let mut ended = None;
            let (severity, text) = match ran {
                Ok(output) if output.status == Some(0) => {
                    ended = signalled.then_some(pid);
                    (Severity::Info, success)
                }
                Ok(output) if String::from_utf8_lossy(&output.stderr).to_lowercase().contains("no such process") => {
                    ended = Some(pid);
                    (Severity::Info, gone)
                }
                Ok(output) => {
                    let reason = first_line(&output.stderr).unwrap_or_else(|| i18n::text("monitor.reason_failed"));
                    let values = [("name", name.as_str()), ("pid", pid_text.as_str()), ("reason", reason.as_str())];
                    (Severity::Error, i18n::text_with("monitor.signal_failed", &values))
                }
                Err(reason) => {
                    let values = [("name", name.as_str()), ("pid", pid_text.as_str()), ("reason", reason.as_str())];
                    (Severity::Error, i18n::text_with("monitor.signal_failed", &values))
                }
            };
            let message = Message::new(text);
            send(&outbox, TaskEvent::ProcessChanged { session, severity, message, ended });
        });
    }
}

#[cfg(test)]
mod tests;
