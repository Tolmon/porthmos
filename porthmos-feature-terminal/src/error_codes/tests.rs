use porthmos_error::Error;

use crate::launch::TerminalError;

fn parts(error: impl Into<Error>) -> (String, Option<String>) {
    let error = error.into();
    (error.code.into_owned(), error.cause)
}

#[test]
fn every_terminal_error_has_a_code() {
    assert_eq!(parts(TerminalError::NoneFound), ("terminal.none_found".to_string(), None));
    let failed = TerminalError::Io("read only".to_string());
    assert_eq!(parts(failed), ("terminal.prepare_failed".to_string(), Some("read only".to_string())));
}
