use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use porthmos_exec::{Command, CommandStream, Exec, StreamEnd};
use porthmos_kernel::{Context, Message, Outbox, SessionId, tasks::Scope};
use porthmos_monitor::{LineSplitter, LogLine, LogSource, LogSourceError, SHELL_COMMAND, log_script};
use porthmos_protocol::exec_failure;
use porthmos_vfs::ErrorKind;
use tokio::{
    io::AsyncReadExt,
    sync::oneshot::error::RecvError,
    time::{MissedTickBehavior, interval},
};

use super::{LogId, LogState, Output, ServerTools, TaskEvent, emit, is_open, runner, send};
use crate::{fetch::first_line, i18n};

pub(super) const FLUSH_INTERVAL: Duration = Duration::from_millis(100);
pub(super) const MAX_BATCH_LINES: usize = 2000;
pub(super) const MAX_PENDING_LINES: usize = 20_000;
pub(super) const MAX_OPEN_LOGS: usize = 6;

const READ_CHUNK: usize = 16 * 1024;
const COMMAND_NOT_FOUND: u32 = 127;

pub(super) struct LogRun {
    session: SessionId,
    pub(super) run: u64,
    cancel: Arc<AtomicBool>,
}

#[derive(Default)]
pub(super) struct LogsRun {
    pub(super) runs: HashMap<LogId, LogRun>,
    next_run: u64,
}

fn unavailable(key: &str) -> LogState {
    LogState::Unavailable(Message::new(i18n::text(key)))
}

fn source_problem(error: LogSourceError) -> LogState {
    unavailable(match error {
        LogSourceError::EmptyPath => "logs.empty_path",
        LogSourceError::PathTooLong => "logs.path_too_long",
        LogSourceError::BadCharacter => "logs.bad_character",
    })
}

fn judge_end(source: &LogSource, ended: Result<StreamEnd, RecvError>) -> LogState {
    let end = match ended {
        Ok(end) => end,
        Err(_) => return LogState::Ended(Message::new(i18n::text("logs.stopped"))),
    };
    match end.status {
        Some(0) => LogState::Ended(Message::new(i18n::text("logs.ended"))),
        Some(COMMAND_NOT_FOUND) => unavailable(match source {
            LogSource::File(_) => "logs.no_tail",
            LogSource::Journal(_) => "logs.no_journal",
            LogSource::Container { .. } | LogSource::Project { .. } => "logs.no_docker",
        }),
        _ => LogState::Ended(Message::new(first_line(&end.stderr).unwrap_or_else(|| i18n::text("logs.stopped")))),
    }
}

struct LogOutbox {
    id: LogId,
    run: u64,
    deliver: Outbox,
}

impl LogOutbox {
    fn send(&self, state: LogState) {
        send(&self.deliver, TaskEvent::Log { id: self.id, run: self.run, state });
    }

    fn end(&self, state: LogState) {
        send(&self.deliver, TaskEvent::LogEnded { id: self.id, run: self.run, state });
    }
}

#[derive(Default)]
struct Pending {
    lines: VecDeque<LogLine>,
    skipped: u64,
}

impl Pending {
    fn push(&mut self, fresh: &mut Vec<LogLine>) {
        self.lines.extend(fresh.drain(..));
        let excess = self.lines.len().saturating_sub(MAX_PENDING_LINES);
        self.lines.drain(..excess);
        self.skipped += excess as u64;
    }

    fn flush(&mut self, outbox: &LogOutbox) {
        if self.lines.is_empty() && self.skipped == 0 {
            return;
        }
        let take = self.lines.len().min(MAX_BATCH_LINES);
        let lines = self.lines.drain(..take).collect();
        outbox.send(LogState::Lines { lines, skipped: std::mem::take(&mut self.skipped) });
    }
}

async fn read_until_end(stream: CommandStream, source: &LogSource, outbox: &LogOutbox) -> LogState {
    let CommandStream { mut output, mut ended } = stream;
    let mut splitter = LineSplitter::new();
    let mut pending = Pending::default();
    let mut fresh = Vec::new();
    let mut buffer = vec![0u8; READ_CHUNK];
    let mut tick = interval(FLUSH_INTERVAL);
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut reading = true;
    let mut end = None;
    loop {
        tokio::select! {
            biased;
            _ = tick.tick() => {
                pending.flush(outbox);
                if pending.lines.is_empty()
                    && let Some(state) = end.take()
                {
                    return state;
                }
            }
            read = output.read(&mut buffer), if reading => match read {
                Ok(0) => {
                    splitter.finish(&mut fresh);
                    pending.push(&mut fresh);
                    reading = false;
                }
                Ok(count) => {
                    splitter.feed(&buffer[..count], &mut fresh);
                    pending.push(&mut fresh);
                }
                Err(error) => {
                    reading = false;
                    end = Some(LogState::Ended(Message::new(error.to_string())));
                }
            },
            ended = &mut ended, if !reading && end.is_none() => end = Some(judge_end(source, ended)),
        }
    }
}

async fn follow(runner: Arc<dyn Exec>, script: String, source: LogSource, outbox: LogOutbox) {
    let state = match runner.open_stream(&Command::shell(SHELL_COMMAND), script.as_bytes()).await.map_err(exec_failure)
    {
        Err(error) if error.kind() == ErrorKind::Unsupported => unavailable("logs.unavailable_no_runner"),
        Err(error) => LogState::Ended(Message::new(error.to_string())),
        Ok(stream) => {
            outbox.send(LogState::Started);
            read_until_end(stream, &source, &outbox).await
        }
    };
    outbox.end(state);
}

async fn cancelled(cancel: Arc<AtomicBool>) {
    let mut tick = interval(FLUSH_INTERVAL);
    while !cancel.load(Ordering::Relaxed) {
        tick.tick().await;
    }
}

impl ServerTools {
    fn refuse_log(&self, context: &Context<'_>, id: LogId, state: LogState) {
        emit(context, Output::Log { id, state });
    }

    pub(super) fn start_log(
        &mut self, context: &Context<'_>, id: LogId, session: SessionId, source: &LogSource, initial_lines: u32,
    ) {
        self.stop_log(id);
        if !is_open(context, session) {
            return self.refuse_log(context, id, unavailable("logs.unavailable_no_session"));
        }
        let Some(runner) = runner(context, session) else {
            return self.refuse_log(context, id, unavailable("logs.unavailable_no_runner"));
        };
        if let LogSource::Container { container, .. } = source
            && !self.was_listed(session, container)
        {
            return self.refuse_log(context, id, unavailable("containers.unknown"));
        }
        if let LogSource::Project { project, .. } = source
            && !self.project_was_listed(session, project)
        {
            return self.refuse_log(context, id, unavailable("containers.unknown_resource"));
        }
        let script = match log_script(source, initial_lines) {
            Ok(script) => script,
            Err(error) => return self.refuse_log(context, id, source_problem(error)),
        };
        if self.logs_run.runs.len() >= MAX_OPEN_LOGS {
            let count = MAX_OPEN_LOGS.to_string();
            let message = Message::new(i18n::text_with("logs.too_many", &[("count", &count)]));
            return self.refuse_log(context, id, LogState::Unavailable(message));
        }
        let run = self.logs_run.next_run;
        self.logs_run.next_run += 1;
        let outbox = LogOutbox { id, run, deliver: context.outbox() };
        let source = source.clone();
        let cancel = context.tasks().spawn("log-follow", Scope::Background, move |cancel| async move {
            tokio::select! {
                biased;
                () = cancelled(cancel) => {}
                () = follow(runner, script, source, outbox) => {}
            }
        });
        self.logs_run.runs.insert(id, LogRun { session, run, cancel });
    }

    pub(super) fn stop_log(&mut self, id: LogId) {
        if let Some(log) = self.logs_run.runs.remove(&id) {
            log.cancel.store(true, Ordering::Relaxed);
        }
    }

    pub(super) fn lose_logs_of(&mut self, context: &Context<'_>, session: SessionId) {
        let mut lost: Vec<LogId> =
            self.logs_run.runs.iter().filter(|(_, log)| log.session == session).map(|(id, _)| *id).collect();
        lost.sort_unstable();
        for id in lost {
            self.stop_log(id);
            emit(context, Output::Log { id, state: LogState::Ended(Message::new(i18n::text("logs.connection_lost"))) });
        }
    }

    fn current_log(&self, id: LogId, run: u64) -> bool {
        self.logs_run.runs.get(&id).is_some_and(|log| log.run == run)
    }

    pub(super) fn log_progressed(&mut self, context: &Context<'_>, id: LogId, run: u64, state: LogState) {
        if self.current_log(id, run) {
            emit(context, Output::Log { id, state });
        }
    }

    pub(super) fn log_ended(&mut self, context: &Context<'_>, id: LogId, run: u64, state: LogState) {
        if self.current_log(id, run) {
            self.logs_run.runs.remove(&id);
            emit(context, Output::Log { id, state });
        }
    }
}

#[cfg(test)]
mod tests;
