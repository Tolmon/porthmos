mod agent;
mod audit;
mod bookmarks;
mod checks;
mod connect;
mod containers;
mod count;
mod docker;
mod edit;
mod fetch;
mod fs;
mod health;
mod history;
mod import;
mod keys;
mod last_used;
mod logs;
mod monitor;
mod ports;
mod preview;
mod profiles;
mod properties;
mod reconnect;
mod reopen;
mod search;
mod secrets;
mod services;
mod snippets;
mod speed_limit;
mod test_connection;
mod tools;
mod ui_state;
mod update;

use std::fmt::Display;

pub(crate) use agent::{AgentRun, DeskAction, KeyedProvider, Question};
pub(crate) use containers::ContainersUpdate;
pub(crate) use edit::{EditEvent, EditState};
pub(crate) use fetch::{FAILURES_BEFORE_NOTICE, Fetches, first_line, run_change, run_change_within};
pub(crate) use history::HistoryLog;
pub(crate) use import::ImportState;
pub(crate) use last_used::LastUsedLog;
pub(crate) use logs::LogsRun;
pub(crate) use monitor::{MonitorRun, MonitorUpdate};
pub(crate) use ports::PortsUpdate;
pub(crate) use preview::PreviewSlots;
#[cfg(test)]
pub(crate) use profiles::SecretOwner;
pub(crate) use profiles::{KeyringDone, KeyringState};
pub(crate) use properties::PropertiesState;
pub(crate) use reconnect::ReconnectState;
pub(crate) use reopen::ReopenState;
pub(crate) use services::ServicesUpdate;
pub(crate) use snippets::SnippetRun;
pub(crate) use tools::ToolRun;
pub(crate) use ui_state::StateGuard;
pub(crate) use update::UpdateEngine;

use super::Location;
use crate::{Message, failure_report};

fn failure_message(location: Location, context: impl AsRef<str>, err: &dyn Display) -> Message {
    match location {
        Location::Local => Message::new(err.to_string()),
        Location::Session(_) => failure_report(context, err),
    }
}
