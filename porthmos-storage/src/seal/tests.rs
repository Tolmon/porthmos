use std::fs;

use super::*;

fn key() -> DataKey {
    DataKey::random().unwrap()
}

#[test]
fn what_is_sealed_opens_only_with_its_key_context_and_bytes() {
    let key = key();
    let sealed = key.seal("history", b"server paths").unwrap();
    assert!(!sealed.windows(6).any(|window| window == b"server"));
    assert_ne!(sealed, key.seal("history", b"server paths").unwrap(), "a new nonce every time");
    assert_eq!(key.open("history", &sealed).unwrap(), b"server paths");
    assert!(DataKey::random().unwrap().open("history", &sealed).is_err());
    assert!(key.open("conversation:1", &sealed).is_err());
    let mut changed = sealed.clone();
    *changed.last_mut().unwrap() ^= 1;
    assert!(key.open("history", &changed).is_err());
    assert!(key.open("history", &sealed[..8]).is_err());
}

#[test]
fn the_keyring_form_round_trips_and_anything_else_is_refused() {
    let key = key();
    let again = DataKey::from_hex(&key.to_hex()).unwrap();
    assert_eq!(again.open("x", &key.seal("x", b"y").unwrap()).unwrap(), b"y");
    for bad in ["", "zz", &"g".repeat(64), &"a".repeat(63), &"é".repeat(32)] {
        assert!(DataKey::from_hex(bad).is_none(), "{bad}");
    }
}

#[test]
fn a_file_another_key_sealed_is_never_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("history.toml.enc");
    let first = key();
    first.write(&path, "history", b"old").unwrap();
    let before = fs::read(&path).unwrap();
    assert!(key().write(&path, "history", b"new").is_err());
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn a_stray_copy_is_sealed_before_the_plain_one_goes() {
    let dir = tempfile::tempdir().unwrap();
    let plain = dir.path().join("history.toml.broken");
    let key = key();
    fs::write(&plain, "first").unwrap();
    key.encrypt_copy(&plain).unwrap();
    assert!(!plain.exists());
    fs::write(&plain, "second").unwrap();
    key.encrypt_copy(&plain).unwrap();
    let read = |name: &str| key.read(&dir.path().join(name), "copy:history.toml.broken").unwrap().unwrap();
    assert_eq!(read("history.toml.broken.enc"), b"first");
    assert_eq!(read("history.toml.broken.1.enc"), b"second");
}

#[cfg(unix)]
#[test]
fn a_copy_that_cannot_be_sealed_stays() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let plain = dir.path().join("a.tmp");
    fs::write(&plain, "keep me").unwrap();
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o500)).unwrap();
    let outcome = key().encrypt_copy(&plain);
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    assert!(outcome.is_err());
    assert_eq!(fs::read_to_string(&plain).unwrap(), "keep me");
}

#[test]
fn another_instance_removing_the_copy_first_is_not_a_failure() {
    let dir = tempfile::tempdir().unwrap();
    let plain = dir.path().join("a.tmp");
    let key = key();
    for _ in 0..50 {
        fs::write(&plain, "same").unwrap();
        std::thread::scope(|scope| {
            let both = [(); 4].map(|()| scope.spawn(|| key.encrypt_copy(&plain)));
            for one in both {
                one.join().unwrap().unwrap();
            }
        });
    }
}
