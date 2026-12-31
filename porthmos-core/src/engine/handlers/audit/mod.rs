use porthmos_audit::{Actor, AuditLog, MAX_TEXT_CHARS, Outcome, Record, Verdict, read};
use porthmos_broker::Details;
use porthmos_monitor::hides_or_reorders_text;
use porthmos_redact::{PathRules, redact_text};

use super::super::{AuditStatus, Engine, Event, Internal, SessionId};
use crate::{
    EnvironmentTier, Message, Severity,
    config::file_edit::{self, Edit},
    engine::Reporter,
    i18n,
    local_data::{self, audit::SealedAudit},
    tasks::Scope,
};

const AUDIT_SHOWN: usize = 1000;

/// The owner's own actions that change a server. A snippet also leaves a `run_command` entry, so only its own counts.
const OWNER_CHANGES: [&str; 17] = [
    "container",
    "create_folder",
    "delete",
    "delete_after_move",
    "docker",
    "install_key",
    "plan.apply",
    "plan.approve",
    "plan.revert",
    "process",
    "remove_key",
    "rename",
    "service",
    "set_permissions",
    "snippet",
    "ssh_ca.trust",
    "upload",
];

fn can_change_server(record: &Record) -> bool {
    match record.actor {
        Actor::User => OWNER_CHANGES.contains(&record.action.as_str()),
        Actor::Agent(_) => porthmos_broker::changes_server(&record.action),
        _ => false,
    }
}

#[derive(Clone)]
pub(crate) struct OwnerTrail {
    log: Option<SealedAudit>,
    reporter: Reporter,
    connection: String,
    environment: String,
}

impl OwnerTrail {
    pub(crate) fn record(&self, action: &str, outcome: Outcome, summary: &str) {
        let summary = safe_summary(summary);
        let details = Details {
            connection: &self.connection,
            environment: &self.environment,
            summary: &summary,
            ..Details::default()
        };
        let entry = details.entry(Actor::User, action, outcome);
        if self.log.as_ref().is_some_and(|log| log.append(entry).is_err()) {
            self.reporter.report(Severity::Warning, Message::new(i18n::text("audit.owner_write_failed")));
        }
    }

    pub(crate) fn result<T, E>(&self, action: &str, summary: &str, result: &Result<T, E>) {
        let outcome = if result.is_ok() { Outcome::Ok } else { Outcome::Failed };
        self.record(action, outcome, summary);
    }
}

fn safe_summary(text: &str) -> String {
    redact_text(text)
        .text
        .chars()
        .map(|character| if character.is_control() || hides_or_reorders_text(character) { ' ' } else { character })
        .take(MAX_TEXT_CHARS)
        .collect()
}

impl Engine {
    pub(crate) fn trail(&self, connection: String) -> OwnerTrail {
        let environment = self
            .connection_entry(&connection)
            .and_then(|entry| entry.environment.as_deref().and_then(EnvironmentTier::parse))
            .map(|tier| tier.as_str().to_string())
            .unwrap_or_default();
        OwnerTrail { log: self.audit.clone(), reporter: self.reporter.clone(), connection, environment }
    }

    pub(crate) fn trail_of(&self, session: SessionId) -> OwnerTrail {
        let mut trail = self.trail(self.session_name(session));
        if let Some(parent) = self.book.container_sessions.get(&session) {
            trail.environment = self.trail(self.session_name(*parent)).environment;
        }
        trail
    }

    pub(crate) fn open_audit(&mut self) {
        let path = self.host.paths.audit_file();
        // a rewrite that was cut short is finished before anything is added to the log
        if let Err(error) = local_data::audit::recover(&path) {
            self.report(Severity::Warning, i18n::text_with("audit.open_failed", &[("error", &format!("{error:#}"))]));
            self.audit = None;
            self.tool_run.use_audit(None);
            return;
        }
        match AuditLog::open(&path, self.host.clock) {
            Ok(log) => self.audit = Some(SealedAudit::new(log, self.history.store.data())),
            Err(error) => {
                self.audit = None;
                self.report(Severity::Warning, i18n::text_with("audit.open_failed", &[("error", &error.to_string())]));
            }
        }
        self.tool_run.use_audit(self.audit.clone());
    }

    pub(crate) fn verify_audit(&self) {
        let internal = self.internal.clone();
        let path = self.audit.as_ref().map(|log| log.path().to_path_buf());
        self.tasks.spawn("verify-audit", Scope::Background, move |_| async move {
            let status = match path {
                Some(path) => match tokio::task::spawn_blocking(move || read(&path, 0)).await {
                    Ok(Ok((_, verdict))) => status_of(verdict),
                    _ => AuditStatus::Unavailable,
                },
                None => AuditStatus::Unavailable,
            };
            let _ = internal.send(Internal::AuditVerified(status));
        });
    }

    pub(crate) fn read_audit(&self) {
        self.read_entries(AUDIT_SHOWN, |_| true, |records, status| Internal::AuditRead { records, status });
    }

    /// The whole log, so that reads cannot push an old change out of its history.
    pub(crate) fn read_change_audit(&self) {
        self.read_entries(usize::MAX, can_change_server, |records, status| Internal::ChangeAuditRead {
            records,
            status,
        });
    }

    /// The whole log, so that agent calls cannot push an old plan out of its history.
    pub(crate) fn read_plan_audit(&self) {
        self.read_entries(
            usize::MAX,
            |record| record.action.starts_with("plan."),
            |records, status| Internal::PlanAuditRead { records, status },
        );
    }

    fn read_entries(
        &self, limit: usize, wanted: fn(&Record) -> bool, answer: fn(Vec<Record>, AuditStatus) -> Internal,
    ) {
        let internal = self.internal.clone();
        let path = self.host.paths.audit_file();
        let data = self.history.store.data();
        self.tasks.spawn("read-audit", Scope::Background, move |_| async move {
            let opened = move || {
                read(&path, limit).map(|(mut records, verdict)| {
                    records.retain(wanted);
                    local_data::audit::unseal_records(&mut records, &data.get());
                    (records, verdict)
                })
            };
            let (records, status) = match tokio::task::spawn_blocking(opened).await {
                Ok(Ok((records, verdict))) => (records, status_of(verdict)),
                _ => (Vec::new(), AuditStatus::Unavailable),
            };
            let _ = internal.send(answer(records, status));
        });
    }

    pub(crate) fn redaction_renamed(&mut self, old: &str, new: &str) {
        let Some(paths) = self.redaction.hosts.remove(old) else {
            return;
        };
        let kept = self.redaction.hosts.entry(new.to_string()).or_default();
        kept.extend(paths);
        kept.sort();
        kept.dedup();
        let edit = Edit::SetRedaction(self.redaction.clone());
        if let Err(error) = file_edit::save(&self.host.paths.config_file(), &edit) {
            self.report(Severity::Error, error);
        }
        self.emit(Event::RedactionChanged(self.redaction.clone()));
    }

    pub(crate) fn path_rules_for(&self, connection: &str) -> PathRules {
        let mut globs = self.redaction.never_send_paths.clone();
        if let Some(extra) = self.redaction.hosts.get(connection) {
            globs.extend(extra.iter().cloned());
        }
        PathRules::new(&globs)
    }
}

fn status_of(verdict: Verdict) -> AuditStatus {
    match verdict {
        Verdict::Intact { records } => AuditStatus::Intact { records },
        Verdict::Recovered { records, faults } => AuditStatus::Recovered { records, faults },
        Verdict::Broken { at_line, reason } => AuditStatus::Broken { at_line, reason },
        // A verdict this build does not know is never shown as intact.
        _ => AuditStatus::Unavailable,
    }
}

#[cfg(test)]
mod tests;
