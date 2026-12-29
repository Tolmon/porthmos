use crate::shortcuts::Action;

pub use porthmos_feature_settings::palette::Group;
#[cfg(test)]
pub use porthmos_feature_settings::palette::MAX_HITS;

pub type Target = porthmos_feature_settings::palette::Target<Action>;
pub type Entry = porthmos_feature_settings::palette::Entry<Action>;
pub type PaletteState = porthmos_feature_settings::palette::PaletteState<Action>;

#[cfg(test)]
mod tests;
