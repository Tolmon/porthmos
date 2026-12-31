use porthmos_core::UpdateMode;

use super::{
    GuiSettings, LogsField, editor_from_text, logs_initial_lines_from_text, logs_max_lines_from_text, logs_range_text,
    search_depth_from_text, search_results_from_text,
};

#[test]
fn a_blank_editor_text_means_none() {
    assert_eq!(editor_from_text(""), None);
    assert_eq!(editor_from_text("   \t"), None);
    assert_eq!(editor_from_text("  code --wait "), Some("code --wait".to_string()));
}

#[test]
fn the_defaults_match_the_core_defaults() {
    let defaults = GuiSettings::default();

    assert_eq!(defaults.editor, None);
    assert!(defaults.auto_upload);
    assert_eq!(defaults.update_mode, UpdateMode::Auto);
    assert!(!defaults.search_preview);
}

#[test]
fn search_depth_text_accepts_one_to_sixty_four() {
    assert_eq!(search_depth_from_text(" 1 "), Some(1));
    assert_eq!(search_depth_from_text("64"), Some(64));
    for text in ["", "0", "65", "-1", "1.5", "deep"] {
        assert_eq!(search_depth_from_text(text), None, "{text:?}");
    }
}

#[test]
fn search_results_text_accepts_ten_to_ten_thousand() {
    assert_eq!(search_results_from_text(" 10 "), Some(10));
    assert_eq!(search_results_from_text("10000"), Some(10000));
    for text in ["", "9", "10001", "-10", "1e3", "many"] {
        assert_eq!(search_results_from_text(text), None, "{text:?}");
    }
}

#[test]
fn the_search_limit_defaults_match_the_core_defaults() {
    let defaults = GuiSettings::default();
    let core = porthmos_core::config::SearchSettings::default();

    assert_eq!((defaults.search_max_depth, defaults.search_max_results), (core.max_depth, core.max_results));
}

#[test]
fn a_refresh_interval_must_be_a_whole_number_from_two_to_three_hundred() {
    use super::refresh_seconds_from_text;

    assert_eq!(refresh_seconds_from_text("2"), Some(2));
    assert_eq!(refresh_seconds_from_text(" 300 "), Some(300));
    for text in ["", "   ", "1", "301", "x", "-3", "1.5"] {
        assert_eq!(refresh_seconds_from_text(text), None, "{text:?}");
    }
}

#[test]
fn the_logs_fields_accept_only_whole_numbers_inside_their_ranges() {
    assert_eq!(logs_max_lines_from_text(" 1000 "), Some(1000));
    assert_eq!(logs_max_lines_from_text("200000"), Some(200000));
    for text in ["", "0", "999", "200001", "abc", "-5", "1.5", "5000000000"] {
        assert_eq!(logs_max_lines_from_text(text), None, "{text:?}");
    }

    assert_eq!(logs_initial_lines_from_text("0"), Some(0));
    assert_eq!(logs_initial_lines_from_text("5000"), Some(5000));
    for text in ["", "5001", "x", "-1"] {
        assert_eq!(logs_initial_lines_from_text(text), None, "{text:?}");
    }
}

#[test]
fn the_logs_range_text_names_both_ends() {
    assert_eq!(logs_range_text(LogsField::MaxLines), "Enter a whole number from 1000 to 200000.");
    assert_eq!(logs_range_text(LogsField::InitialLines), "Enter a whole number from 0 to 5000.");
}

#[test]
fn a_fixed_start_folder_must_be_an_existing_absolute_folder_and_blank_clears_it() {
    use super::{StartFolder, start_folder_from_text};

    let temp = std::env::temp_dir().to_string_lossy().into_owned();
    assert_eq!(start_folder_from_text(&format!("  {temp} ")), Some(StartFolder::Fixed(temp)));
    assert_eq!(start_folder_from_text("  "), Some(StartFolder::Last));
    assert_eq!(start_folder_from_text("relative/folder"), None);
    assert_eq!(start_folder_from_text("/no/such/folder/for/porthmos"), None);
}

#[test]
fn the_start_folder_is_read_from_the_gui_table() {
    use super::{StartFolder, start_folder_from_frontend};

    let table = |text: &str| text.parse::<toml::Table>().unwrap();
    assert_eq!(start_folder_from_frontend(&table("")).0, StartFolder::Last);
    assert_eq!(start_folder_from_frontend(&table("[gui]\nstart_folder = \"home\"")).0, StartFolder::Home);
    let work = std::env::temp_dir().to_string_lossy().replace('\\', "/");
    let fixed = start_folder_from_frontend(&table(&format!("[gui]\nstart_folder = \"{work}\"")));
    assert_eq!(fixed, (StartFolder::Fixed(work), None));
    let bad = start_folder_from_frontend(&table("[gui]\nstart_folder = \"relative\""));
    assert_eq!(bad.0, StartFolder::Last);
    assert!(bad.1.is_some());
}

fn face(families: &[&str], monospaced: bool) -> (Vec<String>, bool) {
    (families.iter().map(|family| family.to_string()).collect(), monospaced)
}

#[test]
fn a_font_must_be_installed_and_monospaced_and_the_bundled_one_always_works() {
    use super::{FontProblem, font_problem};

    let faces = [
        face(&["DejaVu Sans Mono"], true),
        face(&["DejaVu Sans"], false),
        face(&["Mixed"], false),
        face(&["Mixed"], true),
    ];

    assert_eq!(font_problem("dejavu sans mono", &faces), None);
    assert_eq!(font_problem("DejaVu Sans", &faces), Some(FontProblem::NotMonospaced));
    assert_eq!(font_problem("Comic Neue", &faces), Some(FontProblem::NotInstalled));
    assert_eq!(font_problem("Mixed", &faces), None);
    assert_eq!(font_problem("ibm plex mono", &[]), None);
}
