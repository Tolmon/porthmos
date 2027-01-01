//! What every feature needs and no feature owns. It depends on no other Porthmos crate and not on `iced`.

pub mod feature;
pub mod message;
mod report;
mod severity;
pub mod tasks;
#[cfg(any(test, feature = "testing"))]
pub mod testing;

pub use feature::{
    AppTrail, Context, Envelope, Feature, FeatureId, Features, Forward, OpenSession, Outbox, Services, Session,
    SettingsSection, Step, Summary, Trail,
};
pub use message::Message;
pub use report::{Notice, Reporter};
pub use severity::Severity;

pub type SessionId = u64;

/// A side of the file view: this computer, or the server of a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Location {
    Local,
    Session(SessionId),
}

/// Which preview a task serves. It sits here only because `tasks::Scope` names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PreviewSlot {
    Tool,
    Pane,
}
