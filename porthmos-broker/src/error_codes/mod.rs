use porthmos_error::Error;

use crate::{ArgumentError, BrokerError, SinkError, ToolError};

impl From<ArgumentError> for Error {
    fn from(error: ArgumentError) -> Self {
        let code = match error {
            ArgumentError::NotAnObject => "arguments.not_an_object",
            ArgumentError::Unknown(_) => "arguments.unknown",
            ArgumentError::Missing(_) => "arguments.missing",
            ArgumentError::Invalid(_) => "arguments.invalid",
        };
        Error::new(code).cause(error)
    }
}

impl From<BrokerError> for Error {
    fn from(error: BrokerError) -> Self {
        let code = match error {
            BrokerError::BadArguments(arguments) => return arguments.into(),
            BrokerError::Denied(reason) => return Error::new("broker.denied").cause(reason.as_str()),
            BrokerError::Failed(reason) => return Error::new("broker.failed").cause(reason),
            BrokerError::UnknownTool => "broker.unknown_tool",
            BrokerError::Unsupported => "broker.unsupported",
            BrokerError::Declined => "broker.declined",
            BrokerError::AuditUnavailable => "broker.audit_unavailable",
            BrokerError::AuditWriteFailed => "broker.audit_write_failed",
            BrokerError::TimedOut => "broker.timed_out",
            BrokerError::Cancelled => "broker.cancelled",
            BrokerError::Withheld => "broker.withheld",
            BrokerError::OutcomeUnknown => "broker.outcome_unknown",
        };
        Error::new(code)
    }
}

impl From<ToolError> for Error {
    fn from(error: ToolError) -> Self {
        match error {
            ToolError::Withheld => Error::new("tool.withheld"),
            ToolError::Failed(reason) => Error::new("tool.failed").cause(reason),
        }
    }
}

impl From<SinkError> for Error {
    fn from(_: SinkError) -> Self {
        Error::new("audit.write_failed")
    }
}

#[cfg(test)]
mod tests;
