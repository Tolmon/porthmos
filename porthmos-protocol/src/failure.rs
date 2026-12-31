use porthmos_exec::{ExecError, ExecErrorCode};
use porthmos_vfs::{ErrorKind, ProtocolError};

/// What a failed command is told to the user as, and the kind the engine branches on.
pub fn exec_failure(error: ExecError) -> ProtocolError {
    use ExecErrorCode::*;
    let (kind, text) = match ExecErrorCode::of(&error) {
        Some(NotRun) => (ErrorKind::Other, "the server did not run the command".to_string()),
        Some(OutputTooLarge) => (ErrorKind::Other, "the command printed too much output".to_string()),
        Some(SshChannelFailed | IoFailed) => {
            (ErrorKind::Other, error.cause.clone().unwrap_or_else(|| error.to_string()))
        }
        Some(StreamUnsupported) => (ErrorKind::Unsupported, "this connection can't follow a command".to_string()),
        Some(SinkUnsupported) => (ErrorKind::Unsupported, "this connection can't send data to a command".to_string()),
        Some(RootUnsupported) => (ErrorKind::Unsupported, error.to_string()),
        Some(NotFound | SpawnFailed) | None => (ErrorKind::Other, error.to_string()),
    };
    ProtocolError::new(kind, text)
}

#[cfg(test)]
mod tests {
    use porthmos_error::Error;

    use super::*;

    #[test]
    fn errors_keep_their_text_and_kind() {
        let cases = [
            (Error::new("exec.not_run"), ErrorKind::Other, "the server did not run the command"),
            (Error::new("exec.output_too_large"), ErrorKind::Other, "the command printed too much output"),
            (Error::new("exec.ssh_channel_failed").cause("channel refused"), ErrorKind::Other, "channel refused"),
            (Error::new("exec.io_failed").cause("broken pipe"), ErrorKind::Other, "broken pipe"),
            (Error::new("exec.stream_unsupported"), ErrorKind::Unsupported, "this connection can't follow a command"),
            (
                Error::new("exec.sink_unsupported"),
                ErrorKind::Unsupported,
                "this connection can't send data to a command",
            ),
            (Error::new("exec.root_unsupported"), ErrorKind::Unsupported, "exec.root_unsupported"),
            (Error::new("exec.new_code").affects("ls"), ErrorKind::Other, "exec.new_code (ls)"),
        ];
        for (error, kind, text) in cases {
            let failed = exec_failure(error);
            assert_eq!(failed.kind(), kind, "{text}");
            assert!(failed.to_string().contains(text), "{failed} should contain {text}");
        }
    }
}
