use std::fs;

use chrono::{TimeZone, Utc};
use porthmos_provider::Message;

use super::*;
use crate::{
    conversations::{self, Destination, Saved, Store},
    history::{
        History, HistoryResult,
        testing::{SaveNow, sample},
    },
};

fn key() -> DataKey {
    DataKey::random().unwrap()
}

fn setup() -> (tempfile::TempDir, Paths) {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::in_dir(dir.path());
    fs::create_dir_all(&paths.state_dir).unwrap();
    (dir, paths)
}

fn plain_history(paths: &Paths, labels: &[&str]) {
    let mut history = History::load(paths).0;
    for label in labels {
        history.push(sample(label, HistoryResult::Done));
    }
    fs::write(paths.history_file(), history.render().unwrap()).unwrap();
}

fn labels(history: &History) -> Vec<String> {
    history.entries().iter().map(|entry| entry.label.clone()).collect()
}

fn unlocked(paths: &Paths, key: &DataKey) -> History {
    let mut history = History::load(paths).0;
    history.data().set(Protection::Sealed(key.clone()));
    history.unlock(key).unwrap();
    history
}

#[test]
fn a_plain_history_is_sealed_and_comes_back() {
    let (_dir, paths) = setup();
    let key = key();
    plain_history(&paths, &["report.txt"]);
    fs::write(paths.state_dir.join("history.toml.broken"), "secret server").unwrap();
    unlocked(&paths, &key);
    assert!(!paths.history_file().exists());
    assert!(!paths.state_dir.join("history.toml.broken").exists());
    for entry in fs::read_dir(&paths.state_dir).unwrap().flatten() {
        let bytes = fs::read(entry.path()).unwrap();
        assert!(!bytes.windows(6).any(|at| at == b"report" || at == b"secret"), "{:?}", entry.path());
    }
    let locked = History::load(&paths).0;
    assert!(matches!(locked.data().get(), Protection::Locked));
    assert!(locked.entries().is_empty());
    assert_eq!(labels(&unlocked(&paths, &key)), ["report.txt"]);
}

#[test]
fn a_clear_refused_while_locked_loses_nothing_on_unlock() {
    let (_dir, paths) = setup();
    let key = key();
    plain_history(&paths, &["kept"]);
    unlocked(&paths, &key);
    let mut history = History::load(&paths).0;
    history.clear_memory();
    history.data().set(Protection::Sealed(key.clone()));
    history.unlock(&key).unwrap();
    assert_eq!(labels(&history), ["kept"]);
}

#[test]
fn a_crash_between_sealing_and_removing_is_finished_without_doubling() {
    let (_dir, paths) = setup();
    let key = key();
    plain_history(&paths, &["a"]);
    let plain = fs::read(paths.history_file()).unwrap();
    unlocked(&paths, &key);
    fs::write(paths.history_file(), plain).unwrap();
    assert_eq!(labels(&unlocked(&paths, &key)), ["a"]);
    assert!(!paths.history_file().exists());
}

#[test]
fn what_an_older_version_wrote_is_merged_in() {
    let (_dir, paths) = setup();
    let key = key();
    plain_history(&paths, &["old"]);
    unlocked(&paths, &key);
    let mut newer = sample("newer", HistoryResult::Done);
    newer.finished_at = Utc.with_ymd_and_hms(2027, 1, 1, 0, 0, 0).unwrap();
    let mut older_porthmos = History::load(&paths).0;
    older_porthmos.data().set(Protection::Plain);
    older_porthmos.record(newer).unwrap();
    assert_eq!(labels(&unlocked(&paths, &key)), ["old", "newer"]);
}

#[test]
fn a_history_the_key_cannot_open_is_left_exactly_as_it_is() {
    let (_dir, paths) = setup();
    plain_history(&paths, &["kept"]);
    unlocked(&paths, &key());
    let sealed = paths.state_dir.join("history.toml.enc");
    let before = fs::read(&sealed).unwrap();
    plain_history(&paths, &["later"]);
    let mut history = History::load(&paths).0;
    let other = key();
    history.data().set(Protection::Sealed(other.clone()));
    assert!(history.unlock(&other).is_err());
    assert!(!history.is_writable());
    assert_eq!(fs::read(&sealed).unwrap(), before);
    assert!(paths.history_file().exists());
}

#[cfg(unix)]
#[test]
fn a_history_that_cannot_be_sealed_stays_plain() {
    use std::os::unix::fs::PermissionsExt;

    let (_dir, paths) = setup();
    plain_history(&paths, &["a"]);
    let plain = fs::read(paths.history_file()).unwrap();
    let mut history = History::load(&paths).0;
    fs::set_permissions(&paths.state_dir, fs::Permissions::from_mode(0o500)).unwrap();
    let outcome = history.unlock(&key());
    fs::set_permissions(&paths.state_dir, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(outcome.is_err());
    assert_eq!(fs::read(paths.history_file()).unwrap(), plain);
    assert_eq!(labels(&history), ["a"]);
}

fn conversation(text: &str) -> Saved {
    let destination = Destination { provider: "ollama".into(), address: None, local: true, remote_model: false };
    Saved::new("web", Utc.with_ymd_and_hms(2026, 10, 1, 0, 0, 0).unwrap(), destination, vec![Message::user_text(text)])
}

fn titles<'a>(store: Store<'a>) -> Vec<String> {
    conversations::list(store, "web").into_iter().map(|info| info.title).collect()
}

fn store<'a>(paths: &'a Path, key: &DataKey) -> Store<'a> {
    Store::new(paths, Protection::Sealed(key.clone()))
}

#[test]
fn conversations_are_sealed_and_damaged_and_half_written_ones_too() {
    let dir = tempfile::tempdir().unwrap();
    let key = key();
    conversations::save(dir.path(), "1", &conversation("restart nginx")).unwrap();
    fs::write(dir.path().join("2.json"), "damaged nginx").unwrap();
    fs::write(dir.path().join("3.json.tmp"), "half nginx").unwrap();
    assert!(conversations::encrypt_all(dir.path(), &key).is_empty());
    for entry in fs::read_dir(dir.path()).unwrap().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        assert!(name.ends_with(".enc"), "{name}");
        assert!(!fs::read(entry.path()).unwrap().windows(5).any(|at| at == b"nginx"));
    }
    assert_eq!(titles(store(dir.path(), &key)), ["restart nginx"]);
    assert!(titles(dir.path().into()).is_empty());
}

#[test]
fn a_conversation_the_key_cannot_open_is_never_replaced_or_removed() {
    let dir = tempfile::tempdir().unwrap();
    let (first, other) = (key(), key());
    conversations::save(store(dir.path(), &first), "1", &conversation("kept")).unwrap();
    let before = fs::read(dir.path().join("1.enc")).unwrap();
    conversations::delete(store(dir.path(), &other), "web", "1").unwrap();
    conversations::forget(store(dir.path(), &other), "web").unwrap();
    assert!(conversations::save(store(dir.path(), &other), "1", &conversation("new")).is_err());
    conversations::save(dir.path(), "1", &conversation("plain")).unwrap();
    assert_eq!(conversations::encrypt_all(dir.path(), &other).len(), 1);
    assert_eq!(fs::read(dir.path().join("1.enc")).unwrap(), before);
    assert!(dir.path().join("1.json").exists(), "the plain one is kept too");
}

#[test]
fn a_locked_folder_gets_no_new_conversation() {
    let dir = tempfile::tempdir().unwrap();
    conversations::save(Store::new(dir.path(), Protection::Locked), "1", &conversation("x")).unwrap();
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn any_sealed_file_counts_as_sealed_data() {
    let (_dir, paths) = setup();
    assert!(!sealed_data(&paths));
    fs::create_dir_all(paths.conversations_dir()).unwrap();
    fs::write(paths.conversations_dir().join("1.enc"), "x").unwrap();
    assert!(sealed_data(&paths));
    set_aside(&paths.conversations_dir().join("1.enc")).unwrap();
    assert!(!sealed_data(&paths));
}

#[test]
fn starting_over_never_makes_a_protected_plain_history_writable() {
    let (_dir, paths) = setup();
    plain_history(&paths, &["a"]);
    let plain = fs::read(paths.history_file()).unwrap();
    let mut history = History::load(&paths).0;
    history.set_writable_for_test(false);
    history.start_over();
    history.unlock(&key()).unwrap();
    assert!(!history.is_writable());
    assert_eq!(fs::read(paths.history_file()).unwrap(), plain);
}
