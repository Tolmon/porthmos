use std::fs;

use chrono::{DateTime, Utc};
use porthmos_audit::{AuditLog, Outcome, Rotation, read};
use porthmos_broker::Details;

use super::*;

fn clock() -> DateTime<Utc> {
    DateTime::from_timestamp(1_790_000_000, 0).unwrap()
}

fn entry(summary: &str) -> Entry {
    let details = Details { connection: "prod-db", summary, ..Details::default() };
    details.entry(Actor::User, "run_command", Outcome::Ok)
}

fn log_at(path: &Path, rotation: Rotation) -> AuditLog {
    AuditLog::open_with(path, clock, rotation).unwrap()
}

fn all_bytes(dir: &Path) -> Vec<u8> {
    fs::read_dir(dir).unwrap().flatten().flat_map(|file| fs::read(file.path()).unwrap()).collect()
}

fn mentions(dir: &Path, text: &str) -> bool {
    all_bytes(dir).windows(text.len()).any(|at| at == text.as_bytes())
}

fn summaries(path: &Path, key: &DataKey) -> Vec<String> {
    let (mut records, _) = read(path, 100).unwrap();
    unseal_records(&mut records, &Protection::Sealed(key.clone()));
    records
        .iter()
        .filter(|r| r.action == "run_command")
        .map(|r| r.payload["summary"].as_str().unwrap().into())
        .collect()
}

#[test]
fn appended_payloads_are_sealed_and_the_chain_holds_without_the_key() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("audit.jsonl");
    let key = DataKey::random().unwrap();
    let data = LocalData::new(Protection::Sealed(key.clone()));
    let long = "é".repeat(500);
    let log = SealedAudit::new(log_at(&path, Rotation::default()), data);
    log.append(entry("rm secret-file")).unwrap();
    log.append(entry(&long)).unwrap();
    assert!(!mentions(dir.path(), "secret-file") && !mentions(dir.path(), "prod-db"));
    assert_eq!(verify(&path).unwrap(), Verdict::Intact { records: 2 });
    assert_eq!(summaries(&path, &key), [long, "rm secret-file".into()]);
    assert!(sealed(&path));
}

#[test]
fn an_earlier_log_with_rotated_files_is_sealed_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("audit.jsonl");
    let log = log_at(&path, Rotation::new(600, 5));
    for number in 0..6 {
        log.append(entry(&format!("secret {number}"))).unwrap();
    }
    assert!(files(&path).len() > 2);
    let before = read(&path, 100).unwrap().0;
    let key = DataKey::random().unwrap();
    encrypt(&path, &key).unwrap();
    assert!(!mentions(dir.path(), "secret ") && !mentions(dir.path(), "prod-db"));
    let (after, verdict) = read(&path, 100).unwrap();
    assert!(matches!(verdict, Verdict::Intact { .. }), "{verdict:?}");
    let identity = |records: &[Record]| records.iter().map(|r| (r.seq, r.time, r.action.clone())).collect::<Vec<_>>();
    assert_eq!(identity(&before), identity(&after));
    assert_eq!(summaries(&path, &key), (0..6).rev().map(|n| format!("secret {n}")).collect::<Vec<_>>());
    let done = all_bytes(dir.path());
    encrypt(&path, &key).unwrap();
    assert_eq!(all_bytes(dir.path()), done, "nothing left to do");
    log.append(entry("later")).unwrap();
    assert!(matches!(read(&path, 100).unwrap().1, Verdict::Intact { .. }));
}

#[test]
fn damage_stays_on_record_and_the_damaged_file_is_kept_sealed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("audit.jsonl");
    let log = log_at(&path, Rotation::default());
    for summary in ["secret one", "secret two", "secret three"] {
        log.append(entry(summary)).unwrap();
    }
    let changed = fs::read_to_string(&path).unwrap().replace("secret two", "secret 2wo");
    fs::write(&path, &changed).unwrap();
    // opening it adds the chain-break marker, as at every start
    log_at(&path, Rotation::default());
    let damaged = fs::read(&path).unwrap();
    let key = DataKey::random().unwrap();
    encrypt(&path, &key).unwrap();
    assert!(!mentions(dir.path(), "secret "));
    assert!(matches!(verify(&path).unwrap(), Verdict::Recovered { .. }), "{:?}", verify(&path));
    let copy = key.read(&dir.path().join("audit.jsonl.damaged.enc"), "copy:audit.jsonl.damaged").unwrap();
    assert_eq!(copy.unwrap(), damaged);
}

#[test]
fn a_rewrite_cut_short_is_dropped_before_the_commit_and_finished_after_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("audit.jsonl");
    fs::write(&path, "old").unwrap();
    fs::write(dir.path().join("audit.jsonl.new"), "new").unwrap();
    recover(&path).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "old");
    assert!(!dir.path().join("audit.jsonl.new").exists());
    fs::write(dir.path().join("audit.jsonl.new"), "new").unwrap();
    fs::write(dir.path().join("audit.jsonl.migrating"), "").unwrap();
    recover(&path).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "new");
    assert!(!dir.path().join("audit.jsonl.migrating").exists());
}

#[cfg(unix)]
#[test]
fn a_log_that_cannot_be_rewritten_stays_as_it_was() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("audit.jsonl");
    log_at(&path, Rotation::default()).append(entry("secret")).unwrap();
    let before = fs::read(&path).unwrap();
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o500)).unwrap();
    let outcome = encrypt(&path, &DataKey::random().unwrap());
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    assert!(outcome.is_err());
    assert_eq!(fs::read(&path).unwrap(), before);
}
