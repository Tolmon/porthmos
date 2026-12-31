use porthmos_feature_ca::store::{own_device, own_user};

use super::*;

const KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIB9dG4kjRhQTtWTVzd2t27+t0DEHBPW7iOD23TUiYLio offline";

fn typed(kind: Kind, passphrase: &str) -> Draft {
    let mut draft = Draft::new(kind);
    draft.apply(Change::Passphrase(Passphrase::new(passphrase.to_string())));
    draft
}

#[test]
fn a_new_passphrase_is_long_enough_and_typed_twice() {
    let mut draft = typed(Kind::Create, "elevenchars");
    draft.apply(Change::Again(Passphrase::new("elevenchars".to_string())));
    assert!(draft.build().is_err());
    let mut draft = typed(Kind::Create, "twelve chars");
    assert!(draft.build().is_err());
    draft.apply(Change::Again(Passphrase::new("twelve chars".to_string())));
    assert!(matches!(draft.build(), Ok(CaCommand::Create { .. })));
}

#[test]
fn a_certificate_lasts_from_one_hour_to_a_day() {
    let mut draft = typed(Kind::Issue, "x");
    for (hours, accepted) in [("0", false), ("1", true), ("24", true), ("25", false), ("8h", false)] {
        draft.apply(Change::Hours(hours.to_string()));
        assert_eq!(draft.build().is_ok(), accepted, "{hours}");
    }
}

#[test]
fn trust_needs_an_account_and_the_recovery_key() {
    let mut draft = typed(Kind::Trust, "x");
    draft.apply(Change::Account("deploy".to_string()));
    assert!(draft.build().is_err());
    draft.apply(Change::RecoveryKey(KEY.to_string()));
    assert!(matches!(draft.build(), Ok(CaCommand::Trust(request)) if request.users == [own_user()]));
    draft.apply(Change::Account("Bad Name".to_string()));
    assert!(draft.build().is_err());
}

#[test]
fn another_persons_certificate_needs_their_ed25519_key() {
    let mut draft = typed(Kind::Issue, "x");
    draft.apply(Change::User("not-the-owner".to_string()));
    assert!(draft.build().is_err());
    for bad in ["nonsense", "ssh-rsa AAAAB3NzaC1yc2E="] {
        draft.apply(Change::PublicKey(bad.to_string()));
        assert!(draft.build().is_err(), "{bad}");
    }
    draft.apply(Change::PublicKey(KEY.to_string()));
    assert!(matches!(draft.build(), Ok(CaCommand::Issue { holder, .. })
        if holder.user == "not-the-owner" && holder.public_key.is_some()));
}

#[test]
fn revoking_names_a_user_and_optionally_one_of_their_devices_but_never_this_one() {
    let mut draft = typed(Kind::Revoke, "x");
    assert!(draft.build().is_err(), "no user is filled in for them");
    draft.apply(Change::User("anna".to_string()));
    assert!(matches!(draft.build(), Ok(CaCommand::Revoke { user, device: None, .. }) if user == "anna"));
    draft.apply(Change::Device("laptop".to_string()));
    assert!(matches!(draft.build(), Ok(CaCommand::Revoke { device: Some(device), .. }) if device == "laptop"));
    draft.apply(Change::Device("a b".to_string()));
    assert!(draft.build().is_err());
    draft.apply(Change::User(own_user()));
    for (device, accepted) in [("", false), (own_device().as_str(), false), ("lost-laptop", true)] {
        draft.apply(Change::Device(device.to_string()));
        assert_eq!(draft.build().is_ok(), accepted, "{device}");
    }
}
