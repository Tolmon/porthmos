pub use porthmos_feature_settings::preferences::{
    BUNDLED_MONO, DEFAULT_TEXT_SIZE, DateFormat, FontProblem, FontRole, GuiSettings, LogsField, RowDensity,
    StartFolder, compare_limit_from_text, date_format_from_frontend, editor_from_text, font_problem,
    interface_from_frontend, logs_bounds, logs_initial_lines_from_text, logs_max_lines_from_text, logs_range_text,
    refresh_seconds_from_text, search_depth_from_text, search_results_from_text, start_folder_from_frontend,
    start_folder_from_text, text_size_from_text,
};

pub use porthmos_feature_settings::view_state::{
    AgentPage, COPILOT_USAGE_URL, ChatGptSignIn, CopilotSignIn, ModelList, PROVIDERS, RuleList, SettingsCategory,
    SettingsMessage, SettingsSection, TypedField, setting_matches,
};

pub type SettingsState = porthmos_feature_settings::view_state::SettingsState<crate::shortcuts::Action>;

/// Checks `name` against the fonts installed on this computer.
pub fn check_font(name: &str) -> Option<FontProblem> {
    if name.eq_ignore_ascii_case(BUNDLED_MONO) {
        return None;
    }
    let mut system = iced::advanced::graphics::text::font_system().write().ok()?;
    let faces: Vec<(Vec<String>, bool)> = system
        .raw()
        .db()
        .faces()
        .map(|face| (face.families.iter().map(|(family, _)| family.clone()).collect(), face.monospaced))
        .collect();
    font_problem(name, &faces)
}

/// The fonts named in the `[gui]` table that this computer can use, with a warning for each that it cannot.
pub fn fonts_from_frontend(frontend: &toml::Table) -> (Option<String>, Option<String>, Vec<String>) {
    let gui = frontend.get("gui").and_then(toml::Value::as_table);
    let mut warnings = Vec::new();
    let mut pick = |role: FontRole| {
        let name = gui.and_then(|gui| gui.get(role.key())).and_then(toml::Value::as_str)?.trim();
        if name.is_empty() {
            return None;
        }
        match check_font(name) {
            None => Some(name.to_string()),
            Some(_) => {
                warnings.push(format!(
                    "gui {} \"{name}\" is not an installed monospaced font; using the default",
                    role.key()
                ));
                None
            }
        }
    };
    let (terminal, code) = (pick(FontRole::Terminal), pick(FontRole::Code));
    (terminal, code, warnings)
}

#[cfg(test)]
mod tests;
