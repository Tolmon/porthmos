//! The transfer engine: planning a copy, resolving name conflicts, the queue and moving the bytes.
//!
//! It has no iced and no translated text; `porthmos-core` drives it and re-exports it as `porthmos_core::transfer`.

pub mod conflicts;
pub mod execute;
pub mod job;
pub mod limit;
pub mod names;
pub mod plan;
pub mod queue;
pub mod rows;
pub mod snapshot;

pub use execute::{Executed, TransferOutcome, execute as run, execute_preserving};
pub use job::{Direction, JobStatus, TransferJob};
use porthmos_kernel::Message;
pub use queue::{RowChange, TransferQueue};
pub use snapshot::{ActiveJob, TransferSnapshot};
