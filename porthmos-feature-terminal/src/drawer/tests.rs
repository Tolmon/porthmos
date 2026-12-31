use porthmos_core::{Handover, VfsPath};
use tokio::sync::mpsc;

use super::*;

#[test]
fn the_drawer_shows_focus_only_while_it_can_take_keys() {
    let mut drawer = Drawer { open: true, focused: true, ..Drawer::default() };
    assert!(!drawer.shows_focus());

    drawer.wanted = vec![Wanted {
        id: 1,
        source: TerminalSource::Local,
        directory: Some(VfsPath::new("/")),
        placement: Placement::NewTab,
    }];
    assert!(drawer.shows_focus());

    drawer.focused = false;
    assert!(!drawer.shows_focus());
}

#[cfg(unix)]
#[test]
fn dropped_paths_are_quoted_joined_and_followed_by_a_space() {
    let paths = [std::path::PathBuf::from("/tmp/my file.txt"), std::path::PathBuf::from("/tmp/it's $HOME")];

    let text = dropped_text(&paths).unwrap();

    assert_eq!(
        text,
        format!("{} {} ", porthmos_ssh::shell_quote("/tmp/my file.txt"), porthmos_ssh::shell_quote("/tmp/it's $HOME"))
    );
    assert!(!text.contains('\n') && !text.contains('\r'));
}

#[test]
fn a_dropped_path_with_control_characters_has_no_text() {
    for hostile in ["/tmp/a\nb", "/tmp/a\rb", "/tmp/a\u{1b}[31mb", "/tmp/a\u{7f}b"] {
        assert_eq!(dropped_text(&[std::path::PathBuf::from(hostile)]), None, "{hostile:?}");
    }
    assert_eq!(dropped_text(&[]), None);
}

#[test]
fn windows_quoting_refuses_every_character_a_shell_would_expand() {
    assert_eq!(windows_quoted("C:\\Users\\me\\a b.txt"), Some("\"C:\\Users\\me\\a b.txt\"".to_string()));
    for hostile in [
        "C:\\$(calc).txt",
        "C:\\`x`.txt",
        "C:\\%PATH%.txt",
        "C:\\a!b.txt",
        "C:\\a\"b.txt",
        "C:\\a&b.txt",
        "C:\\a;b.txt",
    ] {
        assert_eq!(windows_quoted(hostile), None, "{hostile:?}");
    }
}

fn bare_pane(id: u64) -> TerminalPane {
    TerminalPane {
        id,
        source: TerminalSource::Local,
        title: String::new(),
        session: None,
        frozen: None,
        events: Handover::new(mpsc::channel(1).1),
        exited: None,
        size: opening_size(),
        gesture: Gesture::Idle,
        search: search::SearchState::default(),
        directory: porthmos_term::DirectoryTracker::new(porthmos_term::DirectoryOwner::Local),
        hover: None,
    }
}

#[test]
fn a_new_pane_forms_a_single_leaf_tab_whose_id_is_the_panes_id() {
    let drawer = Drawer {
        panes: vec![bare_pane(4)],
        tabs: vec![TerminalTab { id: 4, layout: layout::Layout::Leaf(4), focus: 4 }],
        ..Drawer::default()
    };

    drawer.assert_consistent();
    assert_eq!(drawer.active_tab().unwrap().layout.leaves(), vec![4]);
    assert_eq!(drawer.active_pane().unwrap().id, 4);
    assert_eq!(drawer.tab_index_of(4), Some(0));
    assert_eq!(drawer.tab_index_of(9), None);
}

#[test]
#[should_panic]
fn the_consistency_check_rejects_a_pane_missing_from_every_layout() {
    let drawer = Drawer {
        panes: vec![bare_pane(4), bare_pane(5)],
        tabs: vec![TerminalTab { id: 4, layout: layout::Layout::Leaf(4), focus: 4 }],
        ..Drawer::default()
    };

    drawer.assert_consistent();
}
