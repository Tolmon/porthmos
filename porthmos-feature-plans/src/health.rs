//! What is looked at between two waves of a rollout: the server still answers, the approved verify commands still
//! pass, and no systemd unit has failed that had not before. Nothing here changes or undoes anything.

use std::{
    collections::BTreeSet,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use porthmos_blueprint::Blueprint;
use porthmos_exec::{Command, CommandOutput, Exec, Privilege};

use crate::observe::shown;

/// The code of the problem that stops a rollout at an unhealthy wave.
pub const UNHEALTHY: &str = "plans.unhealthy";
/// Lists the failed units; a server without systemd has none to list.
pub const FAILED_UNITS: &str = "[ ! -d /run/systemd/system ] || systemctl list-units --state=failed --plain \
                                --no-legend --no-pager --full";
const LIMIT: Duration = Duration::from_secs(60);
/// The most failed units read from one server, and the longest name of one.
const MOST_UNITS: usize = 1000;
const LONGEST_NAME: usize = 256;

pub(crate) type Baseline = BTreeSet<String>;

/// Why a server of a finished wave does not pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unhealthy {
    /// A command got no answer.
    NoAnswer,
    /// The verify command of this step (counted from 0, within the server's steps) no longer passes.
    Verify(usize),
    /// Units that have failed since before the plan first changed the server.
    Units(Vec<String>),
    /// The failed units could not be read, now or before.
    UnitsUnread,
}

async fn run(exec: &dyn Exec, line: &str, root: bool) -> Option<CommandOutput> {
    let privilege = if root { Privilege::Root } else { Privilege::Normal };
    let command = Command::shell(line).privilege(privilege);
    let output = tokio::time::timeout(LIMIT, exec.run(&command)).await.ok()?.ok()?;
    output.status.is_some().then_some(output)
}

/// The names only, as they may be shown.
fn units(output: &[u8]) -> Baseline {
    let text = String::from_utf8_lossy(output);
    let names = text.lines().filter_map(|line| line.split_whitespace().next()).take(MOST_UNITS);
    names.map(|name| shown(name.as_bytes()).chars().take(LONGEST_NAME).collect()).collect()
}

pub(crate) async fn failed_units(exec: &dyn Exec) -> Result<Baseline, Unhealthy> {
    let output = run(exec, FAILED_UNITS, false).await.ok_or(Unhealthy::NoAnswer)?;
    if output.status != Some(0) {
        return Err(Unhealthy::UnitsUnread);
    }
    Ok(units(&output.stdout))
}

/// `None` when the server passes, or when a stop ended the check first.
pub(crate) async fn check(
    exec: &dyn Exec, blueprint: &Blueprint, before: Option<&Baseline>, stop: &AtomicBool,
) -> Option<Unhealthy> {
    for (at, step) in blueprint.steps().iter().enumerate() {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        match run(exec, &step.verify, step.root).await {
            None => return Some(Unhealthy::NoAnswer),
            Some(output) if output.status != Some(0) => return Some(Unhealthy::Verify(at)),
            Some(_) => {}
        }
    }
    let now = match failed_units(exec).await {
        Ok(now) => now,
        Err(why) => return Some(why),
    };
    let Some(before) = before else {
        return Some(Unhealthy::UnitsUnread);
    };
    let new: Vec<String> = now.difference(before).cloned().collect();
    (!new.is_empty()).then_some(Unhealthy::Units(new))
}
