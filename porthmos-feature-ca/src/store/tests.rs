use super::*;

const PASSPHRASE: &str = "correct horse battery";

fn store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(&dir.path().join("config"), &dir.path().join("state"));
    (dir, store)
}

#[test]
fn a_short_passphrase_makes_no_key() {
    let (_dir, store) = store();
    assert!(store.create("elevenchars").is_err());
    assert_eq!(store.public_key(), None);
}

#[test]
fn the_ca_key_is_written_encrypted_and_private_and_never_replaced() {
    let (_dir, store) = store();
    store.create(PASSPHRASE).unwrap();
    let key = PrivateKey::read_openssh_file(store.ca_key()).unwrap();
    assert!(key.is_encrypted());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(store.ca_key()).unwrap().permissions().mode() & 0o777, 0o600);
    }
    assert!(store.public_key().unwrap().starts_with("ssh-ed25519 "));
    assert!(store.create(PASSPHRASE).is_err());
    assert!(store.unlock("wrong passphrase!").is_err());
}

#[test]
fn an_issued_certificate_is_logged_and_read_back() {
    let (_dir, store) = store();
    store.create(PASSPHRASE).unwrap();
    let ca = store.unlock(PASSPHRASE).unwrap();
    let roles = vec!["operator".to_string()];
    let first = store.issue(&ca, &roles, Duration::from_secs(3600), &store.certificate()).unwrap();
    let second = store.issue(&ca, &roles, Duration::from_secs(3600), &store.certificate()).unwrap();
    assert_eq!(second.serial, first.serial + 1);
    let current = store.current_certificate().unwrap();
    assert_eq!((current.serial, current.roles, current.expires), (second.serial, roles, second.expires));
    let log = fs::read_to_string(store.issued_log()).unwrap();
    assert_eq!(log.lines().count(), 2);
    assert!(log.contains(&format!("serial={} ", first.serial)) && log.contains("roles=operator "));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(store.device_key()).unwrap().permissions().mode() & 0o777, 0o600);
    }
}

#[test]
fn a_certificate_that_cannot_be_logged_is_not_written() {
    let (_dir, store) = store();
    store.create(PASSPHRASE).unwrap();
    let ca = store.unlock(PASSPHRASE).unwrap();
    fs::create_dir(store.issued_log()).unwrap();
    assert!(store.issue(&ca, &["a".to_string()], Duration::from_secs(60), &store.certificate()).is_err());
    assert!(!store.certificate().exists());
}

#[test]
fn roles_are_a_comma_separated_list() {
    assert_eq!(parse_roles(" operator, db_1 ,"), Some(vec!["operator".to_string(), "db_1".to_string()]));
    for bad in ["", " , ", "Operator", "a b", "x;rm", &"a".repeat(33)] {
        assert_eq!(parse_roles(bad), None, "{bad}");
    }
}
