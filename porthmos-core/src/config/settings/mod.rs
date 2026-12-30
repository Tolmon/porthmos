use super::ProviderSettings;
use crate::agent_policy::AgentPolicies;
use porthmos_agent::AgentConfig;
use porthmos_broker::CommandRules;
use porthmos_provider::{ProviderId, ProviderKind};

use crate::{listing::SortSpec, transfer::conflicts::ConflictPolicy};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PanelSettings {
    pub show_hidden: bool,
    pub sort: SortSpec,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditSettings {
    pub auto_upload: bool,
    pub editor: Option<String>,
    pub compare_limit_mib: u64,
}

pub const DEFAULT_COMPARE_LIMIT_MIB: u64 = 1;
pub const MIN_COMPARE_LIMIT_MIB: u64 = 1;
pub const MAX_COMPARE_LIMIT_MIB: u64 = 64;
const BYTES_PER_MIB: u64 = 1024 * 1024;

impl Default for EditSettings {
    fn default() -> Self {
        Self { auto_upload: true, editor: None, compare_limit_mib: DEFAULT_COMPARE_LIMIT_MIB }
    }
}

impl EditSettings {
    pub fn compare_limit_bytes(&self) -> u64 {
        self.compare_limit_mib * BYTES_PER_MIB
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalSettings {
    pub command: Option<String>,
    pub embedded: bool,
}

impl Default for TerminalSettings {
    fn default() -> Self {
        Self { command: None, embedded: true }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum UpdateMode {
    #[default]
    Auto,
    Notify,
    Off,
}

pub const MIN_UPDATE_INTERVAL_HOURS: u64 = 1;
pub const MAX_UPDATE_INTERVAL_HOURS: u64 = 720;
pub const DEFAULT_UPDATE_INTERVAL_HOURS: u64 = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UpdateSettings {
    pub mode: UpdateMode,
    pub interval_hours: u64,
}

impl Default for UpdateSettings {
    fn default() -> Self {
        Self { mode: UpdateMode::Auto, interval_hours: DEFAULT_UPDATE_INTERVAL_HOURS }
    }
}

pub const DEFAULT_SEARCH_DEPTH: usize = 16;
pub const MIN_SEARCH_DEPTH: usize = 1;
pub const MAX_SEARCH_DEPTH: usize = 64;
pub const DEFAULT_SEARCH_RESULTS: usize = 1000;
pub const MIN_SEARCH_RESULTS: usize = 10;
pub const MAX_SEARCH_RESULTS: usize = 10000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchSettings {
    pub preview: bool,
    pub max_depth: usize,
    pub max_results: usize,
}

impl Default for SearchSettings {
    fn default() -> Self {
        Self { preview: false, max_depth: DEFAULT_SEARCH_DEPTH, max_results: DEFAULT_SEARCH_RESULTS }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ReopenMode {
    #[default]
    Off,
    Ask,
    Auto,
}

impl ReopenMode {
    pub fn id(self) -> &'static str {
        match self {
            ReopenMode::Off => "off",
            ReopenMode::Ask => "ask",
            ReopenMode::Auto => "auto",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ConnectionSettings {
    pub reconnect: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StartupSettings {
    pub reopen: ReopenMode,
}

pub const MAX_PARALLEL_CAP: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferSettings {
    pub max_parallel: usize,
    pub on_conflict: ConflictPolicy,
}

impl Default for TransferSettings {
    fn default() -> Self {
        Self { max_parallel: 4, on_conflict: ConflictPolicy::Ask }
    }
}

pub const DEFAULT_REFRESH_SECONDS: u64 = 10;
pub const MIN_REFRESH_SECONDS: u64 = 2;
pub const MAX_REFRESH_SECONDS: u64 = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefreshSetting {
    pub auto: bool,
    pub interval_seconds: u64,
}

impl Default for RefreshSetting {
    fn default() -> Self {
        Self { auto: false, interval_seconds: DEFAULT_REFRESH_SECONDS }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RefreshSettings {
    pub health: RefreshSetting,
    pub services: RefreshSetting,
    pub ports: RefreshSetting,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshTab {
    Health,
    Services,
    Ports,
}

impl RefreshTab {
    pub fn name(self) -> &'static str {
        match self {
            RefreshTab::Health => "health",
            RefreshTab::Services => "services",
            RefreshTab::Ports => "ports",
        }
    }
}

pub const LOGS_MAX_LINES_RANGE: std::ops::RangeInclusive<u32> = 1000..=200000;
pub const LOGS_INITIAL_LINES_RANGE: std::ops::RangeInclusive<u32> = 0..=5000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LogsSettings {
    pub max_lines: u32,
    pub initial_lines: u32,
}

impl Default for LogsSettings {
    fn default() -> Self {
        Self { max_lines: 20000, initial_lines: 500 }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RedactionSettings {
    pub never_send_paths: Vec<String>,
    pub hosts: std::collections::BTreeMap<String, Vec<String>>,
}

pub const MAX_AGENT_TURNS: u32 = 1000;
pub const MAX_AGENT_TOKENS: u64 = 10_000_000;
pub const MAX_AGENT_TIMEOUT_SECS: u64 = 86_400;
pub const MAX_AGENT_TOOL_RESULT_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentSettings {
    pub provider: ProviderId,
    pub model: String,
    pub max_turns: u32,
    pub context_limit: u64,
    pub output_budget: u64,
    pub run_timeout_secs: u64,
    pub tool_result_bytes: usize,
    pub commands: CommandRules,
    pub policies: AgentPolicies,
}

pub fn default_agent_model(provider: ProviderKind) -> &'static str {
    match provider {
        ProviderKind::Anthropic => "claude-sonnet-5-5",
        ProviderKind::OpenAi => "",
        ProviderKind::ChatGpt => porthmos_provider::CHATGPT_AUTO_MODEL,
        ProviderKind::Copilot => porthmos_provider::COPILOT_AUTO_MODEL,
        ProviderKind::Ollama | ProviderKind::LmStudio | ProviderKind::LlamaCpp | ProviderKind::Compatible => "",
    }
}

impl Default for AgentSettings {
    fn default() -> Self {
        let agent = AgentConfig::default();
        Self {
            provider: ProviderKind::Anthropic.into(),
            model: String::new(),
            max_turns: agent.max_turns,
            context_limit: agent.context_limit,
            output_budget: agent.output_budget,
            run_timeout_secs: agent.run_timeout.as_secs(),
            tool_result_bytes: agent.tool_result_bytes,
            commands: CommandRules::default(),
            policies: AgentPolicies::new(),
        }
    }
}

impl AgentSettings {
    pub fn effective_model(&self) -> &str {
        if self.model.is_empty() { default_agent_model(self.provider.kind()) } else { &self.model }
    }

    pub fn config(&self) -> AgentConfig {
        AgentConfig {
            model: self.effective_model().to_string(),
            max_turns: self.max_turns,
            context_limit: self.context_limit,
            output_budget: self.output_budget,
            run_timeout: std::time::Duration::from_secs(self.run_timeout_secs),
            tool_result_bytes: self.tool_result_bytes,
            ..AgentConfig::default()
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Settings {
    pub panel: PanelSettings,
    pub transfers: TransferSettings,
    pub edit: EditSettings,
    pub terminal: TerminalSettings,
    pub update: UpdateSettings,
    pub search: SearchSettings,
    pub startup: StartupSettings,
    pub connection: ConnectionSettings,
    pub lock: crate::app_lock::LockSettings,
    pub refresh: RefreshSettings,
    pub logs: LogsSettings,
    pub redaction: RedactionSettings,
    pub agent: AgentSettings,
    pub providers: ProviderSettings,
    pub language: Option<String>,
    pub frontend: toml::Table,
}
