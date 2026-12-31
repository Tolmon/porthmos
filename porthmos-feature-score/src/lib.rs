//! Security score, engine half: look at open ports, SSH settings and certificates of a server and say what was
//! found and what could not be read. Read only: no command here changes a server, and none takes a value from
//! outside this crate.

mod feature;
mod report;
mod scan;

use porthmos_kernel::FeatureId;

pub use feature::ScoreFeature;
pub use report::{Area, AreaReport, Finding, Job, Problem, Reason, Report, Schedule, Severity, State, Tool};
pub use scan::{Certificate, Expiry, Inventory, Listener, Part, inventory};

pub const ID: FeatureId = FeatureId("score");

/// What the desktop asks the engine half to do.
pub enum ScoreCommand {
    /// Check a connection. `run` names the request, so a late answer is told apart.
    Check { run: u64, connection: String },
    /// The end of a check (sent by the feature to itself).
    Checked(Box<Scored>),
}

/// The answer to [`ScoreCommand::Check`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scored {
    pub run: u64,
    pub result: Result<Report, Refusal>,
}

/// Why there is no report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    NotConnected,
    NotLinux,
    /// Nothing the server answered could be read.
    Unreadable,
}
