use super::*;

#[test]
fn the_embedded_keys_parse() {
    assert!(!TRUSTED_PUBLIC_KEYS.is_empty());
    assert_eq!(trusted_keys().len(), TRUSTED_PUBLIC_KEYS.len());
}

#[test]
fn each_channel_has_its_own_feed_url() {
    for (running, feed) in [("2026.5.0", "gui-stable"), ("2026.5.0-dev.1", "gui-preview")] {
        assert_eq!(
            manifest_url(GUI, &running.parse().unwrap()),
            format!("https://github.com/Tolmon/porthmos/releases/download/{feed}/latest.json")
        );
    }
}
