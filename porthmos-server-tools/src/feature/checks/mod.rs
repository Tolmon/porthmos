use porthmos_exec::{Command, Exec};
use porthmos_kernel::{Context, SessionId, tasks::Scope};
use porthmos_monitor::{Check, CheckOutcome, SHELL_COMMAND, check_script, parse_check};
use porthmos_protocol::exec_failure;
use std::{sync::Arc, time::Duration};
use tokio::time::timeout;

use super::{Output, ServerTools, TaskEvent, emit, is_open, runner, send};
use crate::{fetch::first_line, i18n};

const CHECK_TIMEOUT: Duration = Duration::from_secs(20);

async fn run(runner: Arc<dyn Exec>, check: &Check) -> CheckOutcome {
    let ran =
        timeout(CHECK_TIMEOUT, runner.run_with_input(&Command::shell(SHELL_COMMAND), check_script(check).as_bytes()))
            .await;
    match ran {
        Err(_) => CheckOutcome::Failed(i18n::text("monitor.reason_timeout")),
        Ok(Err(error)) => CheckOutcome::Failed(exec_failure(error).to_string()),
        Ok(Ok(output)) => parse_check(check, &output.stdout).unwrap_or_else(|| {
            CheckOutcome::Failed(first_line(&output.stderr).unwrap_or_else(|| i18n::text("ports.reason_unreadable")))
        }),
    }
}

impl ServerTools {
    pub(super) fn check_connectivity(&mut self, context: &Context<'_>, session: SessionId, check: Check) {
        if !is_open(context, session) {
            return;
        }
        let Some(runner) = runner(context, session) else {
            let outcome = CheckOutcome::Failed(i18n::text("ports.unavailable_no_runner"));
            emit(context, Output::Connectivity { session, check, outcome });
            return;
        };
        let Some(generation) = self.check_run.begin(session) else {
            return;
        };
        let outbox = context.outbox();
        context.tasks().spawn("connectivity-check", Scope::Session(session), move |_| async move {
            let outcome = run(runner, &check).await;
            send(&outbox, TaskEvent::Connectivity { session, generation, check, outcome });
        });
    }

    pub(super) fn connectivity_checked(
        &mut self, context: &Context<'_>, session: SessionId, generation: u64, check: Check, outcome: CheckOutcome,
    ) {
        if self.check_run.finish(session, generation).is_some() {
            emit(context, Output::Connectivity { session, check, outcome });
        }
    }
}

#[cfg(test)]
mod tests;
