use std::sync::{Arc, atomic::AtomicBool};

use porthmos_vfs::{SearchEvent, SearchQuery, VfsPath, testing::FakeFs};

use super::*;

#[test]
fn only_a_single_component_is_a_name() {
    for name in ["a", ".hidden", "...", "a:b", "CON", "a b", "x..y"] {
        assert!(is_plain_name(name), "{name}");
    }
    for name in ["", ".", "..", "a/b", "/etc", "../x", "a\0"] {
        assert!(!is_plain_name(name), "{name:?}");
    }
    assert_eq!(is_plain_name(r"..\x"), !cfg!(windows));
}

#[tokio::test]
async fn hostile_names_are_left_out_of_listings_and_search() {
    let fake = FakeFs::new();
    for name in ["good", "..", "../../up", "/etc/x"] {
        fake.file(VfsPath::from_segments(true, ["d", name]), b"x", None);
    }
    let fs = contained(Arc::new(fake));
    let dir = VfsPath::from("/d");

    let listed: Vec<String> = fs.list(&dir).await.unwrap().into_iter().map(|entry| entry.name).collect();
    let read: Vec<String> = fs.read_dir(&dir).await.unwrap().into_iter().map(|item| item.name).collect();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    fs.search(SearchQuery::new(dir, "*".to_string()), tx, Arc::new(AtomicBool::new(false))).await;
    let mut found = Vec::new();
    while let Some(event) = rx.recv().await {
        if let SearchEvent::Found(entry) = event {
            found.push(entry.name);
        }
    }

    assert_eq!(listed, ["good"]);
    assert_eq!(read, ["good"]);
    assert_eq!(found, ["good"]);
}
