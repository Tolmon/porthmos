use porthmos_error::Error;

use crate::native::NativeError;
use crate::shortcuts::{Action, AssignError};

fn parts(error: impl Into<Error>) -> (String, Option<String>, String) {
    let error = error.into();
    (error.code.into_owned(), error.cause, error.affects)
}

#[test]
fn a_failed_drag_keeps_the_text() {
    let failed = NativeError("no button".to_string());
    assert_eq!(parts(failed), ("drag.failed".to_string(), Some("no button".to_string()), String::new()));
}

#[test]
fn a_refused_shortcut_names_the_action_that_holds_it() {
    assert_eq!(parts(AssignError::Reserved), ("shortcut.reserved".to_string(), None, String::new()));
    let used = AssignError::UsedBy(Action::Search);
    let owner = format!("shortcut {}", Action::Search.name());
    assert_eq!(parts(used), ("shortcut.used".to_string(), None, owner));
}
