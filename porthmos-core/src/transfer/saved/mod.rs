pub use porthmos_transfers::saved::{SavedJob, SavedMove, render, render_with_moves, unfinished};

use porthmos_transfers::{
    feature::{SavedLoad, SavedStore},
    saved::SavedFile,
};
pub use porthmos_transfers::feature::interrupted_reason;

const SAVED_FILE_MODE: u32 = 0o600;

use crate::{
    Paths,
    persist::{Loaded, read_or_set_aside, toml_problem, write_atomic},
};

/// The unfinished-transfers file in the state folder.
pub(crate) struct FileStore {
    paths: Paths,
}

impl FileStore {
    pub(crate) fn new(paths: Paths) -> Self {
        Self { paths }
    }
}

impl SavedStore for FileStore {
    fn load(&self) -> SavedLoad {
        match load(&self.paths) {
            Loaded::Missing => SavedLoad::Missing,
            Loaded::Ready(jobs) => SavedLoad::Ready(jobs),
            Loaded::SetAside { warning, protected } => SavedLoad::SetAside { warning, protected },
        }
    }

    fn load_moves(&self) -> Vec<SavedMove> {
        load_moves(&self.paths)
    }

    fn save(&self, text: &str) -> anyhow::Result<()> {
        write_atomic(&self.paths.unfinished_transfers_file(), text.as_bytes(), SAVED_FILE_MODE)
    }

    fn remove(&self) {
        let path = self.paths.unfinished_transfers_file();
        if let Err(err) = std::fs::remove_file(&path)
            && err.kind() != std::io::ErrorKind::NotFound
        {
            tracing::debug!("couldn't remove {}: {err}", path.display());
        }
    }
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
