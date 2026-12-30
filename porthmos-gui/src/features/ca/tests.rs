use porthmos_core::Passphrase;

use super::*;
use crate::features::Effect;

fn shell(open: &[&str]) -> Shell<'static, Modal> {
    let open: Vec<String> = open.iter().map(ToString::to_string).collect();
    Shell::new(open.clone(), open.first().cloned(), &[])
}

#[test]
fn trust_needs_an_open_connection() {
    let mut certificates = Certificates::default();
    let mut none = shell(&[]);
    let _ = certificates.update(&mut none, Message::Open(Kind::Trust));
    assert!(certificates.draft.is_none());
    let mut some = shell(&["web"]);
    let _ = certificates.update(&mut some, Message::Open(Kind::Trust));
    assert_eq!(certificates.draft.map(|draft| draft.connection), Some("web".to_string()));
}

#[test]
fn a_dialog_is_refused_until_it_is_complete_and_forgets_what_was_typed() {
    let mut certificates = Certificates::default();
    let mut shell = shell(&[]);
    let _ = certificates.update(&mut shell, Message::Open(Kind::Issue));
    assert!(certificates.modal_refuses(&mut Modal));
    let typed = Change::Passphrase(Passphrase::new("secret".to_string()));
    let _ = certificates.update(&mut shell, Message::Draft(typed));
    assert!(!certificates.modal_refuses(&mut Modal));
    let _ = certificates.modal_accepted(&mut shell, Modal);
    assert!(certificates.draft.is_none());
    let effects = shell.into_effects(|modal| modal);
    assert!(matches!(effects.last(), Some(Effect::Command(Command::Feature(_)))));
}
