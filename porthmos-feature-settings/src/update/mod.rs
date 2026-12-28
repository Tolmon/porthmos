//! What the frontend does with updates: installing a staged release, the headless command and the header badge.
//! Checking, downloading and the trusted key stay in `porthmos-core`, whose engine runs them.

mod apply;
pub mod badge;
mod exit_line;
mod headless;

#[cfg(all(test, unix))]
mod testing;

pub use apply::{ApplyOutcome, apply_staged_update};
pub use exit_line::ExitLine;
pub use headless::{HeadlessUpdate, run_update};
