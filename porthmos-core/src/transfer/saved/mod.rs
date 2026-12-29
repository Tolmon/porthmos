pub use porthmos_transfers::saved::{SavedJob, SavedMove, render, render_with_moves, unfinished};

use porthmos_transfers::saved::SavedFile;

use crate::{
    Message, Paths,
    persist::{Loaded, read_or_set_aside, toml_problem},
};

pub fn interrupted_reason() -> Message {
    Message::from(crate::i18n::text("transfer.interrupted"))
}

pub fn load_moves(paths: &Paths) -> Vec<SavedMove> {
    std::fs::read_to_string(paths.unfinished_transfers_file())
        .ok()
        .and_then(|text| toml::from_str::<SavedFile>(&text).ok())
        .map(|file| file.moves)
        .unwrap_or_default()
}

pub fn load(paths: &Paths) -> Loaded<Vec<SavedJob>> {
    read_or_set_aside(&paths.unfinished_transfers_file(), "unfinished transfers", |text| {
        toml::from_str::<SavedFile>(text).map(|file| file.jobs).map_err(|err| toml_problem(text, &err))
    })
}

#[cfg(test)]
mod tests;
