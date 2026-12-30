use porthmos_core::{
    config::{DEFAULT_CONTEXT_WINDOW, EndpointSettings, MAX_CONTEXT_WINDOW, ProviderSettings, default_address},
    i18n,
};
use porthmos_provider::{Address, ProviderId, ProviderKind};

fn warn(warnings: &mut Vec<String>, key: &str, name: &str) {
    warnings.push(i18n::text_with(key, &[("name", name)]));
}

fn context_window(name: &str, value: Option<&toml::Value>, warnings: &mut Vec<String>) -> u64 {
    match value {
        None => DEFAULT_CONTEXT_WINDOW,
        Some(value) => value
            .as_integer()
            .and_then(|count| u64::try_from(count).ok())
            .filter(|count| (1..=MAX_CONTEXT_WINDOW).contains(count))
            .unwrap_or_else(|| {
                warn(warnings, "config.provider_bad_context", name);
                DEFAULT_CONTEXT_WINDOW
            }),
    }
}

fn runs_here(name: &str, value: Option<&toml::Value>, warnings: &mut Vec<String>) -> bool {
    match value {
        None => false,
        Some(value) => value.as_bool().unwrap_or_else(|| {
            warn(warnings, "config.provider_bad_flag", name);
            false
        }),
    }
}

fn entry(provider: &ProviderId, value: &toml::Value, warnings: &mut Vec<String>) -> Option<EndpointSettings> {
    let name = provider.to_string().replace(':', ".");
    let Some(table) = value.as_table() else {
        warn(warnings, "config.provider_not_a_table", &name);
        return None;
    };
    let context_window = context_window(&name, table.get("context_window"), warnings);
    let runs_here = runs_here(&name, table.get("runs_here"), warnings);
    let default = default_address(provider.kind());
    let written = match table.get("address") {
        None => default.map(str::to_string),
        Some(value) => value.as_str().map(|text| text.trim().to_string()),
    };
    match written.filter(|address| Address::parse(address).is_ok()) {
        Some(address) => Some(EndpointSettings { address, runs_here, context_window }),
        None => match default {
            Some(address) => {
                warn(warnings, "config.provider_bad_address", &name);
                Some(EndpointSettings { address: address.to_string(), runs_here: false, context_window })
            }
            None => {
                warn(warnings, "config.provider_no_address", &name);
                None
            }
        },
    }
}

pub(super) fn providers_from_file(file: Option<toml::Value>, warnings: &mut Vec<String>) -> ProviderSettings {
    let mut settings = ProviderSettings::default();
    let Some(file) = file else {
        return settings;
    };
    let Some(table) = file.as_table() else {
        warnings.push(i18n::text("config.providers_not_a_table"));
        return settings;
    };
    let mut entries = Vec::new();
    for (name, value) in table {
        match value.as_table() {
            Some(servers) if name == ProviderKind::Compatible.name() => {
                entries.extend(servers.iter().map(|(server, value)| (format!("{name}:{server}"), value)));
            }
            _ => entries.push((name.clone(), value)),
        }
    }
    for (name, value) in entries {
        let Some(provider) = ProviderId::parse(&name).filter(|provider| provider.kind().is_server()) else {
            warn(warnings, "config.provider_unknown", &name.replace(':', "."));
            continue;
        };
        if let Some(endpoint) = entry(&provider, value, warnings) {
            settings.set(provider, endpoint);
        }
    }
    settings
}

#[cfg(test)]
mod tests;
