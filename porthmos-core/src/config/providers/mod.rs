use std::collections::BTreeMap;

use porthmos_provider::{Address, AddressError, Endpoint, Locality, ProviderId, ProviderKind};

use crate::i18n;

pub const DEFAULT_CONTEXT_WINDOW: u64 = 16_384;
pub const MIN_CONTEXT_WINDOW: u64 = 8192;
pub const MAX_CONTEXT_WINDOW: u64 = 10_000_000;

const LOCAL: [ProviderKind; 3] = [ProviderKind::Ollama, ProviderKind::LmStudio, ProviderKind::LlamaCpp];

pub fn default_address(kind: ProviderKind) -> Option<&'static str> {
    match kind {
        ProviderKind::Ollama => Some("http://localhost:11434"),
        ProviderKind::LmStudio => Some("http://localhost:1234"),
        ProviderKind::LlamaCpp => Some("http://localhost:8080"),
        ProviderKind::Anthropic
        | ProviderKind::OpenAi
        | ProviderKind::ChatGpt
        | ProviderKind::Compatible
        | ProviderKind::Copilot => None,
    }
}

pub fn address_problem(text: &str) -> Option<String> {
    let key = match Address::parse(text).err()? {
        AddressError::Invalid => "config.address_invalid",
        AddressError::Scheme => "config.address_scheme",
        AddressError::PlainHttp => "config.address_plain_http",
        AddressError::Credentials => "config.address_credentials",
        AddressError::QueryOrFragment => "config.address_query",
    };
    Some(i18n::text(key))
}

pub fn is_this_computer(text: &str) -> bool {
    Address::parse(text).is_ok_and(|address| address.is_this_computer())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndpointSettings {
    pub address: String,
    pub runs_here: bool,
    pub context_window: u64,
}

impl EndpointSettings {
    pub fn endpoint(&self) -> Option<Endpoint> {
        let address = Address::parse(&self.address).ok()?;
        Some(Endpoint { address, runs_here: self.runs_here, context_window: self.context_window })
    }

    fn local_default(kind: ProviderKind) -> Option<Self> {
        let address = default_address(kind)?.to_string();
        Some(Self { address, runs_here: false, context_window: DEFAULT_CONTEXT_WINDOW })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProviderSettings(BTreeMap<ProviderId, EndpointSettings>);

impl ProviderSettings {
    pub fn get(&self, provider: &ProviderId) -> Option<EndpointSettings> {
        self.0.get(provider).cloned().or_else(|| EndpointSettings::local_default(provider.kind()))
    }

    pub fn endpoint(&self, provider: &ProviderId) -> Option<Endpoint> {
        self.get(provider)?.endpoint()
    }

    pub fn runs_locally(&self, provider: &ProviderId) -> bool {
        self.endpoint(provider).is_some_and(|endpoint| endpoint.locality() == Locality::Local)
    }

    pub fn set(&mut self, provider: ProviderId, settings: EndpointSettings) {
        if provider.kind().is_server() {
            self.0.insert(provider, settings);
        }
    }

    pub fn remove(&mut self, provider: &ProviderId) {
        self.0.remove(provider);
    }

    pub fn ids(&self) -> Vec<ProviderId> {
        let added = self.0.keys().filter(|provider| provider.kind() == ProviderKind::Compatible).cloned();
        LOCAL.into_iter().map(ProviderId::from).chain(added).collect()
    }
}

#[cfg(test)]
mod tests;
