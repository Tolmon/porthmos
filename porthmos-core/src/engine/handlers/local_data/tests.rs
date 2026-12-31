use std::{fs, sync::Arc};

use super::*;
use crate::{
    engine::testing::{TestEngine, test_engine_with_secrets},
    history::{HistoryResult, testing::sample},
    secrets::{DATA_KEY_ACCOUNT, TestBackend},
};

// Runs the probe to its end, handing the engine what the tasks send back.
async fn probe(test: &mut TestEngine) {
    test.engine.start_keyring_probe();
    loop {
        let done = test.internal.recv().await.expect("a result");
        let last = match &done {
            Internal::LocalDataSealed { .. } => true,
            Internal::DataKeyFound { found, .. } => !matches!(found, DataKeyFound::Key(_)),
            _ => false,
        };
        test.engine.handle_internal(done);
        if last {
            break;
        }
    }
}

fn history_labels(test: &TestEngine) -> Vec<String> {
    test.engine.history.store.entries().iter().map(|entry| entry.label.clone()).collect()
}

#[tokio::test]
async fn a_working_keyring_seals_what_is_there_and_what_comes_next() {
    let backend = Arc::new(TestBackend::new());
    let mut test = test_engine_with_secrets(backend.clone());
    let state = test.dir.path().join("state");
    test.engine.store_entry(sample("before", HistoryResult::Done));
    test.engine.writer_flush().await;
    fs::create_dir_all(state.join("conversations")).unwrap();
    fs::write(state.join("conversations/1.json"), "old").unwrap();
    probe(&mut test).await;
    test.engine.store_entry(sample("after", HistoryResult::Done));
    test.engine.writer_flush().await;
    assert!(backend.stored(DATA_KEY_ACCOUNT).is_some());
    assert!(!state.join("history.toml").exists() && !state.join("conversations/1.json").exists());
    let key = DataKey::from_hex(&backend.stored(DATA_KEY_ACCOUNT).unwrap()).unwrap();
    let text = key.read(&state.join("history.toml.enc"), "history").unwrap().unwrap();
    let text = String::from_utf8(text).unwrap();
    assert!(text.contains("before") && text.contains("after"));
}

#[tokio::test]
async fn a_keyring_that_fails_or_lost_the_key_touches_nothing_and_makes_no_key() {
    for fails in [true, false] {
        let backend = Arc::new(TestBackend::new());
        let mut test = test_engine_with_secrets(backend.clone());
        let state = test.dir.path().join("state");
        fs::create_dir_all(&state).unwrap();
        fs::write(state.join("history.toml.enc"), "sealed by another").unwrap();
        test.engine.history.store.data().set(Protection::Locked);
        if fails {
            backend.fail_reads();
        }
        probe(&mut test).await;
        test.engine.store_entry(sample("kept in memory", HistoryResult::Done));
        test.engine.clear_history();
        test.engine.store_entry(sample("in memory", HistoryResult::Done));
        test.engine.writer_flush().await;
        assert_eq!(backend.stored(DATA_KEY_ACCOUNT), None);
        assert_eq!(fs::read_to_string(state.join("history.toml.enc")).unwrap(), "sealed by another");
        assert!(!state.join("history.toml").exists());
        assert_eq!(history_labels(&test), ["in memory"]);
        assert!(test.drain().iter().any(|event| matches!(event, Event::LocalDataUnreadable(true))));
    }
}

#[tokio::test]
async fn starting_over_keeps_the_unreadable_files_under_another_name() {
    let backend = Arc::new(TestBackend::new());
    let mut test = test_engine_with_secrets(backend.clone());
    let state = test.dir.path().join("state");
    fs::create_dir_all(&state).unwrap();
    fs::write(state.join("history.toml.enc"), "sealed by another").unwrap();
    test.engine.history.store.data().set(Protection::Locked);
    probe(&mut test).await;
    test.engine.start_over_local_data();
    loop {
        let done = test.internal.recv().await.expect("a result");
        let last = matches!(done, Internal::LocalDataSealed { .. });
        test.engine.handle_internal(done);
        if last {
            break;
        }
    }
    assert!(backend.stored(DATA_KEY_ACCOUNT).is_some());
    assert_eq!(fs::read_to_string(state.join("history.toml.enc.lost-0")).unwrap(), "sealed by another");
    test.engine.store_entry(sample("new", HistoryResult::Done));
    test.engine.writer_flush().await;
    assert!(state.join("history.toml.enc").exists());
}

#[tokio::test]
async fn starting_over_with_an_entry_that_is_not_a_key_still_works() {
    let backend = Arc::new(TestBackend::new());
    let mut test = test_engine_with_secrets(backend.clone());
    let state = test.dir.path().join("state");
    fs::create_dir_all(&state).unwrap();
    fs::write(state.join("history.toml.enc"), "sealed by another").unwrap();
    backend.put(DATA_KEY_ACCOUNT, "not a key");
    test.engine.history.store.data().set(Protection::Locked);
    probe(&mut test).await;
    test.engine.start_over_local_data();
    loop {
        let done = test.internal.recv().await.expect("a result");
        let last = matches!(done, Internal::LocalDataSealed { .. });
        test.engine.handle_internal(done);
        if last {
            break;
        }
    }
    assert!(DataKey::from_hex(&backend.stored(DATA_KEY_ACCOUNT).unwrap()).is_some());
    assert_eq!(fs::read_to_string(state.join("history.toml.enc.lost-0")).unwrap(), "sealed by another");
    test.engine.store_entry(sample("new", HistoryResult::Done));
    test.engine.writer_flush().await;
    assert!(state.join("history.toml.enc").exists());
}
