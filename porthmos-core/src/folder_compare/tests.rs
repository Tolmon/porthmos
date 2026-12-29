use porthmos_vfs::{Entry, VfsPath};

use super::*;

fn file(name: &str, size: u64, modified: Option<u64>) -> Entry {
    Entry {
        name: name.to_string(),
        path: VfsPath::from(format!("/{name}")),
        is_dir: false,
        size,
        modified,
        ..Default::default()
    }
}

#[test]
fn the_summary_says_when_nothing_differs() {
    assert_eq!(
        FolderMarks::default().summary(),
        "Comparing folders: no differences at this level (inside subfolders not compared)"
    );
}

#[test]
fn the_summary_counts_one_difference_in_the_singular() {
    let marks = compare_folders(&[file("a", 1, None)], &[]);

    assert_eq!(marks.summary(), "Comparing folders: 1 difference");
}

#[test]
fn the_summary_counts_several_differences_in_the_plural() {
    let marks = compare_folders(&[file("a", 1, None), file("b", 1, None)], &[]);

    assert_eq!(marks.summary(), "Comparing folders: 2 differences");
}

#[test]
fn the_server_needed_message_is_worded_by_core() {
    assert_eq!(needs_server_message(), "Connect to a server to compare folders");
}
