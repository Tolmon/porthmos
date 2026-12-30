use porthmos_provider::{ProviderId, ProviderKind};

use super::*;

fn parsed(text: &str) -> (ProviderSettings, Vec<String>) {
    let table: toml::Table = toml::from_str(text).unwrap();
    let mut warnings = Vec::new();
    let settings = providers_from_file(table.get("providers").cloned(), &mut warnings);
    (settings, warnings)
}

fn id(text: &str) -> ProviderId {
    ProviderId::parse(text).unwrap()
}

fn entry(address: &str, runs_here: bool, context_window: u64) -> EndpointSettings {
    EndpointSettings { address: address.to_string(), runs_here, context_window }
}

#[test]
fn local_servers_have_defaults_and_compatible_ones_do_not() {
    let (settings, warnings) = parsed("");

    assert_eq!(settings.get(&id("ollama")), Some(entry("http://localhost:11434", false, 16_384)));
    assert_eq!(settings.get(&id("lmstudio")), Some(entry("http://localhost:1234", false, 16_384)));
    assert_eq!(settings.get(&id("llamacpp")), Some(entry("http://localhost:8080", false, 16_384)));
    assert_eq!(settings.get(&id("compatible:gateway")), None);
    assert_eq!(settings.get(&ProviderKind::Anthropic.into()), None);
    assert_eq!(settings.ids(), [id("ollama"), id("lmstudio"), id("llamacpp")]);
    assert!(warnings.is_empty(), "{warnings:?}");
}

#[test]
fn the_tables_load() {
    let (settings, warnings) = parsed(
        "[providers.ollama]\naddress = \" http://127.0.0.1:11500 \"\nruns_here = true\ncontext_window = 32768\n\
         [providers.compatible.gateway]\naddress = \"https://llm.example/v1\"\n\
         [providers.compatible.alpha]\naddress = \"https://alpha.example/v1\"\n",
    );

    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(settings.get(&id("ollama")), Some(entry("http://127.0.0.1:11500", true, 32_768)));
    assert_eq!(settings.get(&id("compatible:gateway")), Some(entry("https://llm.example/v1", false, 16_384)));
    assert_eq!(
        settings.ids(),
        [id("ollama"), id("lmstudio"), id("llamacpp"), id("compatible:alpha"), id("compatible:gateway")]
    );
}

#[test]
fn bad_values_fall_back_with_a_warning() {
    let (settings, warnings) = parsed(
        "[providers.ollama]\naddress = \"http://gpu-box:11434\"\nruns_here = true\ncontext_window = 0\n\
         [providers.lmstudio]\nruns_here = \"yes\"\ncontext_window = \"big\"\n\
         [providers.anthropic]\naddress = \"https://elsewhere.example\"\n\
         [providers.compatible.\"bad name\"]\naddress = \"https://x.example/v1\"\n\
         [providers.compatible.nowhere]\nruns_here = true\n\
         [providers.compatible.secret]\naddress = \"https://user:hunter2@x.example/v1\"\n",
    );

    assert_eq!(settings.get(&id("ollama")), Some(entry("http://localhost:11434", false, 16_384)));
    assert_eq!(settings.get(&id("lmstudio")), Some(entry("http://localhost:1234", false, 16_384)));
    assert_eq!(settings.get(&id("compatible:nowhere")), None);
    assert_eq!(settings.get(&id("compatible:secret")), None);
    assert_eq!(settings.ids().len(), 3);
    assert_eq!(warnings.len(), 8, "{warnings:?}");
    assert!(warnings.iter().all(|warning| !warning.contains("hunter2")), "{warnings:?}");

    let (settings, warnings) = parsed("providers = 3\n");
    assert_eq!(settings, ProviderSettings::default());
    assert_eq!(warnings.len(), 1);
}
