//! The settings feature without a UI toolkit: reading `config.toml`, the saved `[gui]` values, colour schemes and `theme.toml`, the state
//! of the settings screen and the command palette, the shortcuts table, and what a frontend does with updates. The widgets live in
//! `porthmos-gui`.

pub mod config;
pub mod palette;
pub mod platform;
pub mod preferences;
pub mod refresh;
pub mod shortcuts;
pub mod theme;
pub mod typed;
pub mod update;
pub mod view_state;
