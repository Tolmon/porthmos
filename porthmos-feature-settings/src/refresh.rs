//! The tabs that reload themselves, and where each keeps its setting.

use porthmos_core::{RefreshSetting, RefreshSettings, RefreshTab};

pub const ALL: [RefreshTab; 3] = [RefreshTab::Health, RefreshTab::Services, RefreshTab::Ports];

pub fn setting(settings: &RefreshSettings, tab: RefreshTab) -> &RefreshSetting {
    match tab {
        RefreshTab::Health => &settings.health,
        RefreshTab::Services => &settings.services,
        RefreshTab::Ports => &settings.ports,
    }
}
