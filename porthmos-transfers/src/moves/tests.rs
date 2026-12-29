use porthmos_vfs::{VfsPath, testing::FakeFs};

use super::*;

#[tokio::test]
async fn the_source_is_removed_only_when_the_copy_matches() {
    let source = FakeFs::new();
    let destination = FakeFs::new();
    source.file("/s/a.txt", b"hello", None);
    destination.file("/d/a.txt", b"hello", None);

    remove_copied_source(&source, &VfsPath::new("/s/a.txt"), &destination, &VfsPath::new("/d/a.txt")).await.unwrap();

    assert!(!source.exists("/s/a.txt"));
    assert!(destination.exists("/d/a.txt"));
}

#[tokio::test]
async fn a_copy_of_another_size_keeps_the_source() {
    let source = FakeFs::new();
    let destination = FakeFs::new();
    source.file("/s/a.txt", b"hello world", None);
    destination.file("/d/a.txt", b"hello", None);

    let error = remove_copied_source(&source, &VfsPath::new("/s/a.txt"), &destination, &VfsPath::new("/d/a.txt"))
        .await
        .unwrap_err();

    assert!(error.to_string().contains("doesn't match"), "{error}");
    assert!(source.exists("/s/a.txt"));
}

#[tokio::test]
async fn a_missing_copy_keeps_the_source() {
    let source = FakeFs::new();
    let destination = FakeFs::new();
    source.file("/s/a.txt", b"hello", None);

    assert!(
        remove_copied_source(&source, &VfsPath::new("/s/a.txt"), &destination, &VfsPath::new("/d/a.txt"))
            .await
            .is_err()
    );

    assert!(source.exists("/s/a.txt"));
}

#[tokio::test]
async fn a_source_that_is_already_gone_counts_as_removed() {
    let source = FakeFs::new();
    let destination = FakeFs::new();
    destination.file("/d/a.txt", b"hello", None);

    remove_copied_source(&source, &VfsPath::new("/s/a.txt"), &destination, &VfsPath::new("/d/a.txt")).await.unwrap();
}

#[tokio::test]
async fn emptied_folders_are_removed_deepest_first_and_only_when_empty() {
    let fs = FakeFs::new();
    fs.dir("/r/a/b").dir("/r/a/c").file("/r/keep/x.txt", b"x", None).dir("/r/keep/empty");

    let removed = remove_emptied_directories(&fs, &[VfsPath::from("/r/a"), VfsPath::from("/r/keep")]).await;

    assert_eq!(removed, 4);
    assert!(!fs.exists("/r/a"));
    assert!(fs.exists("/r/keep/x.txt") && fs.exists("/r/keep"));
    assert!(!fs.exists("/r/keep/empty"));
}

#[tokio::test]
async fn a_root_that_is_gone_is_not_an_error() {
    let fs = FakeFs::new();

    assert_eq!(remove_emptied_directories(&fs, &[VfsPath::from("/nope")]).await, 0);
}

#[test]
fn only_loopback_hosts_are_recognised_as_this_computer() {
    for host in ["localhost", "LOCALHOST", "127.0.0.1", "127.1.2.3", "::1", "[::1]", "sub.localhost"] {
        assert!(is_loopback(host), "{host}");
    }
    for host in ["example.com", "192.168.0.2", "10.0.0.1", "localhost.example.com", "", "::2"] {
        assert!(!is_loopback(host), "{host}");
    }
}
