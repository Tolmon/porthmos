use porthmos_core::UpdateMode;

use super::{GuiSettings, SettingsState};

fn settings(editor: Option<&str>) -> GuiSettings {
    GuiSettings {
        command_rules: Default::default(),
        redaction: Default::default(),
        editor: editor.map(str::to_string),
        terminal: None,
        embedded_terminal: true,
        auto_upload: true,
        compare_limit_mib: 1,
        update_mode: UpdateMode::Notify,
        search_preview: false,
        search_max_depth: 16,
        search_max_results: 1000,
        reopen: porthmos_core::ReopenMode::Off,
        reconnect: false,
        lock: porthmos_core::LockSettings::default(),
        refresh: Default::default(),
        logs: Default::default(),
        theme_base: porthmos_core::theme::ThemeBase::Dark,
        accent: None,
        text_size: 13,
        row_density: crate::settings_view::RowDensity::Regular,
        date_format: Default::default(),
        start_folder: Default::default(),
        terminal_font: None,
        code_font: None,
        language: None,
        agent_provider: porthmos_core::ProviderKind::Anthropic.into(),
        agent_model: String::new(),
        providers: Default::default(),
        policies: Default::default(),
    }
}

#[test]
fn state_starts_from_the_settings() {
    let state = SettingsState::new(&settings(Some("code --wait")));

    assert_eq!(state.editor_text, "code --wait");
    assert_eq!(state.capturing, None);
    assert_eq!(state.message, None);
    assert_eq!(SettingsState::new(&settings(None)).editor_text, "");
}

#[test]
fn the_state_starts_with_the_saved_terminal_command() {
    let settings = GuiSettings { terminal: Some("kitty".to_string()), ..GuiSettings::default() };

    assert_eq!(SettingsState::new(&settings).terminal_text, "kitty");
    assert_eq!(SettingsState::new(&GuiSettings::default()).terminal_text, "");
    assert_eq!(GuiSettings::default().terminal, None);
}

mod categories {
    use super::super::{SettingsCategory, SettingsSection, SettingsState};
    use crate::settings_view::GuiSettings;

    #[test]
    fn the_categories_come_in_a_fixed_order_with_their_titles() {
        let titles: Vec<_> = SettingsCategory::ALL.iter().map(|category| category.title()).collect();

        assert_eq!(
            titles,
            vec!["General", "Appearance", "Files and editing", "Terminal", "Connections", "Shortcuts", "Agent"]
        );
    }

    #[test]
    fn the_settings_open_on_the_first_category() {
        assert_eq!(SettingsState::new(&GuiSettings::default()).category, SettingsCategory::General);
    }

    #[test]
    fn every_section_belongs_to_exactly_one_category() {
        let all = [
            SettingsSection::Language,
            SettingsSection::Shortcuts,
            SettingsSection::Appearance,
            SettingsSection::Editing,
            SettingsSection::Terminal,
            SettingsSection::Search,
            SettingsSection::Startup,
            SettingsSection::Connections,
            SettingsSection::Updates,
            SettingsSection::Refresh,
            SettingsSection::Logs,
            SettingsSection::Agent,
        ];

        for section in all {
            let homes = SettingsCategory::ALL.iter().filter(|category| category.sections().contains(&section)).count();
            assert_eq!(homes, 1, "{section:?}");
        }
        let total: usize = SettingsCategory::ALL.iter().map(|category| category.sections().len()).sum();
        assert_eq!(total, all.len());
    }

    #[test]
    fn no_category_is_empty() {
        for category in SettingsCategory::ALL {
            assert!(!category.sections().is_empty(), "{category:?}");
        }
    }

    #[test]
    fn general_holds_the_language_startup_update_refresh_and_logs_options() {
        assert_eq!(
            SettingsCategory::General.sections(),
            &[
                SettingsSection::Language,
                SettingsSection::Startup,
                SettingsSection::Updates,
                SettingsSection::Refresh,
                SettingsSection::Logs
            ]
        );
    }

    #[test]
    fn a_search_matches_any_of_the_texts_without_minding_case() {
        use super::super::setting_matches;

        assert!(setting_matches("", &["anything"]));
        assert!(setting_matches(" THEME ", &["Colour theme", "help"]));
        assert!(setting_matches("kept", &["Theme", "Colours are kept"]));
        assert!(!setting_matches("proxy", &["Theme", "help"]));
    }
}

#[test]
fn the_search_limit_fields_start_from_the_saved_values() {
    let state = SettingsState::new(&GuiSettings { search_max_depth: 7, search_max_results: 90, ..settings(None) });

    assert_eq!((state.search_depth_text.as_str(), state.search_results_text.as_str()), ("7", "90"));
}

#[test]
fn the_refresh_fields_start_from_the_saved_intervals() {
    use porthmos_core::{RefreshSetting, RefreshSettings};
    let refresh = RefreshSettings {
        health: RefreshSetting { auto: true, interval_seconds: 15 },
        services: RefreshSetting { auto: false, interval_seconds: 60 },
        ports: RefreshSetting::default(),
    };

    let state = SettingsState::new(&GuiSettings { refresh, ..settings(None) });

    assert_eq!(state.refresh_text, ["15", "60", "10"]);
}

#[test]
fn the_settings_state_starts_with_the_saved_logs_numbers() {
    let mut saved = GuiSettings::default();
    saved.logs.max_lines = 4321;
    saved.logs.initial_lines = 12;

    let state = SettingsState::new(&saved);

    assert_eq!(state.logs_max_text, "4321");
    assert_eq!(state.logs_initial_text, "12");
}
