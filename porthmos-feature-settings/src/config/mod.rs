//! Reading `config.toml` into the settings the engine is started with.

mod providers;

use std::{fs, path::Path};

use anyhow::Result;
use porthmos_broker::{CommandRules, Mode};
use porthmos_core::{
    Paths,
    agent_policy::{AgentPolicies, AgentPolicy, parse_mode, policy_name},
    app_lock,
    config::{
        StartupWarning,
        settings::{
            AgentSettings, ConnectionSettings, DEFAULT_COMPARE_LIMIT_MIB, DEFAULT_REFRESH_SECONDS,
            DEFAULT_SEARCH_DEPTH, DEFAULT_SEARCH_RESULTS, DEFAULT_UPDATE_INTERVAL_HOURS, EditSettings,
            LOGS_INITIAL_LINES_RANGE, LOGS_MAX_LINES_RANGE, LogsSettings, MAX_AGENT_TIMEOUT_SECS, MAX_AGENT_TOKENS,
            MAX_AGENT_TOOL_RESULT_BYTES, MAX_AGENT_TURNS, MAX_COMPARE_LIMIT_MIB, MAX_PARALLEL_CAP, MAX_REFRESH_SECONDS,
            MAX_SEARCH_DEPTH, MAX_SEARCH_RESULTS, MAX_UPDATE_INTERVAL_HOURS, MIN_COMPARE_LIMIT_MIB,
            MIN_REFRESH_SECONDS, MIN_SEARCH_DEPTH, MIN_SEARCH_RESULTS, MIN_UPDATE_INTERVAL_HOURS, PanelSettings,
            RedactionSettings, RefreshSetting, RefreshSettings, RefreshTab, ReopenMode, SearchSettings, Settings,
            StartupSettings, TerminalSettings, TransferSettings, UpdateMode, UpdateSettings,
        },
    },
    i18n,
    listing::{SortKey, SortOrder, SortSpec},
    persist,
    transfer::conflicts::ConflictPolicy,
};
use porthmos_provider::ProviderId;
use serde::{Deserialize, Serialize};

use providers::providers_from_file;

pub fn load(paths: &Paths) -> Result<(Settings, Vec<StartupWarning>)> {
    load_from(&paths.config_file())
}

fn load_from(path: &Path) -> Result<(Settings, Vec<StartupWarning>)> {
    let contents = match fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok((Settings::default(), Vec::new()));
        }
        Err(err) => return Err(err.into()),
    };

    let file: SettingsFile = match toml::from_str(&contents) {
        Ok(file) => file,
        Err(err) => {
            return Ok((
                Settings::default(),
                vec![StartupWarning(format!(
                    "failed to parse config.toml: {}",
                    persist::toml_problem(&contents, &err)
                ))],
            ));
        }
    };

    let (settings, warnings) = settings_from_file(file);
    Ok((settings, warnings.into_iter().map(StartupWarning).collect()))
}

#[derive(Debug, Default, Deserialize, Serialize)]
struct SettingsFile {
    #[serde(default)]
    panel: PanelSettingsFile,
    #[serde(default)]
    transfers: TransferSettingsFile,
    #[serde(default)]
    edit: EditSettingsFile,
    #[serde(default)]
    terminal: TerminalSettingsFile,
    #[serde(default)]
    update: UpdateSettingsFile,
    #[serde(default)]
    search: SearchSettingsFile,
    #[serde(default)]
    startup: StartupSettingsFile,
    #[serde(default)]
    connection: ConnectionSettingsFile,
    #[serde(default)]
    lock: LockSettingsFile,
    #[serde(default)]
    refresh: RefreshSettingsFile,
    #[serde(default)]
    logs: LogsSettingsFile,
    #[serde(default)]
    redaction: RedactionSettingsFile,
    #[serde(default)]
    agent: AgentSettingsFile,
    #[serde(default)]
    providers: Option<toml::Value>,
    #[serde(default)]
    general: GeneralSettingsFile,
    #[serde(flatten)]
    frontend: toml::Table,
}

#[derive(Debug, Default, Deserialize, Serialize)]
struct GeneralSettingsFile {
    language: Option<String>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
struct TransferSettingsFile {
    max_parallel: Option<i64>,
    on_conflict: Option<String>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
struct SearchSettingsFile {
    preview: Option<bool>,
    max_depth: Option<i64>,
    max_results: Option<i64>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
struct ConnectionSettingsFile {
    reconnect: Option<bool>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
struct RefreshSettingsFile {
    #[serde(default)]
    health: RefreshGroupFile,
    #[serde(default)]
    services: RefreshGroupFile,
    #[serde(default)]
    ports: RefreshGroupFile,
}

#[derive(Debug, Default, Deserialize, Serialize)]
struct RefreshGroupFile {
    auto: Option<toml::Value>,
    interval_seconds: Option<toml::Value>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
struct LogsSettingsFile {
    max_lines: Option<toml::Value>,
    initial_lines: Option<toml::Value>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
struct RedactionSettingsFile {
    never_send_paths: Option<toml::Value>,
    hosts: Option<toml::Value>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
struct AgentSettingsFile {
    provider: Option<toml::Value>,
    model: Option<toml::Value>,
    max_turns: Option<toml::Value>,
    context_limit: Option<toml::Value>,
    output_budget: Option<toml::Value>,
    run_timeout_secs: Option<toml::Value>,
    tool_result_bytes: Option<toml::Value>,
    allow_commands: Option<toml::Value>,
    deny_commands: Option<toml::Value>,
    policies: Option<toml::Value>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
struct LockSettingsFile {
    enabled: Option<bool>,
    idle_minutes: Option<i64>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
struct StartupSettingsFile {
    reopen: Option<String>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
struct UpdateSettingsFile {
    mode: Option<String>,
    interval_hours: Option<i64>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
struct EditSettingsFile {
    auto_upload: Option<bool>,
    editor: Option<String>,
    compare_limit_mib: Option<i64>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
struct TerminalSettingsFile {
    command: Option<String>,
    embedded: Option<bool>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
struct PanelSettingsFile {
    show_hidden: Option<bool>,
    sort_key: Option<String>,
    sort_order: Option<String>,
}

fn refresh_from_file(tab: RefreshTab, file: RefreshGroupFile, warnings: &mut Vec<String>) -> RefreshSetting {
    let name = tab.name();
    let default = RefreshSetting::default();
    let auto = match file.auto {
        None => default.auto,
        Some(toml::Value::Boolean(auto)) => auto,
        Some(_) => {
            warnings.push(format!("refresh.{name}.auto must be true or false, using {}", default.auto));
            default.auto
        }
    };
    let interval_seconds = match file.interval_seconds {
        None => default.interval_seconds,
        Some(toml::Value::Integer(seconds))
            if (MIN_REFRESH_SECONDS as i64..=MAX_REFRESH_SECONDS as i64).contains(&seconds) =>
        {
            seconds as u64
        }
        Some(toml::Value::Integer(_)) => {
            warnings.push(format!(
                "refresh.{name}.interval_seconds must be between {MIN_REFRESH_SECONDS} and {MAX_REFRESH_SECONDS}, using {DEFAULT_REFRESH_SECONDS}"
            ));
            default.interval_seconds
        }
        Some(_) => {
            warnings.push(format!(
                "refresh.{name}.interval_seconds must be a whole number, using {DEFAULT_REFRESH_SECONDS}"
            ));
            default.interval_seconds
        }
    };
    RefreshSetting { auto, interval_seconds }
}

fn logs_value(
    key: &str, value: Option<toml::Value>, range: &std::ops::RangeInclusive<u32>, default: u32,
    warnings: &mut Vec<String>,
) -> u32 {
    match value {
        None => default,
        Some(toml::Value::Integer(count)) if u32::try_from(count).is_ok_and(|count| range.contains(&count)) => {
            count as u32
        }
        Some(toml::Value::Integer(_)) => {
            warnings.push(format!("logs.{key} must be between {} and {}, using {default}", range.start(), range.end()));
            default
        }
        Some(_) => {
            warnings.push(format!("logs.{key} must be a whole number, using {default}"));
            default
        }
    }
}

fn agent_limit(key: &str, value: Option<toml::Value>, max: u64, default: u64, warnings: &mut Vec<String>) -> u64 {
    let default_text = default.to_string();
    match value {
        None => default,
        Some(toml::Value::Integer(count)) if u64::try_from(count).is_ok_and(|count| (1..=max).contains(&count)) => {
            count as u64
        }
        Some(toml::Value::Integer(_)) => {
            warnings.push(i18n::text_with(
                "config.agent_limit_range",
                &[("key", key), ("min", "1"), ("max", &max.to_string()), ("default", &default_text)],
            ));
            default
        }
        Some(_) => {
            warnings.push(i18n::text_with("config.agent_limit_number", &[("key", key), ("default", &default_text)]));
            default
        }
    }
}

fn agent_text(key: &str, value: Option<toml::Value>, warnings: &mut Vec<String>) -> Option<String> {
    match value {
        None => None,
        Some(toml::Value::String(text)) => Some(text),
        Some(_) => {
            warnings.push(i18n::text_with("config.agent_text_type", &[("key", key)]));
            None
        }
    }
}

fn provider_from_text(text: &str) -> Option<ProviderId> {
    let text = text.trim();
    let (kind, name) = text.split_at(text.find(':').unwrap_or(text.len()));
    ProviderId::parse(&format!("{}{name}", kind.to_lowercase()))
}

fn policy_from_file(name: &str, value: toml::Value, warnings: &mut Vec<String>) -> AgentPolicy {
    let before = warnings.len();
    let mut table = match value {
        toml::Value::Table(table) => table,
        _ => {
            warnings.push(format!("agent.policies.{name} must be a table, so it always asks"));
            return AgentPolicy { mode: Mode::Ask, rules: CommandRules::default() };
        }
    };
    let rules = CommandRules {
        allow: path_list(&format!("agent.policies.{name}.allow_commands"), table.remove("allow_commands"), warnings),
        deny: path_list(&format!("agent.policies.{name}.deny_commands"), table.remove("deny_commands"), warnings),
    };
    let mode = match table.remove("mode") {
        None => Mode::Allow,
        Some(value) => value.as_str().and_then(parse_mode).unwrap_or_else(|| {
            warnings.push(format!("agent.policies.{name}.mode must be \"read-only\", \"ask\", \"auto\" or \"allow\""));
            Mode::Ask
        }),
    };
    let mode = if warnings.len() > before { Mode::Ask } else { mode };
    AgentPolicy { mode, rules }
}

fn policies_from_file(value: Option<toml::Value>, warnings: &mut Vec<String>) -> AgentPolicies {
    let table = match value {
        None => return AgentPolicies::new(),
        Some(toml::Value::Table(table)) => table,
        Some(_) => {
            warnings.push("agent.policies must be a table, using none".to_string());
            return AgentPolicies::new();
        }
    };
    let mut policies = AgentPolicies::new();
    for (key, value) in table {
        match policy_name(&key) {
            Some(name) => {
                let policy = policy_from_file(&name, value, warnings);
                policies.insert(name, policy);
            }
            None => warnings.push("an agent policy has an unusable name and was left out".to_string()),
        }
    }
    policies
}

fn agent_from_file(file: AgentSettingsFile, warnings: &mut Vec<String>) -> AgentSettings {
    let default = AgentSettings::default();
    let provider = match agent_text("provider", file.provider, warnings) {
        None => default.provider,
        Some(name) => provider_from_text(&name).unwrap_or_else(|| {
            warnings.push(i18n::text_with(
                "config.agent_unknown_provider",
                &[("value", &name), ("default", &default.provider.to_string())],
            ));
            default.provider.clone()
        }),
    };
    let model = agent_text("model", file.model, warnings).unwrap_or_default();
    let commands = CommandRules {
        allow: path_list("agent.allow_commands", file.allow_commands, warnings),
        deny: path_list("agent.deny_commands", file.deny_commands, warnings),
    };
    let policies = policies_from_file(file.policies, warnings);
    AgentSettings {
        commands,
        policies,
        provider,
        model: model.trim().to_string(),
        max_turns: agent_limit("max_turns", file.max_turns, MAX_AGENT_TURNS.into(), default.max_turns.into(), warnings)
            as u32,
        context_limit: agent_limit(
            "context_limit",
            file.context_limit,
            MAX_AGENT_TOKENS,
            default.context_limit,
            warnings,
        ),
        output_budget: agent_limit(
            "output_budget",
            file.output_budget,
            MAX_AGENT_TOKENS,
            default.output_budget,
            warnings,
        ),
        run_timeout_secs: agent_limit(
            "run_timeout_secs",
            file.run_timeout_secs,
            MAX_AGENT_TIMEOUT_SECS,
            default.run_timeout_secs,
            warnings,
        ),
        tool_result_bytes: agent_limit(
            "tool_result_bytes",
            file.tool_result_bytes,
            MAX_AGENT_TOOL_RESULT_BYTES as u64,
            default.tool_result_bytes as u64,
            warnings,
        ) as usize,
    }
}

fn path_list(key: &str, value: Option<toml::Value>, warnings: &mut Vec<String>) -> Vec<String> {
    let Some(value) = value else {
        return Vec::new();
    };
    let listed: Option<Vec<String>> = match value {
        toml::Value::Array(items) => items
            .into_iter()
            .map(|item| match item {
                toml::Value::String(text) => Some(text.trim().to_string()),
                _ => None,
            })
            .collect(),
        _ => None,
    };
    match listed {
        Some(paths) => paths.into_iter().filter(|path| !path.is_empty()).collect(),
        None => {
            warnings.push(format!("{key} must be a list of text, using none"));
            Vec::new()
        }
    }
}

fn redaction_from_file(file: RedactionSettingsFile, warnings: &mut Vec<String>) -> RedactionSettings {
    let never_send_paths = path_list("redaction.never_send_paths", file.never_send_paths, warnings);
    let mut hosts = std::collections::BTreeMap::new();
    match file.hosts {
        None => {}
        Some(toml::Value::Table(table)) => {
            for (name, value) in table {
                match value {
                    toml::Value::Table(mut entry) => {
                        let key = format!("redaction.hosts.{name}.never_send_paths");
                        hosts.insert(name, path_list(&key, entry.remove("never_send_paths"), warnings));
                    }
                    _ => warnings.push(format!("redaction.hosts.{name} must be a table, ignoring it")),
                }
            }
        }
        Some(_) => warnings.push("redaction.hosts must be a table of connections, ignoring it".to_string()),
    }
    RedactionSettings { never_send_paths, hosts }
}

fn settings_from_file(file: SettingsFile) -> (Settings, Vec<String>) {
    let mut warnings = Vec::new();
    let show_hidden = file.panel.show_hidden.unwrap_or(false);

    let key = match file.panel.sort_key.as_deref() {
        None => SortKey::Name,
        Some(text) => SortKey::parse(text).unwrap_or_else(|| {
            warnings.push(format!("unknown panel.sort_key \"{text}\", using \"name\""));
            SortKey::Name
        }),
    };

    let order = match file.panel.sort_order.as_deref() {
        None | Some("ascending") => SortOrder::Ascending,
        Some("descending") => SortOrder::Descending,
        Some(other) => {
            warnings.push(format!("unknown panel.sort_order \"{other}\", using \"ascending\""));
            SortOrder::Ascending
        }
    };

    let max_parallel = match file.transfers.max_parallel {
        Some(value) if value > MAX_PARALLEL_CAP as i64 => {
            warnings.push(format!("transfers.max_parallel is capped at {MAX_PARALLEL_CAP}, using {MAX_PARALLEL_CAP}"));
            MAX_PARALLEL_CAP
        }
        Some(value) if value >= 1 => value as usize,
        Some(_) => {
            warnings.push("transfers.max_parallel must be at least 1, using 1".to_string());
            1
        }
        None => TransferSettings::default().max_parallel,
    };

    let on_conflict = match file.transfers.on_conflict.as_deref() {
        None | Some("ask") => ConflictPolicy::Ask,
        Some("overwrite") => ConflictPolicy::Overwrite,
        Some("skip") => ConflictPolicy::Skip,
        Some("rename") => ConflictPolicy::Rename,
        Some(other) => {
            warnings.push(format!("unknown transfers.on_conflict \"{other}\", using \"ask\""));
            ConflictPolicy::Ask
        }
    };

    let update_mode = match file.update.mode.as_deref() {
        None | Some("auto") => UpdateMode::Auto,
        Some("notify") => UpdateMode::Notify,
        Some("off") => UpdateMode::Off,
        Some(other) => {
            warnings.push(format!("unknown update.mode \"{other}\", using \"auto\""));
            UpdateMode::Auto
        }
    };

    let update_interval = match file.update.interval_hours {
        None => DEFAULT_UPDATE_INTERVAL_HOURS,
        Some(hours) if (MIN_UPDATE_INTERVAL_HOURS as i64..=MAX_UPDATE_INTERVAL_HOURS as i64).contains(&hours) => {
            hours as u64
        }
        Some(_) => {
            warnings.push(format!(
                "update.interval_hours must be between {MIN_UPDATE_INTERVAL_HOURS} and {MAX_UPDATE_INTERVAL_HOURS}, using {DEFAULT_UPDATE_INTERVAL_HOURS}"
            ));
            DEFAULT_UPDATE_INTERVAL_HOURS
        }
    };

    let compare_limit_mib = match file.edit.compare_limit_mib {
        None => DEFAULT_COMPARE_LIMIT_MIB,
        Some(mib) if (MIN_COMPARE_LIMIT_MIB as i64..=MAX_COMPARE_LIMIT_MIB as i64).contains(&mib) => mib as u64,
        Some(_) => {
            warnings.push(format!(
                "edit.compare_limit_mib must be between {MIN_COMPARE_LIMIT_MIB} and {MAX_COMPARE_LIMIT_MIB}, using {DEFAULT_COMPARE_LIMIT_MIB}"
            ));
            DEFAULT_COMPARE_LIMIT_MIB
        }
    };

    let search_depth = match file.search.max_depth {
        None => DEFAULT_SEARCH_DEPTH,
        Some(depth) if (MIN_SEARCH_DEPTH as i64..=MAX_SEARCH_DEPTH as i64).contains(&depth) => depth as usize,
        Some(_) => {
            warnings.push(format!(
                "search.max_depth must be between {MIN_SEARCH_DEPTH} and {MAX_SEARCH_DEPTH}, using {DEFAULT_SEARCH_DEPTH}"
            ));
            DEFAULT_SEARCH_DEPTH
        }
    };

    let search_results = match file.search.max_results {
        None => DEFAULT_SEARCH_RESULTS,
        Some(count) if (MIN_SEARCH_RESULTS as i64..=MAX_SEARCH_RESULTS as i64).contains(&count) => count as usize,
        Some(_) => {
            warnings.push(format!(
                "search.max_results must be between {MIN_SEARCH_RESULTS} and {MAX_SEARCH_RESULTS}, using {DEFAULT_SEARCH_RESULTS}"
            ));
            DEFAULT_SEARCH_RESULTS
        }
    };

    let reopen = match file.startup.reopen.as_deref() {
        None | Some("off") => ReopenMode::Off,
        Some("ask") => ReopenMode::Ask,
        Some("auto") => ReopenMode::Auto,
        Some(other) => {
            warnings.push(format!("unknown startup.reopen \"{other}\", using \"off\""));
            ReopenMode::Off
        }
    };

    let lock_default = app_lock::DEFAULT_IDLE_MINUTES;
    let idle_minutes = match file.lock.idle_minutes {
        None => lock_default,
        Some(minutes)
            if u64::try_from(minutes).is_ok_and(|minutes| app_lock::IDLE_MINUTES_RANGE.contains(&minutes)) =>
        {
            minutes as u64
        }
        Some(_) => {
            let range = app_lock::IDLE_MINUTES_RANGE;
            warnings.push(format!(
                "lock.idle_minutes must be between {} and {}, using {lock_default}",
                range.start(),
                range.end()
            ));
            lock_default
        }
    };

    let language = match file.general.language.as_deref() {
        None => None,
        Some(setting) if i18n::is_automatic(setting) => None,
        Some(setting) if i18n::is_available(setting.trim()) => Some(setting.trim().to_string()),
        Some(other) => {
            warnings.push(format!("unknown general.language \"{other}\", using the language of the system"));
            None
        }
    };

    let refresh = RefreshSettings {
        health: refresh_from_file(RefreshTab::Health, file.refresh.health, &mut warnings),
        services: refresh_from_file(RefreshTab::Services, file.refresh.services, &mut warnings),
        ports: refresh_from_file(RefreshTab::Ports, file.refresh.ports, &mut warnings),
    };

    let logs_default = LogsSettings::default();
    let logs = LogsSettings {
        max_lines: logs_value(
            "max_lines",
            file.logs.max_lines,
            &LOGS_MAX_LINES_RANGE,
            logs_default.max_lines,
            &mut warnings,
        ),
        initial_lines: logs_value(
            "initial_lines",
            file.logs.initial_lines,
            &LOGS_INITIAL_LINES_RANGE,
            logs_default.initial_lines,
            &mut warnings,
        ),
    };

    let redaction = redaction_from_file(file.redaction, &mut warnings);
    let agent = agent_from_file(file.agent, &mut warnings);
    let providers = providers_from_file(file.providers, &mut warnings);

    (
        Settings {
            panel: PanelSettings { show_hidden, sort: SortSpec { key, order } },
            transfers: TransferSettings { max_parallel, on_conflict },
            edit: EditSettings {
                auto_upload: file.edit.auto_upload.unwrap_or(true),
                editor: file.edit.editor.map(|editor| editor.trim().to_string()).filter(|editor| !editor.is_empty()),
                compare_limit_mib,
            },
            terminal: TerminalSettings {
                command: file
                    .terminal
                    .command
                    .map(|command| command.trim().to_string())
                    .filter(|command| !command.is_empty()),
                embedded: file.terminal.embedded.unwrap_or(true),
            },
            update: UpdateSettings { mode: update_mode, interval_hours: update_interval },
            search: SearchSettings {
                preview: file.search.preview.unwrap_or(false),
                max_depth: search_depth,
                max_results: search_results,
            },
            startup: StartupSettings { reopen },
            connection: ConnectionSettings { reconnect: file.connection.reconnect.unwrap_or(false) },
            lock: app_lock::LockSettings { enabled: file.lock.enabled.unwrap_or(false), idle_minutes },
            refresh,
            logs,
            redaction,
            agent,
            providers,
            language,
            frontend: file.frontend,
        },
        warnings,
    )
}

#[cfg(test)]
mod tests;

#[cfg(all(test, unix))]
mod migration_tests;
