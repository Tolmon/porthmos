use porthmos_error::Error;

use crate::{ArgumentError, BrokerError, SinkError, ToolError};

fn parts(error: impl Into<Error>) -> (String, Option<String>) {
    let error = error.into();
    (error.code.into_owned(), error.cause)
}

fn code_only(code: &str) -> (String, Option<String>) {
    (code.to_string(), None)
}

fn with_cause(code: &str, cause: &str) -> (String, Option<String>) {
    (code.to_string(), Some(cause.to_string()))
}

#[test]
fn every_broker_error_has_its_own_code() {
    let cases = [
        (BrokerError::UnknownTool, code_only("broker.unknown_tool")),
        (BrokerError::Unsupported, code_only("broker.unsupported")),
        (BrokerError::Declined, code_only("broker.declined")),
        (BrokerError::AuditUnavailable, code_only("broker.audit_unavailable")),
        (BrokerError::AuditWriteFailed, code_only("broker.audit_write_failed")),
        (BrokerError::TimedOut, code_only("broker.timed_out")),
        (BrokerError::Cancelled, code_only("broker.cancelled")),
        (BrokerError::Withheld, code_only("broker.withheld")),
        (BrokerError::OutcomeUnknown, code_only("broker.outcome_unknown")),
        (BrokerError::Failed("boom".into()), with_cause("broker.failed", "boom")),
        (
            BrokerError::BadArguments(ArgumentError::Missing("path".into())),
            with_cause("arguments.missing", "missing argument `path`"),
        ),
    ];
    for (error, expected) in cases {
        assert_eq!(parts(error), expected);
    }
}

#[test]
fn a_denial_keeps_its_reason_as_the_cause() {
    let reason = crate::DenyReason::CommandDenied;
    assert_eq!(parts(BrokerError::Denied(reason)), with_cause("broker.denied", reason.as_str()));
}

#[test]
fn argument_tool_and_audit_errors_have_codes() {
    assert_eq!(parts(ArgumentError::NotAnObject).0, "arguments.not_an_object");
    assert_eq!(parts(ArgumentError::Unknown("x".into())), with_cause("arguments.unknown", "unknown argument `x`"));
    assert_eq!(parts(ArgumentError::Invalid("x".into())), with_cause("arguments.invalid", "invalid argument `x`"));
    assert_eq!(parts(ToolError::Withheld), code_only("tool.withheld"));
    assert_eq!(parts(ToolError::Failed("boom".into())), with_cause("tool.failed", "boom"));
    assert_eq!(parts(SinkError), code_only("audit.write_failed"));
}
