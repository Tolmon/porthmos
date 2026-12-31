use porthmos_error::Error;
use porthmos_exec::{Command, CommandOutput, ExecError, FakeExec, Invocation};

/// What a command says: the input it was fed, or the line itself when there was none.
fn text(command: &Command, input: &[u8]) -> String {
    if input.is_empty() { line(command) } else { String::from_utf8_lossy(input).into_owned() }
}

fn line(command: &Command) -> String {
    match &command.invocation {
        Invocation::Shell(line) => line.clone(),
        Invocation::Program { program, args } => {
            std::iter::once(program).chain(args).cloned().collect::<Vec<_>>().join(" ")
        }
    }
}

/// A `FakeExec`'s calls as the text of each, which is what most tests assert on.
pub trait Recorded {
    /// Per call: the script sent on standard input, or the command line when nothing was sent.
    fn commands(&self) -> Vec<String>;
    /// Per call: the command line.
    fn shells(&self) -> Vec<String>;
    fn respond_to_text(&self, responder: impl Fn(&str) -> Result<CommandOutput, ExecError> + Send + Sync + 'static);
}

impl Recorded for FakeExec {
    fn commands(&self) -> Vec<String> {
        self.calls().iter().map(|call| text(&call.command, &call.input)).collect()
    }

    fn shells(&self) -> Vec<String> {
        self.calls().iter().map(|call| line(&call.command)).collect()
    }

    fn respond_to_text(&self, responder: impl Fn(&str) -> Result<CommandOutput, ExecError> + Send + Sync + 'static) {
        self.respond_with_input(move |command, input| responder(&text(command, input)));
    }
}

/// The failure a real backend reports when the channel breaks; `exec_failure` gives back `cause`.
pub fn exec_error(cause: &str) -> ExecError {
    Error::new("exec.io_failed").cause(cause)
}
