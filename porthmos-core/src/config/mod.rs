pub use porthmos_files::bookmarks;
pub mod file_edit;
mod providers;
pub mod settings;
pub mod snippets;

pub use providers::{
    DEFAULT_CONTEXT_WINDOW, EndpointSettings, MAX_CONTEXT_WINDOW, MIN_CONTEXT_WINDOW, ProviderSettings,
    address_problem, default_address, is_this_computer,
};
pub use settings::{
    AgentSettings, ConnectionSettings, LogsSettings, RedactionSettings, RefreshSetting, RefreshSettings, RefreshTab,
    ReopenMode, SearchSettings, Settings, StartupSettings, UpdateMode, UpdateSettings, default_agent_model,
};

pub struct StartupWarning(pub String);
