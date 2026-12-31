use std::collections::BTreeMap;

use porthmos_broker::{Grant, Mode};
pub use porthmos_broker::{Grant as AgentPolicy, mode_word, parse_mode, stricter};
pub use porthmos_connections::{MAX_POLICY_NAME_CHARS, policy_name};

pub type AgentPolicies = BTreeMap<String, Grant>;

pub fn mode_ceiling(policies: &AgentPolicies, assigned: Option<&str>) -> Mode {
    match assigned {
        None => Mode::Allow,
        Some(name) => policies.get(name).map_or(Mode::Ask, |policy| policy.mode),
    }
}

#[cfg(test)]
mod tests;
