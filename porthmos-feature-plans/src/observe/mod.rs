//! An [`Exec`] that tells what runs while it runs: the command line, then its output as it arrives.

use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicBool, Ordering},
};

use porthmos_error::Error;
use porthmos_exec::{Command, CommandOutput, Exec, ExecError, ExecErrorCode, Invocation, Privilege};
use porthmos_redact::redact_text;
use porthmos_vfs::async_trait;
use tokio::io::AsyncReadExt;

pub(crate) const STOPPED: &str = "plans.stopped";
const MAX_OUTPUT_BYTES: usize = 4 * 1024 * 1024;

/// What a step is running.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stage {
    Check,
    Action,
    Verify,
    Recheck,
}

/// Which way the engine is going through the steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Direction {
    Apply,
    Revert,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Seen {
    Started(usize),
    /// Finished as the engine will report it, unless a failure says otherwise.
    Unchanged(usize),
    Changed(usize),
    Output(usize, String),
}

pub(crate) type Report = Arc<dyn Fn(Seen) + Send + Sync>;

/// Follows the engine through `steps` (indexes, in the order it will run them). The engine says nothing between
/// steps, but its order of commands is fixed: apply is check, action, verify, check; revert is reverse, check.
struct Cursor {
    steps: Vec<usize>,
    at: usize,
    stage: Stage,
}

pub(crate) struct Observed {
    inner: Arc<dyn Exec>,
    direction: Direction,
    cursor: Mutex<Cursor>,
    stop: Arc<AtomicBool>,
    report: Report,
}

impl Observed {
    pub fn new(
        inner: Arc<dyn Exec>, direction: Direction, steps: Vec<usize>, stop: Arc<AtomicBool>, report: Report,
    ) -> Self {
        let cursor = Mutex::new(Cursor { steps, at: 0, stage: Stage::Check });
        Self { inner, direction, cursor, stop, report }
    }

    /// The step this command belongs to and its stage.
    fn current(&self) -> Option<(usize, Stage)> {
        let cursor = self.cursor.lock().unwrap_or_else(PoisonError::into_inner);
        cursor.steps.get(cursor.at).map(|&step| (step, cursor.stage))
    }

    fn advance(&self, step: usize, stage: Stage, passed: bool) {
        let mut cursor = self.cursor.lock().unwrap_or_else(PoisonError::into_inner);
        let done = match (self.direction, stage) {
            (Direction::Apply, Stage::Check) if passed => Some(Seen::Unchanged(step)),
            (Direction::Apply, Stage::Recheck) if passed => Some(Seen::Changed(step)),
            (Direction::Apply, Stage::Check) => {
                cursor.stage = Stage::Action;
                None
            }
            (Direction::Apply, Stage::Action) => {
                cursor.stage = Stage::Verify;
                None
            }
            (Direction::Apply, Stage::Verify) => {
                cursor.stage = Stage::Recheck;
                None
            }
            // Revert: the reverse command, then a check that must fail.
            (Direction::Revert, Stage::Check) => {
                cursor.stage = Stage::Recheck;
                None
            }
            (Direction::Revert, Stage::Recheck) if !passed => Some(Seen::Changed(step)),
            _ => None,
        };
        if let Some(done) = done {
            cursor.at += 1;
            cursor.stage = Stage::Check;
            drop(cursor);
            (self.report)(done);
        }
    }

    async fn streamed(&self, command: &Command, input: &[u8], step: usize) -> Result<CommandOutput, ExecError> {
        let mut stream = match self.inner.open_stream(command, input).await {
            Ok(stream) => stream,
            Err(error) if ExecErrorCode::of(&error) == Some(ExecErrorCode::StreamUnsupported) => {
                let output = self.inner.run_with_input(command, input).await?;
                self.say(step, &output.stdout);
                self.say(step, &output.stderr);
                return Ok(output);
            }
            Err(error) => return Err(error),
        };
        let mut stdout = Vec::new();
        let mut said = 0;
        let mut chunk = [0; 8192];
        loop {
            let read = stream
                .output
                .read(&mut chunk)
                .await
                .map_err(|error| Error::new(ExecErrorCode::IoFailed.as_str()).cause(error).affects("shell line"))?;
            if read == 0 {
                break;
            }
            stdout.extend_from_slice(&chunk[..read]);
            if stdout.len() > MAX_OUTPUT_BYTES {
                return Err(Error::new(ExecErrorCode::OutputTooLarge.as_str()).fix("exec.print_less"));
            }
            // Whole lines only, so that redaction sees a secret in one piece.
            if let Some(end) = stdout[said..].iter().rposition(|byte| matches!(byte, b'\n' | b'\r')) {
                self.say(step, &stdout[said..=said + end]);
                said += end + 1;
            }
        }
        self.say(step, &stdout[said..]);
        let end = stream.ended.await.unwrap_or_default();
        self.say(step, &end.stderr);
        Ok(CommandOutput { stdout, stderr: end.stderr, status: end.status })
    }

    fn say(&self, step: usize, bytes: &[u8]) {
        if !bytes.is_empty() {
            (self.report)(Seen::Output(step, shown(bytes)));
        }
    }
}

/// Server text as it may be on screen: secrets replaced, nothing that moves the cursor or hides characters.
pub(crate) fn shown(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes).replace('\r', "\n");
    let plain: String = text
        .chars()
        .filter(|&c| {
            c == '\n'
                || c == '\t'
                || !(c.is_control()
                    || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        })
        .collect();
    redact_text(&plain).text
}

#[async_trait]
impl Exec for Observed {
    async fn run_with_input(&self, command: &Command, input: &[u8]) -> Result<CommandOutput, ExecError> {
        // Only the blueprint's own commands are shell lines; the engine also reads /etc/os-release.
        let (Invocation::Shell(line), Some((step, stage))) = (&command.invocation, self.current()) else {
            return self.inner.run_with_input(command, input).await;
        };
        if stage == Stage::Check {
            if self.stop.load(Ordering::Relaxed) {
                return Err(Error::new(STOPPED));
            }
            (self.report)(Seen::Started(step));
        }
        let prompt = if command.privilege == Privilege::Root { '#' } else { '$' };
        (self.report)(Seen::Output(step, format!("{prompt} {line}\n")));
        let output = self.streamed(command, input, step).await?;
        if let Some(status) = output.status {
            (self.report)(Seen::Output(step, format!("[exit {status}]\n")));
        }
        self.advance(step, stage, output.status == Some(0));
        Ok(output)
    }
}
