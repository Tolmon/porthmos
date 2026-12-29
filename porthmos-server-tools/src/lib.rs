//! The tools that look at and act on a server: listening ports, services and connectivity checks.
//!
//! It has no iced; translated text comes from `porthmos-i18n`, and `porthmos-core` drives it and re-exports it.

pub mod feature;
pub mod fetch;

pub use feature::{ID, Output, PortsState, Request, ServerTools, ServicesState};

use porthmos_i18n as i18n;
