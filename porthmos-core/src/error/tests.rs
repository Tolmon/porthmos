use porthmos_vfs::{ErrorKind, ProtocolError};

use super::*;

#[test]
fn user_message_formats_context_and_error_on_separate_lines() {
    let err = anyhow::anyhow!("connection timed out");
    assert_eq!(
        user_message("Unable to connect to production", &err),
        "Unable to connect to production:\nconnection timed out"
    );
}

fn failure(kind: ErrorKind) -> ProtocolError {
    ProtocolError::new(kind, "detail")
}

#[test]
fn connect_failures_keep_their_established_wording() {
    assert_eq!(
        connect_failure_message(&failure(ErrorKind::Connect), "web", "SFTP"),
        "Unable to connect to web:\ndetail"
    );
    assert_eq!(
        connect_failure_message(&failure(ErrorKind::Auth), "web", "SFTP"),
        "Authentication error for web:\ndetail"
    );
    assert_eq!(
        connect_failure_message(&failure(ErrorKind::AuthRejected), "web", "SFTP"),
        "Authentication failed for web"
    );
    assert_eq!(
        connect_failure_message(&failure(ErrorKind::SessionStart), "web", "SFTP"),
        "Connected to web but failed to start SFTP:\ndetail"
    );
    assert_eq!(connect_failure_message(&failure(ErrorKind::Cancelled), "web", "SFTP"), "Connection cancelled");
    assert_eq!(connect_failure_message(&failure(ErrorKind::Other), "web", "SFTP"), "Unable to connect to web:\ndetail");
}

fn through_a_library(error: std::io::Error) -> ProtocolError {
    let chained = anyhow::Error::from(error).context("transport");
    ProtocolError::new(ErrorKind::Connect, chained.reallocate_into_boxed_dyn_error_without_backtrace())
}

#[test]
fn common_network_failures_are_said_in_plain_words() {
    use std::io;
    for (error, key) in [
        (io::Error::from(io::ErrorKind::ConnectionRefused), "connection.refused"),
        (io::Error::from(io::ErrorKind::TimedOut), "connection.timed_out"),
        (io::Error::from(io::ErrorKind::HostUnreachable), "connection.unreachable"),
        (io::Error::from(io::ErrorKind::NetworkUnreachable), "connection.unreachable"),
        (
            io::Error::other("failed to lookup address information: Name or service not known"),
            "connection.unknown_host",
        ),
    ] {
        let message = connect_failure_message(&through_a_library(error), "web", "SFTP");

        assert_eq!(message.summary(), "Unable to connect to web");
        assert_eq!(message.cause(), Some(crate::i18n::text(key).as_str()), "{key}");
    }
}

#[tokio::test]
async fn every_protocol_says_a_closed_port_in_plain_words() {
    struct Silent;
    #[porthmos_vfs::async_trait]
    impl porthmos_protocol::Prompter for Silent {
        async fn ask(&mut self, _: porthmos_protocol::Question) -> Option<porthmos_protocol::Answer> {
            None
        }
    }
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let folder = tempfile::tempdir().unwrap();
    let paths = crate::paths::Paths::in_dir(folder.path());
    let mut raw = Vec::new();
    for protocol in crate::builtin_protocols(&paths) {
        let target = porthmos_protocol::Target {
            name: "web".to_string(),
            host: "127.0.0.1".to_string(),
            port,
            username: "me".to_string(),
            password: Some("secret".to_string()),
            options: [("secret_access_key", "secret"), ("tls", "none")]
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .into(),
        };
        let Err(error) = protocol.connect(&target, &mut Silent).await else {
            panic!("{} connected to a closed port", protocol.id());
        };
        let message = connect_failure_message(&error, "web", protocol.display_name());
        if message.cause() != Some(crate::i18n::text("connection.refused").as_str()) {
            raw.push(format!("{}: {message}", protocol.id()));
        }
    }
    assert!(raw.is_empty(), "{raw:#?}");
}

mod error_codes {
    use porthmos_error::Error;
    use porthmos_vfs::{ErrorKind, ProtocolError};

    use crate::{config::snippets::SnippetsError, error::protocol_error, import::ImportError, secrets::SecretError};

    fn parts(error: Error) -> (String, Option<String>) {
        (error.code.into_owned(), error.cause)
    }

    fn expected(code: &str, cause: Option<&str>) -> (String, Option<String>) {
        (code.to_string(), cause.map(str::to_string))
    }

    fn failed(kind: ErrorKind, text: &str) -> (String, Option<String>) {
        parts(protocol_error(&ProtocolError::new(kind, text.to_string())))
    }

    #[test]
    fn each_protocol_error_kind_has_a_code() {
        let cases = [
            (ErrorKind::Connect, "connection.unable"),
            (ErrorKind::Auth, "connection.auth_error"),
            (ErrorKind::SessionStart, "connection.session_start"),
            (ErrorKind::Cancelled, "connection.cancelled"),
            (ErrorKind::NotFound, "file.not_found"),
            (ErrorKind::PermissionDenied, "file.permission_denied"),
            (ErrorKind::Unsupported, "operation.unsupported"),
            (ErrorKind::Other, "operation.failed"),
        ];
        for (kind, code) in cases {
            assert_eq!(failed(kind, "boom"), expected(code, Some("boom")));
        }
    }

    #[test]
    fn a_rejected_sign_in_carries_no_cause_as_on_screen() {
        assert_eq!(failed(ErrorKind::AuthRejected, "server text"), expected("connection.auth_failed", None));
    }

    #[test]
    fn a_known_network_failure_keeps_its_own_code() {
        let refused = std::io::Error::from(std::io::ErrorKind::ConnectionRefused);
        let error = protocol_error(&ProtocolError::new(ErrorKind::Connect, refused));
        assert_eq!(error.code, "connection.refused");
    }

    #[test]
    fn secret_snippet_and_import_errors_have_codes() {
        assert_eq!(parts(SecretError::TimedOut.into()), expected("secrets.timed_out", None));
        assert_eq!(parts(SecretError::Backend("locked".into()).into()), expected("secrets.backend", Some("locked")));
        assert_eq!(parts(SnippetsError::Duplicate.into()), expected("snippets.duplicate", None));
        assert_eq!(parts(SnippetsError::Full.into()), expected("snippets.full", None));
        assert_eq!(parts(SnippetsError::Protected.into()), expected("snippets.protected", None));
        let empty = SnippetsError::Invalid(crate::config::snippets::SnippetProblem::EmptyName);
        assert_eq!(parts(empty.into()), expected("snippets.invalid", Some("EmptyName")));
        assert_eq!(parts(ImportError::TooLarge.into()), expected("import.too_large", None));
        assert_eq!(parts(ImportError::Unreadable("bad".into()).into()), expected("import.unreadable", Some("bad")));
        assert_eq!(parts(ImportError::WrongFormat("k").into()), expected("import.wrong_format", Some("k")));
    }
}
