//! Moving the bytes of one file from one file system to another, at most as fast as the speed limit allows.
//!
//! It sits below the feature crates, so transfers and external editing copy the same way.

pub mod execute;
pub mod limit;

pub use execute::{Executed, TransferOutcome, execute as run, execute_preserving};
