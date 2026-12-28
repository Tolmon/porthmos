use porthmos_error::Error;

use crate::AgentError;

impl From<AgentError> for Error {
    fn from(error: AgentError) -> Self {
        Error::new(match error {
            AgentError::Busy => "agent.busy",
            AgentError::EmptyModel => "agent.empty_model",
        })
    }
}

#[cfg(test)]
mod tests;
