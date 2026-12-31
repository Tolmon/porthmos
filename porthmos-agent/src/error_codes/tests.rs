use porthmos_error::Error;

use crate::AgentError;

#[test]
fn agent_errors_have_codes() {
    assert_eq!(Error::from(AgentError::Busy).code, "agent.busy");
    assert_eq!(Error::from(AgentError::EmptyModel).code, "agent.empty_model");
}
