//! The transfer engine: planning a copy, comparing folders for sync, resolving name conflicts, the queue and moving the bytes.
//!
//! It has no iced; translated text comes from `porthmos-i18n`, and `porthmos-core` drives it and re-exports it.

pub mod conflicts;
pub mod execute;
pub mod feature;
pub mod folder_compare;
pub mod history;
pub mod job;
pub mod limit;
pub mod moves;
pub mod names;
pub mod plan;
pub mod queue;
pub mod quit;
pub mod rows;
pub mod saved;
pub mod session;
pub mod snapshot;
pub mod sync;

pub use execute::{Executed, TransferOutcome, execute as run, execute_preserving};
pub use job::{Direction, JobStatus, TransferJob};
use porthmos_kernel::Message;
pub use queue::{RowChange, TransferQueue};
pub use snapshot::{ActiveJob, TransferSnapshot};
