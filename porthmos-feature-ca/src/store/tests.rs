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
    let first = store
        .issue(&ca, &Holder::this_computer(), &roles, Duration::from_secs(3600), Some(&store.certificate()))
        .unwrap();
    let second = store
        .issue(&ca, &Holder::this_computer(), &roles, Duration::from_secs(3600), Some(&store.certificate()))
        .unwrap();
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
    assert!(
        store
            .issue(
                &ca,
                &Holder::this_computer(),
                &["a".to_string()],
                Duration::from_secs(60),
                Some(&store.certificate())
            )
            .is_err()
    );
    assert!(!store.certificate().exists());
}

#[test]
fn roles_are_a_comma_separated_list() {
    assert_eq!(parse_roles(" operator, db_1 ,"), Some(vec!["operator".to_string(), "db_1".to_string()]));
    for bad in ["", " , ", "Operator", "a b", "x;rm", &"a".repeat(33)] {
        assert_eq!(parse_roles(bad), None, "{bad}");
    }
}

#[test]
fn another_persons_certificate_names_them_and_leaves_this_computers_alone() {
    let (_dir, store) = store();
    store.create(PASSPHRASE).unwrap();
    let ca = store.unlock(PASSPHRASE).unwrap();
    let roles = vec!["operator".to_string()];
    let hour = Duration::from_secs(3600);
    let bob = PrivateKey::random(&mut UnwrapErr(SysRng), Algorithm::Ed25519).unwrap().public_key().clone();
    let holder = Holder { public_key: Some(bob.to_openssh().unwrap()), user: "bob".into(), device: "pc".into() };
    let issued = store.issue(&ca, &holder, &roles, hour, None).unwrap();
    let certificate = Certificate::from_openssh(&issued.certificate).unwrap();
    assert_eq!(certificate.public_key(), bob.key_data());
    assert_eq!(certificate.valid_principals(), ["porthmos-role:operator", "porthmos-user:bob"]);
    assert!(!store.certificate().exists());
    assert!(fs::read_to_string(store.issued_log()).unwrap().contains("key_id=user:bob/pc "));
    // Without their key it would replace the owner's certificate with one in another name.
    let keyless = Holder { public_key: None, ..holder };
    assert!(store.issue(&ca, &keyless, &roles, hour, Some(&store.certificate())).is_err());
}

#[test]
fn a_certificate_that_names_no_user_is_replaced_by_one_that_does() {
    let (_dir, store) = store();
    store.create(PASSPHRASE).unwrap();
    let ca = store.unlock(PASSPHRASE).unwrap();
    // As issued before: a role and nothing else.
    let device = PublicKey::from_openssh(&store.device_public_key().unwrap()).unwrap();
    let signer = PrivateKey::random(&mut UnwrapErr(SysRng), Algorithm::Ed25519).unwrap();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
    let mut old =
        ssh_key::certificate::Builder::new_with_random_nonce(&mut UnwrapErr(SysRng), &device, now - 60, now + 3600)
            .unwrap();
    old.valid_principal("porthmos-role:owner").unwrap();
    fs::write(store.certificate(), old.sign(&signer).unwrap().to_openssh().unwrap()).unwrap();

    store.name_current_certificate(&ca).unwrap();
    let text = fs::read_to_string(store.certificate()).unwrap();
    let certificate = Certificate::from_openssh(text.trim()).unwrap();
    let named = format!("porthmos-user:{}", own_user());
    assert_eq!(certificate.valid_principals(), ["porthmos-role:owner", named.as_str()]);
    assert!(certificate.valid_before() <= now + 3600);
    let serial = certificate.serial();
    store.name_current_certificate(&ca).unwrap();
    assert_eq!(store.current_certificate().unwrap().serial, serial);
}
