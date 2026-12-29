//! The transfer commands driven through the whole engine.

mod moves {
    mod tests;
}
mod pause {
    mod tests;
}
mod saved_transfers {
    mod tests;
}
mod sync {
    mod tests;
}
mod transfer {
    mod tests;
}

/// The names the transfer tests use.
pub(crate) mod prelude {
    pub(crate) use std::collections::HashSet;

    pub(crate) use porthmos_transfers::{
        feature::{ID, MoveBatch, TransferEvent, UNFINISHED_PROGRESS_SAVE},
        plan::DirectoryPlan,
    };
    pub(crate) use porthmos_vfs::Entry;

    pub(crate) use crate::{
        Severity,
        engine::{ConflictReview, Event, Internal, Location, PlanningScan},
        sync::{SyncAction, SyncOptions, SyncPlan},
        tasks::Scope,
        transfer::{Direction, JobStatus, TransferOutcome, rows::RowKind},
    };
}
