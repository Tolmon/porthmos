//! Lends the connections' import feature what the engine knows.

use std::path::PathBuf;

use porthmos_connections::import::feature::{Import, Known, Output};
use porthmos_kernel::Context;

use super::super::{Engine, Event};
use crate::{Severity, import::ImportSource};

impl From<Output> for Event {
    fn from(output: Output) -> Self {
        match output {
            Output::PlanReady(plan) => Event::ImportPlanReady(plan),
            Output::ReadFailed { import_id, message } => Event::ImportReadFailed { import_id, message },
            Output::Done { import_id, added, skipped } => Event::ImportDone { import_id, added, skipped },
        }
    }
}

impl Engine {
    /// Lends the import feature out for one call, the same way as the other features.
    pub(crate) fn with_import<R>(&mut self, call: impl FnOnce(&mut Import, &Context<'_>, Known<'_>) -> R) -> R {
        let mut import = std::mem::take(&mut self.import);
        let known = Known { paths: &self.host.paths, protocols: &self.host.protocols, env: &self.host.env };
        let result = call(&mut import, &Context::new(&*self), known);
        self.import = import;
        result
    }

    pub(crate) fn read_import(&mut self, import_id: u64, source: ImportSource, path: PathBuf) {
        self.with_import(|import, cx, known| import.read(cx, known, import_id, source, path));
    }

    pub(crate) fn cancel_import(&mut self, import_id: u64) {
        self.with_import(|import, cx, _| import.cancel(cx, import_id));
    }

    pub(crate) fn run_import(&mut self, import_id: u64, rows: Vec<u32>) {
        let Some(ran) = self.with_import(|import, cx, known| import.run(cx, known, import_id, rows)) else {
            return;
        };
        self.list_profiles();
        if let Some(reason) = ran.skipped_reason {
            self.report(Severity::Warning, reason);
        }
    }
}

#[cfg(test)]
mod tests;
