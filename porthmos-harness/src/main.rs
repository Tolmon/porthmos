//! `porthmos-harness [--vm image.qcow2] [blueprint.toml]`: provisions a throwaway Debian container (or a
//! virtual machine from a cloud image), runs the blueprint twice over SSH and fails unless the first run
//! changes something and the second nothing, and a new SSH login still works.

mod machine;
mod remote;

use std::process::ExitCode;

use blueprint_exec::{Command, Exec};
use porthmos_blueprint::{Blueprint, Checks, Outcome, Report, apply, plan};

const SAMPLE: &str = include_str!("../sample.toml");

#[tokio::main]
async fn main() -> ExitCode {
    match harness().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("failed: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn harness() -> Result<(), String> {
    let mut args = std::env::args_os().skip(1).peekable();
    let image = match args.next_if(|arg| arg == "--vm") {
        Some(_) => Some(args.next().ok_or("--vm needs a cloud image")?),
        None => None,
    };
    let text = match args.next() {
        Some(path) => std::fs::read_to_string(&path).map_err(|error| format!("{path:?}: {error}"))?,
        None => SAMPLE.to_owned(),
    };
    let blueprint = Blueprint::parse(&text).map_err(|error| error.to_string())?;
    let machine = match &image {
        Some(image) => machine::Machine::vm(image.as_ref())?,
        None => machine::Machine::container()?,
    };
    let remote = machine.connect().await?;
    if image.is_some() {
        // cloud-init may still hold the package locks.
        remote.run(&Command::shell("cloud-init status --wait")).await.map_err(|error| error.to_string())?;
    }
    twice(&remote, &blueprint).await?;
    machine.connect().await.map_err(|error| format!("locked out after the runs: {error}"))?;
    println!("ok: a new SSH login still works");
    Ok(())
}

async fn twice(exec: &dyn Exec, blueprint: &Blueprint) -> Result<(), String> {
    let first = run(exec, blueprint, "first").await?;
    if !first.changed() {
        return Err("the first run changed nothing".into());
    }
    if run(exec, blueprint, "second").await?.changed() {
        return Err("the second run changed something".into());
    }
    println!("ok: the first run changed the machine, the second did not");
    Ok(())
}

async fn run(exec: &dyn Exec, blueprint: &Blueprint, name: &str) -> Result<Report, String> {
    let planned = plan(exec, blueprint, Checks::Approved).await.map_err(|error| error.to_string())?;
    let report = apply(exec, &planned).await;
    println!("{name} run:");
    for (id, outcome) in report.outcomes() {
        match outcome {
            Outcome::Failed(error, output) => println!("  {id}: failed: {error}\n{}", output.text()),
            other => println!("  {id}: {other:?}"),
        }
    }
    match report.failure() {
        Some(error) => Err(format!("the {name} run stopped: {error}")),
        None => Ok(report),
    }
}

#[cfg(test)]
mod tests {
    use blueprint_exec::{CommandOutput, FakeExec, Invocation};

    use super::*;

    /// Debian where every command passes, except checks that `missing` says are not done yet.
    fn server(missing: impl Fn() -> bool + Send + Sync + 'static) -> std::sync::Arc<FakeExec> {
        let exec = FakeExec::new();
        // curl: the one step whose check is not also its verify.
        let check = Blueprint::parse(SAMPLE).unwrap().steps()[2].check.clone();
        exec.respond_with(move |command| {
            let failed = matches!(&command.invocation, Invocation::Shell(line) if *line == check && missing());
            Ok(CommandOutput { stdout: b"ID=debian\n".to_vec(), status: Some(failed.into()), ..Default::default() })
        });
        exec
    }

    #[tokio::test]
    async fn only_a_change_then_no_change_passes() {
        let blueprint = Blueprint::parse(SAMPLE).unwrap();
        let verdict = async |missing: Vec<bool>| {
            let answers = std::sync::Mutex::new(missing.into_iter());
            twice(&*server(move || answers.lock().unwrap().next().unwrap_or(false)), &blueprint).await
        };
        // That check is asked by the plan, by apply before the action, and after it.
        assert_eq!(verdict(vec![true, true, false]).await, Ok(()));
        assert_eq!(verdict(vec![]).await, Err("the first run changed nothing".into()));
        let again = verdict(vec![true, true, false, true, true, false]).await;
        assert_eq!(again, Err("the second run changed something".into()));
    }
}
