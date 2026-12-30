//! Plans, engine half: what a blueprint would change on a server, run only as approved.
//!
//! Nothing of the file runs before [`PlanCommand::Check`], which is the approval of its checks, and nothing
//! changes before [`PlanCommand::Apply`], which runs the very plan that was shown, on the same connection.

mod observe;
mod run;

use porthmos_kernel::FeatureId;

pub use porthmos_blueprint::{Blueprint, MAX_BYTES, Step};
pub use run::PlansFeature;

pub const ID: FeatureId = FeatureId("plans");

/// The blueprint that comes with Porthmos.
/// shortcut: a copy of porthmos-common v0.11.0 `porthmos-blueprint/blueprints/docker-host.toml`, which the crate
/// does not export (it exports `SSH_CA` only). Update both together, or use the crate's text once it has one.
pub const DOCKER_HOST: &str = include_str!("../blueprints/docker-host.toml");

/// What the desktop asks the engine half to do. `run` names one plan, so a late answer or a stale button cannot
/// approve another.
pub enum PlanCommand {
    /// The person has read every check and allowed them: run them and find out what is needed.
    Check { run: u64, connection: String, blueprint: Box<Blueprint> },
    /// The person approved the plan: run its needed steps. Also the retry after a failure.
    Apply { run: u64 },
    /// The person approved the reverse commands of the steps that changed.
    Revert { run: u64 },
    /// Do not start another step.
    Stop { run: u64 },
    /// Progress or the end of a task (sent by the feature to itself).
    Internal(Box<run::Internal>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Checking,
    /// The plan waits for approval.
    Planned,
    Applying,
    /// Every step is done and verified.
    Done,
    Failed,
    Reverting,
    Reverted,
}

impl Phase {
    pub fn busy(self) -> bool {
        matches!(self, Phase::Checking | Phase::Applying | Phase::Reverting)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum StepState {
    #[default]
    Waiting,
    Running,
    /// Its check passed: nothing was run that changes the server.
    Unchanged,
    Changed,
    Failed,
    Reverted,
    /// It changed something and says it cannot be undone.
    Irreversible,
}

/// A failure, for the person only: the output may quote the server, so it is never stored or logged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// The step it stopped at; `None` when the plan itself could not be made.
    pub step: Option<usize>,
    pub code: String,
    pub text: String,
}

impl Problem {
    /// The command may or may not have run to its end.
    pub fn unknown_outcome(&self) -> bool {
        self.code.starts_with("exec.") || self.code == "blueprint.interrupted"
    }

    pub fn stopped(&self) -> bool {
        self.code == observe::STOPPED
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanState {
    pub run: u64,
    pub connection: String,
    pub phase: Phase,
    /// Whether [`PlannedStep::needed`] is known, step by step; empty until the checks ran.
    pub needed: Vec<bool>,
    pub steps: Vec<StepState>,
    /// The commands that ran and what they said, redacted, one string per step.
    pub output: Vec<String>,
    /// The approved plan can be run (again).
    pub can_apply: bool,
    /// There are changes of an approved run to undo.
    pub can_undo: bool,
    pub problem: Option<Problem>,
}
