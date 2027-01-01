//! Plans, engine half: what a blueprint would change on a server, run only as approved.
//!
//! Nothing of the file runs before [`PlanCommand::Check`], which is the approval of its checks, and nothing
//! changes before [`PlanCommand::Apply`], which runs the very plan that was shown, on the same connections.

pub mod cluster;
mod health;
pub mod manifest;
mod observe;
mod run;

use porthmos_kernel::FeatureId;

pub use cluster::{Node, Part};
pub use health::{FAILED_UNITS, UNHEALTHY, Unhealthy};
pub use porthmos_blueprint::{BUILT_IN, Blueprint, MAX_BYTES, Step};
pub use run::PlansFeature;

pub const ID: FeatureId = FeatureId("plans");

/// What the desktop asks the engine half to do. `run` names one plan, so a late answer or a stale button cannot
/// approve another.
pub enum PlanCommand {
    /// The person has read every check and allowed them: run them and find out what is needed. The parts run in
    /// order, each on its own server: one for a blueprint, more for a cluster (see [`cluster::cluster`]).
    ///
    /// With `wave`, the parts are a rollout: independent servers taken that many at a time, side by side. A wave
    /// that fails, or a stop, keeps every later wave from starting. So does a finished wave whose servers do not
    /// pass the health check (see [`Unhealthy`]); with `pause`, a wave that passes waits for [`Self::Continue`].
    Check { run: u64, parts: Vec<Part>, wave: Option<usize>, pause: bool },
    /// The person approved the plan: run its needed steps. Also the retry after a failure.
    Apply { run: u64 },
    /// The person allows the next wave of a paused rollout; the last one is checked again first.
    Continue { run: u64 },
    /// The person approved the reverse commands of the steps that changed.
    Revert { run: u64 },
    /// Do not start another step. Ends a paused rollout.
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
    /// A wave of a rollout passed its health check and the next one waits for the person.
    Paused,
    /// Every step is done and verified.
    Done,
    Failed,
    Reverting,
    Reverted,
}

impl Phase {
    pub fn busy(self) -> bool {
        matches!(self, Phase::Checking | Phase::Applying | Phase::Paused | Phase::Reverting)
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
    /// The first server's: for a cluster, the k3s server's.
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
    /// The cluster's nodes, listed once every step is in place; `None` before that and for a single server,
    /// empty when they could not be listed.
    pub nodes: Option<Vec<Node>>,
    /// How many servers of a rollout the approved run has finished.
    pub ran: usize,
    /// The servers of the last wave that did not pass its health check, by their place among the parts.
    pub unhealthy: Vec<(usize, Unhealthy)>,
    pub problem: Option<Problem>,
}
