//! The desktop platforms, and how each one names the modifier keys.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Linux,
    Windows,
    Mac,
}

impl Platform {
    pub const ALL: [Platform; 3] = [Platform::Linux, Platform::Windows, Platform::Mac];

    pub fn current() -> Platform {
        if cfg!(target_os = "macos") {
            Platform::Mac
        } else if cfg!(target_os = "windows") {
            Platform::Windows
        } else {
            Platform::Linux
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Platform::Linux => "Linux",
            Platform::Windows => "Windows",
            Platform::Mac => "macOS",
        }
    }

    pub fn modifier_names(self) -> [&'static str; 4] {
        match self {
            Platform::Linux => ["Ctrl", "Alt", "Shift", "Super"],
            Platform::Windows => ["Ctrl", "Alt", "Shift", "Win"],
            Platform::Mac => ["\u{2303}", "\u{2325}", "\u{21e7}", "\u{2318}"],
        }
    }
}
