use porthmos_core::Error;

use crate::native::NativeError;

fn parts(error: impl Into<Error>) -> (String, Option<String>, String) {
    let error = error.into();
    (error.code.into_owned(), error.cause, error.affects)
}

#[test]
fn a_failed_drag_keeps_the_text() {
    let failed = NativeError("no button".to_string());
    assert_eq!(parts(failed), ("drag.failed".to_string(), Some("no button".to_string()), String::new()));
}
