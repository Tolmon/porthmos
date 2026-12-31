use porthmos_core::Passphrase;
use porthmos_core::profiles::{ConnectionEntry, ConnectionSource};

use super::*;
use crate::features::Effect;
use crate::theme::{ThemeSettings, palette_for};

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

#[test]
fn using_the_certificate_sets_both_files_on_a_saved_connection() {
    let entries = [ConnectionEntry {
        name: "web".to_string(),
        protocol: "sftp".to_string(),
        host: "example.test".to_string(),
        port: 22,
        username: "ada".to_string(),
        password: None,
        options: Default::default(),
        group: None,
        tags: Vec::new(),
        saved_password: false,
        in_keyring: Vec::new(),
        environment: None,
        local_model_only: false,
        color: None,
        source: ConnectionSource::Profile,
        policy: Default::default(),
    }];
    let mut certificates = Certificates::default();
    certificates.state.identity_file = "/ca/key".to_string();
    certificates.state.certificate_file = "/ca/key-cert.pub".to_string();
    let mut shell: Shell<'_, Modal> = Shell::new(Vec::new(), None, &entries);
    let _ = certificates.update(&mut shell, Message::Open(Kind::Use));
    assert!(!certificates.modal_refuses(&mut Modal));
    let _ = certificates.modal_accepted(&mut shell, Modal);
    let sent = Command::SetConnectionCertificate {
        connection: "web".to_string(),
        identity_file: "/ca/key".to_string(),
        certificate_file: "/ca/key-cert.pub".to_string(),
    };
    assert_eq!(shell.into_effects(|modal| modal).last(), Some(&Effect::Command(sent)));
}

#[test]
fn revoking_is_cautious_shows_where_it_goes_and_is_not_sent_by_enter() {
    let mut certificates = Certificates::default();
    certificates.state.servers = vec!["web (web.test)".to_string()];
    let mut shell = shell(&[]);
    let _ = certificates.update(&mut shell, Message::Open(Kind::Revoke));
    assert_eq!(certificates.draft.as_ref().map(|draft| draft.servers.len()), Some(1));
    let palette = palette_for(&ThemeSettings::default());
    assert!(certificates.modal(&Modal, &palette).is_some_and(|content| content.cautious));
    let _ = certificates.update(&mut shell, Message::Submit);
    assert!(shell.into_effects(|modal| modal).iter().all(|effect| !matches!(effect, Effect::AcceptModal)));
}
