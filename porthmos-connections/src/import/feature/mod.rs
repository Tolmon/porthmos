//! Reading another program's connections and saving the chosen ones, as the engine runs it.
//!
//! The engine calls the methods for the user's commands. Results go out as [`Output`]s; the finished read arrives
//! through [`Feature::handle_command`].

use std::{collections::HashSet, path::PathBuf, sync::Arc};

use porthmos_kernel::{Context, Envelope, Feature, FeatureId, Message, Severity, tasks::Scope};
use porthmos_protocol::Protocol;
use porthmos_storage::paths::Paths;
use porthmos_vfs::Environment;

use super::{ImportError, ImportPlan, ImportSource, Verdict, read_plan};
use crate::{
    i18n,
    profiles::{self, ConnectionProfile, store},
};

pub const ID: FeatureId = FeatureId("import");

const READ_FAILED: &str = "Couldn't read the connections to import";

/// What the feature tells the desktop.
#[derive(Debug, Clone)]
pub enum Output {
    PlanReady(Arc<ImportPlan>),
    ReadFailed { import_id: u64, message: Message },
    Done { import_id: u64, added: usize, skipped: usize },
}

/// What the engine knows that decides which names are taken and which protocols can be imported.
#[derive(Clone, Copy)]
pub struct Known<'a> {
    pub paths: &'a Paths,
    pub protocols: &'a [Arc<dyn Protocol>],
    pub env: &'a Environment,
}

/// The import ran: the connections list is out of date, and this is why rows were skipped, if any were.
pub struct Ran {
    pub skipped_reason: Option<String>,
}

/// What the reading task reports back.
struct ReadFinished {
    import_id: u64,
    result: Result<ImportPlan, ImportError>,
}

#[derive(Default)]
pub struct Import {
    requested: Option<u64>,
    plan: Option<Arc<ImportPlan>>,
}

fn taken_connection_names(known: Known<'_>) -> anyhow::Result<HashSet<String>> {
    Ok(profiles::list_all(known.paths, known.protocols, known.env)?
        .into_iter()
        .filter(|entry| !entry.source.is_orphan_labels())
        .map(|entry| entry.name)
        .collect())
}

fn emit(cx: &Context<'_>, output: Output) {
    cx.emit(ID, output);
}

impl Import {
    fn forget(&mut self, cx: &Context<'_>) {
        self.requested = None;
        self.plan = None;
        cx.tasks().cancel(Scope::Import);
        cx.tasks().forget(Scope::Import);
    }

    pub fn read(&mut self, cx: &Context<'_>, known: Known<'_>, import_id: u64, source: ImportSource, path: PathBuf) {
        self.forget(cx);
        let taken = match taken_connection_names(known) {
            Ok(taken) => taken,
            Err(err) => {
                let message = Message::with_cause(READ_FAILED, &err);
                return emit(cx, Output::ReadFailed { import_id, message });
            }
        };
        self.requested = Some(import_id);
        let protocols = known.protocols.to_vec();
        let outbox = cx.outbox();
        cx.tasks().spawn("import-read", Scope::Import, move |_cancel| async move {
            let result = tokio::task::spawn_blocking(move || read_plan(import_id, source, &path, &protocols, &taken))
                .await
                .unwrap_or_else(|_| Err(ImportError::Unreadable("the reader stopped unexpectedly".to_string())));
            outbox(Envelope::new(ID, ReadFinished { import_id, result }));
        });
    }

    fn read_finished(&mut self, cx: &Context<'_>, import_id: u64, result: Result<ImportPlan, ImportError>) {
        if self.requested != Some(import_id) {
            return;
        }
        match result {
            Ok(plan) => {
                let plan = Arc::new(plan);
                self.plan = Some(plan.clone());
                emit(cx, Output::PlanReady(plan));
            }
            Err(err) => {
                self.requested = None;
                let message = Message::with_cause(READ_FAILED, &err);
                emit(cx, Output::ReadFailed { import_id, message });
            }
        }
    }

    pub fn cancel(&mut self, cx: &Context<'_>, import_id: u64) {
        if self.requested == Some(import_id) {
            self.forget(cx);
        }
    }

    /// `None` when nothing was imported: there is no such plan, or the saved connections could not be read.
    pub fn run(&mut self, cx: &Context<'_>, known: Known<'_>, import_id: u64, rows: Vec<u32>) -> Option<Ran> {
        let plan = self.plan.clone().filter(|plan| plan.import_id == import_id)?;
        let mut taken = match taken_connection_names(known) {
            Ok(taken) => taken,
            Err(err) => {
                cx.report(Severity::Error, Message::with_cause(READ_FAILED, &err));
                return None;
            }
        };
        self.forget(cx);

        let mut profiles = Vec::new();
        let mut skipped = 0;
        let mut first_reason: Option<String> = None;
        for index in rows {
            match row_profile(&plan, index, &mut taken) {
                Ok(profile) => profiles.push(profile),
                Err(reason) => {
                    skipped += 1;
                    first_reason.get_or_insert(reason);
                }
            }
        }
        let mut added = profiles.len();
        if !profiles.is_empty()
            && let Err(err) = store::save_many(known.paths, &profiles)
        {
            skipped += added;
            added = 0;
            first_reason.get_or_insert(i18n::text_with("import.save_failed", &[("cause", &format!("{err:#}"))]));
        }
        emit(cx, Output::Done { import_id, added, skipped });
        let skipped_reason = first_reason.map(|reason| {
            i18n::text_with("import.skipped_reason", &[("skipped", &skipped.to_string()), ("reason", &reason)])
        });
        Some(Ran { skipped_reason })
    }
}

fn row_profile(plan: &ImportPlan, index: u32, taken: &mut HashSet<String>) -> Result<ConnectionProfile, String> {
    let row = plan.rows.get(index as usize).ok_or_else(|| i18n::text("import.not_in_list"))?;
    let candidate = match (&row.verdict, &row.candidate) {
        (Verdict::New, Some(candidate)) => candidate,
        _ => return Err(i18n::text_with("import.cannot_import", &[("name", &row.name)])),
    };
    if !taken.insert(candidate.name.clone()) {
        return Err(i18n::text_with("import.already_exists", &[("name", &candidate.name)]));
    }
    Ok(ConnectionProfile {
        environment: None,
        local_model_only: false,
        color: None,
        policy: None,
        name: candidate.name.clone(),
        protocol: candidate.protocol.clone(),
        host: candidate.host.clone(),
        port: candidate.port,
        username: candidate.username.clone(),
        group: candidate.group.clone(),
        tags: Vec::new(),
        in_keyring: Vec::new(),
        options: candidate.options.clone(),
    })
}

impl Feature for Import {
    fn id(&self) -> FeatureId {
        ID
    }

    fn handle_command(&mut self, cx: &Context<'_>, command: Envelope) {
        match command.take::<ReadFinished>() {
            Ok(finished) => self.read_finished(cx, finished.import_id, finished.result),
            Err(other) => tracing::warn!("the import feature cannot read {other:?}"),
        }
    }
}
