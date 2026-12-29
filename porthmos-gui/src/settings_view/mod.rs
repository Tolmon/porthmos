use std::collections::HashMap;

use porthmos_core::config::ProviderSettings;
use porthmos_core::i18n::label as tr;
use porthmos_core::{ModelInfo, ProviderId, ProviderKind};
pub use porthmos_feature_settings::preferences::{
    BUNDLED_MONO, DEFAULT_TEXT_SIZE, DateFormat, FontProblem, FontRole, GuiSettings, LogsField, RowDensity,
    StartFolder, compare_limit_from_text, date_format_from_frontend, editor_from_text, font_problem,
    interface_from_frontend, logs_bounds, logs_initial_lines_from_text, logs_max_lines_from_text, logs_range_text,
    refresh_seconds_from_text, search_depth_from_text, search_results_from_text, start_folder_from_frontend,
    start_folder_from_text, text_size_from_text,
};

use crate::dialogs::Typed;

use crate::shortcuts::{Action, Platform};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleList {
    Allow,
    Deny,
    PolicyAllow,
    PolicyDeny,
    NeverSend,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsSection {
    Language,
    Shortcuts,
    Appearance,
    Editing,
    Terminal,
    Search,
    Startup,
    Connections,
    Updates,
    Refresh,
    Logs,
    Agent,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AgentPage {
    #[default]
    Model,
    Rules,
    Policies,
    Privacy,
}

impl AgentPage {
    pub const ALL: [AgentPage; 4] = [AgentPage::Model, AgentPage::Rules, AgentPage::Policies, AgentPage::Privacy];

    pub fn title(self) -> String {
        match self {
            AgentPage::Model => tr("Model"),
            AgentPage::Rules => tr("Rules"),
            AgentPage::Policies => tr("Policies"),
            AgentPage::Privacy => tr("Privacy"),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SettingsCategory {
    #[default]
    General,
    Appearance,
    Files,
    Terminal,
    Connections,
    Shortcuts,
    Agent,
}

impl SettingsCategory {
    pub const ALL: [SettingsCategory; 7] = [
        SettingsCategory::General,
        SettingsCategory::Appearance,
        SettingsCategory::Files,
        SettingsCategory::Terminal,
        SettingsCategory::Connections,
        SettingsCategory::Shortcuts,
        SettingsCategory::Agent,
    ];

    pub fn title(self) -> String {
        match self {
            SettingsCategory::General => tr("General"),
            SettingsCategory::Appearance => tr("Appearance"),
            SettingsCategory::Files => tr("Files and editing"),
            SettingsCategory::Terminal => tr("Terminal"),
            SettingsCategory::Connections => tr("Connections"),
            SettingsCategory::Shortcuts => tr("Shortcuts"),
            SettingsCategory::Agent => tr("Agent"),
        }
    }

    pub fn sections(self) -> &'static [SettingsSection] {
        match self {
            SettingsCategory::General => &[
                SettingsSection::Language,
                SettingsSection::Startup,
                SettingsSection::Updates,
                SettingsSection::Refresh,
                SettingsSection::Logs,
            ],
            SettingsCategory::Appearance => &[SettingsSection::Appearance],
            SettingsCategory::Files => &[SettingsSection::Editing, SettingsSection::Search],
            SettingsCategory::Terminal => &[SettingsSection::Terminal],
            SettingsCategory::Connections => &[SettingsSection::Connections],
            SettingsCategory::Shortcuts => &[SettingsSection::Shortcuts],
            SettingsCategory::Agent => &[SettingsSection::Agent],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypedField {
    Editor,
    CompareLimit,
    SearchDepth,
    TextSize,
    SearchResults,
    Terminal,
    StartFolder,
    Font(FontRole),
    Refresh(porthmos_core::RefreshTab),
    Logs(LogsField),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsMessage {
    Error(String),
    Note(String),
}

#[derive(Debug)]
pub struct SettingsState {
    pub category: SettingsCategory,
    pub search: String,
    pub keys_for: Platform,
    pub capturing: Option<Action>,
    pub unsaved: Option<TypedField>,
    pub editor_text: String,
    pub compare_limit_text: String,
    pub search_depth_text: String,
    pub text_size_text: String,
    pub search_results_text: String,
    pub terminal_text: String,
    pub start_folder_text: String,
    pub terminal_font_text: String,
    pub code_font_text: String,
    pub refresh_text: [String; 3],
    pub logs_max_text: String,
    pub logs_initial_text: String,
    pub agent_model_text: String,
    pub allow_text: String,
    pub deny_text: String,
    pub policy_viewed: Option<String>,
    pub never_send_host: Option<String>,
    pub never_send_text: String,
    pub policy_name_text: String,
    pub policy_allow_text: String,
    pub policy_deny_text: String,
    pub agent_page: AgentPage,
    pub agent_viewed: ProviderId,
    pub agent_key: Typed,
    pub agent_has_key: HashMap<ProviderId, bool>,
    pub agent_address_text: String,
    pub agent_context_text: String,
    pub agent_server_name: String,
    pub agent_server_address: String,
    pub message: Option<SettingsMessage>,
}

impl SettingsState {
    pub fn new(settings: &GuiSettings) -> Self {
        let mut state = Self {
            category: SettingsCategory::default(),
            search: String::new(),
            keys_for: Platform::current(),
            capturing: None,
            unsaved: None,
            editor_text: settings.editor.clone().unwrap_or_default(),
            compare_limit_text: settings.compare_limit_mib.to_string(),
            search_depth_text: settings.search_max_depth.to_string(),
            text_size_text: settings.text_size.to_string(),
            search_results_text: settings.search_max_results.to_string(),
            terminal_text: settings.terminal.clone().unwrap_or_default(),
            terminal_font_text: settings.terminal_font.clone().unwrap_or_default(),
            code_font_text: settings.code_font.clone().unwrap_or_default(),
            start_folder_text: match &settings.start_folder {
                StartFolder::Fixed(path) => path.clone(),
                _ => String::new(),
            },
            refresh_text: crate::refresh::ALL
                .map(|tab| crate::refresh::setting(&settings.refresh, tab).interval_seconds.to_string()),
            logs_max_text: settings.logs.max_lines.to_string(),
            logs_initial_text: settings.logs.initial_lines.to_string(),
            agent_model_text: settings.agent_model.clone(),
            allow_text: String::new(),
            deny_text: String::new(),
            policy_viewed: None,
            never_send_host: None,
            never_send_text: String::new(),
            policy_name_text: String::new(),
            policy_allow_text: String::new(),
            policy_deny_text: String::new(),
            agent_page: AgentPage::default(),
            agent_viewed: settings.agent_provider.clone(),
            agent_key: Typed::default(),
            agent_has_key: HashMap::new(),
            agent_address_text: String::new(),
            agent_context_text: String::new(),
            agent_server_name: String::new(),
            agent_server_address: String::new(),
            message: None,
        };
        state.show_endpoint(&settings.providers);
        state
    }

    pub fn show_endpoint(&mut self, providers: &ProviderSettings) {
        let shown = providers.get(&self.agent_viewed);
        self.agent_address_text = shown.as_ref().map(|settings| settings.address.clone()).unwrap_or_default();
        self.agent_context_text = shown.map(|settings| settings.context_window.to_string()).unwrap_or_default();
    }
}

pub const COPILOT_USAGE_URL: &str = "https://github.com/settings/copilot";

pub const PROVIDERS: [ProviderKind; 4] =
    [ProviderKind::Anthropic, ProviderKind::OpenAi, ProviderKind::ChatGpt, ProviderKind::Copilot];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum CopilotSignIn {
    #[default]
    Idle,
    Confirming {
        bytes: u64,
    },
    Downloading {
        done: u64,
        total: u64,
    },
    Waiting {
        /// Empty until GitHub has answered.
        code: String,
    },
    Failed(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ChatGptSignIn {
    #[default]
    Idle,
    Waiting,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelList {
    Loading,
    Ready(Vec<ModelInfo>),
    NeedsKey,
    Failed(String),
}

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

pub fn setting_matches(query: &str, texts: &[&str]) -> bool {
    let query = query.trim().to_lowercase();
    query.is_empty() || texts.iter().any(|text| text.to_lowercase().contains(&query))
}

impl SettingsState {
    pub fn rule_text(&self, list: RuleList) -> &str {
        match list {
            RuleList::Allow => &self.allow_text,
            RuleList::Deny => &self.deny_text,
            RuleList::PolicyAllow => &self.policy_allow_text,
            RuleList::PolicyDeny => &self.policy_deny_text,
            RuleList::NeverSend => &self.never_send_text,
        }
    }

    pub fn rule_text_mut(&mut self, list: RuleList) -> &mut String {
        match list {
            RuleList::Allow => &mut self.allow_text,
            RuleList::Deny => &mut self.deny_text,
            RuleList::PolicyAllow => &mut self.policy_allow_text,
            RuleList::PolicyDeny => &mut self.policy_deny_text,
            RuleList::NeverSend => &mut self.never_send_text,
        }
    }
}

#[cfg(test)]
mod tests;
